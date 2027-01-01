#!/usr/bin/env python3
"""Scriptable fake OpenAI-compatible provider for the sub-agent strip / steering E2E probe.

Stdlib only (http.server). The real daemon client always sends
``"stream": true`` and parses SSE (crates/core/src/llm/openai.rs), so this
server speaks streaming SSE on ``POST /openai/v1/chat/completions`` (also
accepts ``/v1/chat/completions``). It also stubs ``GET /v1/models`` and
``GET /v1/usage`` under the same root, because ``WOT_GO_ROOT`` prefixes all
three (see crates/core/src/llm/opencode.rs).

Scenario (deterministic, driven by inspecting request history, not by
counting requests globally):

* Sub-agent calls are detected by the sub-agent section of the system
  prompt (``# You are a sub-agent of @<bot>``, emitted by
  ``crates/daemon/src/jobs.rs::sub_agent_prompt``). On the first sub-agent
  step the provider delays its SSE response (default 3s, so the run stays
  ``running`` long enough for the parent's next steps and for the probe to
  poll ``list_runs``), then issues one ``read`` tool call. On later steps
  it answers with a plain-text report whose last line is
  ``STATUS: success - ...``, repeating the steer token iff it saw one in
  the request history.
* Main-wot calls (phase 1, default) are scripted by tool-result count in
  the current history:
    1. ``delegate start`` with ``wait:false``, a name, ``model=fake-sub``,
       ``effort=high`` and ``tools=["read"]``;
    2. ``delegate`` action ``message`` addressed to the run id extracted
       from the start tool result, carrying the steer token in both
       ``text`` and ``message`` fields (the in-flight contract for the
       payload field name is a guess -- see README "Contract assumptions");
    3. ``delegate list``;
    4. ``delegate get`` for the same run;
    5. a final plain-text answer containing ``PROBE_PHASE1_DONE``.
  A follow-up turn whose last user message starts with ``[Sub-agent``
  (the automatic delivery of the sub-agent report to the parent) is
  answered with plain text and no tool calls, so it cannot loop.
* Phase markers in the user prompt script the negative tests:
  ``E2E_PHASE_FINISHED`` makes the main wot call ``delegate message``
  for the finished run id (from its own memory of the phase-1 start, or
  from the control file described below); ``E2E_PHASE_UNKNOWN`` uses the
  bogus id ``run-does-not-exist-9999``. The next step echoes the tool
  outcome and ends with ``PROBE_PHASE_DONE``.
* Guardian calls (system prompt ``You are the guardian ...``) get a
  JSON ``allow`` verdict, so an unexpected guardian review cannot stall
  the probe. Any other unrecognised call gets a harmless plain ``ok``.

Every chat request is appended as one JSON object per line to the JSONL
log (``--log``): model, ``reasoning_effort``/``effort``, stream flag,
message count, roles, steer-token count, tool-result snippets, and the
response this provider chose. The probe asserts on this log.

Standalone use:
    python3 fake-provider.py --port 18991 --log /tmp/fake.jsonl
    curl -s http://127.0.0.1:18991/v1/models

Environment overrides: FAKE_PORT, FAKE_PROVIDER_LOG, FAKE_SUB_DELAY_SEC,
FAKE_STEER_TOKEN, FAKE_MAIN_MODEL, FAKE_SUB_MODEL, FAKE_EFFORT,
FAKE_CONTROL_FILE, FAKE_READ_PATH.
"""

import argparse
import json
import os
import re
import sys
import threading
import time
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOCK = threading.Lock()
SEQ = 0
REMEMBERED_RUN_ID = None
CONTROL_FILE = None


def now_iso():
    return datetime.now(timezone.utc).isoformat()


def content_text(msg):
    """Flatten one chat message's content (string or OpenAI parts list) to text."""
    content = msg.get("content")
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for part in content:
            if isinstance(part, dict):
                parts.append(str(part.get("text") or part.get("content") or ""))
            elif isinstance(part, str):
                parts.append(part)
        return "".join(parts)
    return ""


def extract_run_id(text):
    """Pull a run id out of a delegate tool result.

    Current shapes: ``started sub-agent run run-<id> in the background``
    (wait:false start) and ``[<id>] <name> -- <status>: ...`` (list/get).
    """
    if not text:
        return None
    m = re.search(r"started sub-agent run\s+(\S+)", text)
    if m:
        return m.group(1).strip(".,;\"'")
    m = re.search(r"\[(run-[0-9A-Za-z\-]+)\]", text)
    if m:
        return m.group(1)
    m = re.search(r"\b(run-[0-9A-Za-z][0-9A-Za-z\-]*[0-9A-Za-z])\b", text)
    if m:
        return m.group(1)
    return None


def control_finished_run_id():
    if not CONTROL_FILE:
        return None
    try:
        with open(CONTROL_FILE, "r", encoding="utf-8") as fh:
            data = json.load(fh)
        rid = data.get("finished_run_id")
        return rid if isinstance(rid, str) and rid else None
    except Exception:
        return None


class Config:
    def __init__(self, args):
        self.main_model = os.environ.get("FAKE_MAIN_MODEL", "fake-main")
        self.sub_model = os.environ.get("FAKE_SUB_MODEL", "fake-sub")
        self.effort = os.environ.get("FAKE_EFFORT", "high")
        self.steer_token = os.environ.get("FAKE_STEER_TOKEN", "STEER-TOKEN-4213")
        self.sub_delay_sec = float(
            args.delay_sec
            if args.delay_sec is not None
            else os.environ.get("FAKE_SUB_DELAY_SEC", "3.0")
        )
        self.read_path = os.environ.get("FAKE_READ_PATH", "AGENTS.md")
        self.log_path = args.log or os.environ.get(
            "FAKE_PROVIDER_LOG", "fake-provider.jsonl"
        )


CFG = None  # set in main()


def decide(body, messages):
    """Return (response_kind, kind, payload, delay_sec, meta).

    kind is "text" (payload is the text) or "tool" (payload is
    (tool_name, args_dict)).
    """
    global REMEMBERED_RUN_ID
    texts = [content_text(m) for m in messages]
    roles = [str(m.get("role", "")) for m in messages]
    system_text = "\n".join(t for r, t in zip(roles, texts) if r == "system")
    user_texts = [t for r, t in zip(roles, texts) if r == "user"]
    tool_results = [t for r, t in zip(roles, texts) if r == "tool"]
    assistant_texts = [t for r, t in zip(roles, texts) if r == "assistant"]
    all_text = "\n".join(texts)
    steer_count = all_text.count(CFG.steer_token) if CFG.steer_token else 0
    last_user = user_texts[-1] if user_texts else ""

    meta = {
        "steer_count": steer_count,
        "tool_result_count": len(tool_results),
        "run_id_extracted": None,
    }

    # Guardian review calls: never stall the probe.
    if system_text.startswith("You are the guardian") or "You are the guardian" in system_text[:200]:
        return (
            "guardian_allow",
            "text",
            '{"verdict":"allow","reason":"e2e probe read-only call"}',
            0.0,
            meta,
        )

    # Automatic chat-title requests are independent of the scripted turn.
    if "You write short, descriptive titles for chats" in system_text:
        return ("title", "text", "E2E chat title", 0.0, meta)

    # --- sub-agent -----------------------------------------------------
    if "# You are a sub-agent" in system_text:
        if not tool_results:
            return (
                "sub_slow_read",
                "tool",
                ("read", {"path": CFG.read_path, "limit": 5}),
                CFG.sub_delay_sec,
                meta,
            )
        if steer_count > 0:
            body_text = (
                "Read the probe workspace file.\n"
                f"Steer marker seen: {CFG.steer_token}\n"
            )
        else:
            body_text = "Read the probe workspace file. No steering arrived.\n"
        return (
            "sub_final",
            "text",
            body_text + "STATUS: success - probe sub-agent finished",
            0.0,
            meta,
        )

    # --- main wot --------------------------------------------------------
    # The automatic delivery of a finished sub-agent's report starts a new
    # parent turn; acknowledge it without tool calls so scripted phases
    # cannot loop.
    if last_user.startswith("[Sub-agent"):
        return (
            "main_ack_report",
            "text",
            "PROBE_REPORT_ACK sub-agent report noted.",
            0.0,
            meta,
        )

    steer_text = f"{CFG.steer_token} please note this marker in your report."

    if "E2E_PHASE_FINISHED" in all_text or "E2E_PHASE_UNKNOWN" in all_text:
        finished = "E2E_PHASE_FINISHED" in (last_user + "\n" + (user_texts[0] if user_texts else ""))
        # Prefer the marker on the (single) user message of this turn.
        if "E2E_PHASE_UNKNOWN" in last_user:
            finished = False
        elif "E2E_PHASE_FINISHED" in last_user:
            finished = True
        if not tool_results:
            if finished:
                target = (
                    control_finished_run_id()
                    or REMEMBERED_RUN_ID
                    or "run-does-not-exist-9999"
                )
                kind_name = "main_msg_finished"
            else:
                target = "run-does-not-exist-9999"
                kind_name = "main_msg_unknown"
            meta["run_id_extracted"] = target
            return (
                kind_name,
                "tool",
                (
                    "delegate",
                    {
                        "action": "message",
                        "id": target,
                        "text": "Are you still running? Please note this in your report.",
                        "message": "Are you still running? Please note this in your report.",
                    },
                ),
                0.0,
                meta,
            )
        outcome = tool_results[-1][:400].replace("\n", " ")
        label = "finished" if finished else "unknown"
        return (
            f"main_phase_{label}_final",
            "text",
            f"PROBE_PHASE_DONE {label} outcome: {outcome}",
            0.0,
            meta,
        )

    # Phase 1 (default): start -> message -> list -> get -> final.
    if any("PROBE_PHASE1_DONE" in t for t in assistant_texts):
        return ("main_phase1_final_repeat", "text", "PROBE_PHASE1_DONE already reported.", 0.0, meta)

    if not tool_results:
        return (
            "main_delegate_start",
            "tool",
            (
                "delegate",
                {
                    "action": "start",
                    "name": "probe-sub",
                    "task": (
                        "Read the workspace AGENTS.md probe file (first lines) "
                        "and report what it says."
                    ),
                    "wait": False,
                    "model": CFG.sub_model,
                    "effort": CFG.effort,
                    "tools": ["read"],
                },
            ),
            0.0,
            meta,
        )

    run_id = (
        extract_run_id(tool_results[0])
        or REMEMBERED_RUN_ID
        or extract_run_id("\n".join(tool_results))
    )
    if run_id:
        REMEMBERED_RUN_ID = run_id
    meta["run_id_extracted"] = run_id

    if len(tool_results) == 1:
        if not run_id:
            return (
                "main_phase1_final",
                "text",
                "PROBE_PHASE1_DONE start failed, no run id in outcome: "
                + tool_results[0][:400].replace("\n", " "),
                0.0,
                meta,
            )
        return (
            "main_delegate_message",
            "tool",
            (
                "delegate",
                {
                    "action": "message",
                    "id": run_id,
                    "text": steer_text,
                    "message": steer_text,
                },
            ),
            0.0,
            meta,
        )
    if len(tool_results) == 2:
        return ("main_delegate_list", "tool", ("delegate", {"action": "list"}), 0.0, meta)
    if len(tool_results) == 3:
        return (
            "main_delegate_get",
            "tool",
            ("delegate", {"action": "get", "id": run_id or ""}),
            0.0,
            meta,
        )
    snippets = " | ".join(t[:200].replace("\n", " ") for t in tool_results[:4])
    return (
        "main_phase1_final",
        "text",
        f"PROBE_PHASE1_DONE run={run_id} outcomes: {snippets}",
        0.0,
        meta,
    )


def log_request(record):
    global SEQ
    with LOCK:
        SEQ += 1
        record["seq"] = SEQ
        record["ts"] = now_iso()
        try:
            with open(CFG.log_path, "a", encoding="utf-8") as fh:
                fh.write(json.dumps(record, ensure_ascii=False) + "\n")
                fh.flush()
        except OSError as exc:  # logging must never kill a response
            print(f"fake-provider: cannot write log: {exc}", file=sys.stderr, flush=True)
    return record


def sse_body(model, kind, payload, prompt_est):
    chunks = []
    cid = "chatcmpl-fake-e2e"
    created = int(time.time())
    if kind == "tool":
        name, args = payload
        call_id = f"call_fake_{int(time.time() * 1000) % 10**9}"
        delta = {
            "tool_calls": [
                {
                    "index": 0,
                    "id": call_id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": json.dumps(args, ensure_ascii=False),
                    },
                }
            ]
        }
        finish = "tool_calls"
        completion_est = max(10, len(json.dumps(args)) // 4)
    else:
        delta = {"content": payload}
        finish = "stop"
        completion_est = max(1, len(payload) // 4)
    chunks.append(
        {
            "id": cid,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": None}],
        }
    )
    chunks.append(
        {
            "id": cid,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
        }
    )
    chunks.append(
        {
            "id": cid,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [],
            "usage": {
                "prompt_tokens": prompt_est,
                "completion_tokens": completion_est,
                "total_tokens": prompt_est + completion_est,
            },
        }
    )
    out = "".join(f"data: {json.dumps(c, ensure_ascii=False)}\n\n" for c in chunks)
    out += "data: [DONE]\n\n"
    return out.encode("utf-8")


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "FakeProvider/1.0"

    def log_message(self, fmt, *args):  # keep stderr quiet; JSONL is the log
        pass

    def _send_json(self, obj, status=200):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?", 1)[0]
        if path in ("/", "/health"):
            self._send_json({"ok": True, "service": "fake-provider"})
        elif path.endswith("/v1/models") or path.endswith("/openai/v1/models"):
            def model(mid):
                return {
                    "id": mid,
                    "object": "model",
                    "capabilities": {
                        "reasoning": {
                            "supported": True,
                            "effort": ["low", "high", "max"],
                        }
                    },
                    "limit": {"context": 100000, "output": 8000},
                }

            self._send_json(
                {"object": "list", "data": [model(CFG.main_model), model(CFG.sub_model)]}
            )
        elif path.endswith("/v1/usage"):
            window = {"status": "ok", "percent": 1.0, "resetsAt": None}
            self._send_json(
                {"usage": {"rolling": window, "weekly": window, "monthly": window}}
            )
        else:
            self._send_json({"error": {"message": f"no such path: {path}"}}, status=404)

    def do_POST(self):
        path = self.path.split("?", 1)[0]
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length > 0 else b""
        try:
            body = json.loads(raw.decode("utf-8")) if raw else {}
        except Exception as exc:
            self._send_json({"error": {"message": f"bad json: {exc}"}}, status=400)
            return

        if path.endswith("/embeddings"):
            vec = [0.001] * 1536
            log_request(
                {
                    "path": path,
                    "model": body.get("model"),
                    "response_kind": "embeddings_stub",
                    "message_count": 0,
                }
            )
            self._send_json(
                {"object": "list", "data": [{"object": "embedding", "index": 0, "embedding": vec}]}
            )
            return

        if not (path.endswith("/chat/completions")):
            self._send_json({"error": {"message": f"no such path: {path}"}}, status=404)
            return

        messages = body.get("messages") or []
        if not isinstance(messages, list):
            messages = []
        response_kind, kind, payload, delay, meta = decide(body, messages)

        roles = [str(m.get("role", "")) if isinstance(m, dict) else "" for m in messages]
        tool_results = [
            content_text(m)[:800]
            for m in messages
            if isinstance(m, dict) and m.get("role") == "tool"
        ]
        user_texts = [
            content_text(m)
            for m in messages
            if isinstance(m, dict) and m.get("role") == "user"
        ]
        tools_offered = []
        for t in body.get("tools") or []:
            if isinstance(t, dict):
                fn = t.get("function") or {}
                nm = fn.get("name") or t.get("name")
                if nm:
                    tools_offered.append(str(nm))
        system_text = "\n".join(
            content_text(m)
            for m in messages
            if isinstance(m, dict) and m.get("role") == "system"
        )
        all_text = "\n".join(
            content_text(m) if isinstance(m, dict) else "" for m in messages
        )
        record = {
            "path": path,
            "model": body.get("model"),
            "reasoning_effort": body.get("reasoning_effort"),
            "effort": body.get("effort"),
            "stream": body.get("stream"),
            "message_count": len(messages),
            "roles": roles,
            "tools": tools_offered,
            "session_header": self.headers.get("x-opencode-session"),
            "is_sub": "# You are a sub-agent" in system_text,
            "is_guardian": "You are the guardian" in system_text[:300],
            "steer_token": CFG.steer_token,
            "steer_count": all_text.count(CFG.steer_token) if CFG.steer_token else 0,
            "last_user_snippet": (user_texts[-1][:240] if user_texts else ""),
            "tool_results": tool_results,
            "response_kind": response_kind,
            "response_type": kind,
            "delay_sec": delay,
            **meta,
        }
        if kind == "tool":
            record["response_tool"] = {"name": payload[0], "arguments": payload[1]}
        else:
            record["response_text_snippet"] = str(payload)[:400]
        log_request(record)

        if delay > 0:
            time.sleep(delay)

        model = body.get("model") or CFG.main_model
        prompt_est = max(10, len(all_text) // 4)
        body_bytes = sse_body(model, kind, payload, prompt_est)
        try:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.send_header("Content-Length", str(len(body_bytes)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body_bytes)
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass  # client went away (daemon stop); nothing to do


def main():
    global CFG, CONTROL_FILE
    parser = argparse.ArgumentParser(description="Scriptable fake OpenAI-compatible provider (SSE).")
    parser.add_argument("--port", type=int, default=None, help="0 = ephemeral (default; FAKE_PORT)")
    parser.add_argument("--log", default=None, help="JSONL request log (FAKE_PROVIDER_LOG)")
    parser.add_argument("--delay-sec", type=float, default=None, help="sub-agent first-step delay")
    parser.add_argument("--control-file", default=None, help="JSON file the probe uses to pass the finished run id")
    args = parser.parse_args()

    CFG = Config(args)
    CONTROL_FILE = args.control_file or os.environ.get("FAKE_CONTROL_FILE")

    port = args.port if args.port is not None else int(os.environ.get("FAKE_PORT", "0"))
    parent = os.path.dirname(os.path.abspath(CFG.log_path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.daemon_threads = True
    actual = server.server_address[1]
    print(
        f"fake-provider listening port={actual} log={CFG.log_path} "
        f"sub_delay_sec={CFG.sub_delay_sec} steer_token={CFG.steer_token}",
        flush=True,
    )
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
