#!/usr/bin/env python3
"""E2E probe: sub-agent strip fields (RunInfo via list_runs) + mid-run steering.

Boots a throwaway ``wotd`` against the scriptable fake provider in this
directory, drives one scripted main-wot turn through the real ``wot chat``
CLI (the fake provider scripts the ``delegate`` tool calls, including a
mid-run ``delegate message`` carrying a steer token), polls ``list_runs``
over the raw Unix socket while the sub-agent is running, then drives the
finished-run and unknown-run negative phases.

Assertions (see README.md for the expected matrix on current main vs. the
feature branch):

* A -- a *running* delegate run from ``list_runs`` carries ``model`` and
  ``effort`` populated as chosen at spawn, and a ``context_pct`` key that
  is a number in range or null (never fabricated).
* B -- ``delegate message`` is accepted while the run is running; later
  sub-agent provider requests contain the steer token exactly once each;
  the run report contains it exactly once.
* C -- ``delegate message`` to a finished run, and to an unknown id,
  errors cleanly (an error wording, not a silent accept and not the
  current "action must be ..." unknown-action error).

Harness assertions (provider boot, daemon boot, scripted main turn, sub
run completion) are reported separately from the feature assertions
[A]/[B]/[C] so a missing feature is distinguishable from a broken probe.

Safety: the probe only ever talks to a Unix socket inside its own fresh
temp directory (or a short /tmp fallback it created), only stops the
daemon it spawned (verified by pid file), and stops that daemon under the
same env it started it with (``wot daemon stop``). It never signals any
other pid and never runs ``pkill wotd``.

Exit code: 0 = all assertions pass; 1 = assertion failures; 2 = the probe
could not run at all (missing binaries, socket refusal, ...).
"""

import argparse
import http.client
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
FAKE_PROVIDER = HERE / "fake-provider.py"
APPROVED_TMP = Path(
    "/private/var/folders/ty/zbd319w909zcscmsq7ghjm3r0000gn/T/opencode"
)
MAIN_MODEL = "fake-main"
SUB_MODEL = "fake-sub"
STEER_TOKEN = "STEER-TOKEN-4213"
UNKNOWN_RUN_ID = "run-does-not-exist-9999"
BOT = "default"

RESULTS = []


def record(name, ok, detail, feature_missing=False):
    status = "PASS" if ok else "FAIL"
    suffix = " (feature missing on this build)" if (feature_missing and not ok) else ""
    RESULTS.append({"name": name, "ok": ok, "detail": detail, "feature_missing": feature_missing})
    print(f"{status} [{name}]{suffix} {detail}", flush=True)
    return ok


def snippet(text, limit=300):
    text = " ".join(str(text).split())
    return text if len(text) <= limit else text[: limit - 1] + "…"


class ProbeAbort(Exception):
    pass


# --------------------------------------------------------------------------
# Binaries
# --------------------------------------------------------------------------

def resolve_binary(kind, env_var, bin_dir):
    """kind is 'wot' or 'wotd'. Preference: explicit env override, then
    --bin-dir, then ~/.cargo/bin, then PATH."""
    def usable(p):
        return p if (p.is_file() and os.access(p, os.X_OK)) else None

    # Explicit overrides are authoritative: a bogus WOT_BIN must fail
    # loudly instead of silently testing some other build.
    env_path = os.environ.get(env_var)
    if env_path:
        return usable(Path(env_path).expanduser())
    if bin_dir:
        return usable(Path(bin_dir).expanduser() / kind)
    cargo = usable(Path.home() / ".cargo" / "bin" / kind)
    if cargo:
        return cargo
    which = shutil.which(kind)
    return usable(Path(which)) if which else None


def free_tcp_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# --------------------------------------------------------------------------
# Raw socket client (hello -> ack -> request/reply by req_id)
# --------------------------------------------------------------------------

class SocketClient:
    def __init__(self, path, timeout=10.0):
        self.path = str(path)
        self.timeout = timeout
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(timeout)
        self.sock.connect(self.path)
        self.rfile = self.sock.makefile("rb")
        self.server_version = None
        self._hello()

    def _read_msg(self):
        line = self.rfile.readline()
        if not line:
            raise ProbeAbort("daemon closed the socket connection")
        return json.loads(line.decode("utf-8"))

    def _send(self, payload):
        self.sock.sendall((json.dumps(payload) + "\n").encode("utf-8"))

    def _hello(self):
        first = self._read_msg()
        if first.get("type") == "hello":
            self.server_version = first.get("server_version")
        else:
            # Be liberal: if the first line was something else, treat the
            # handshake as best-effort and still send our hello below.
            self.server_version = first.get("server_version") if isinstance(first, dict) else None
        self._send(
            {
                "req_id": "probe-hello",
                "op": {
                    "type": "hello",
                    "client": "e2e-substrip-probe",
                    "protocol_version": 1,
                    "token": None,
                },
            }
        )
        self._wait_for("probe-hello")

    def _wait_for(self, req_id, timeout=None):
        deadline = time.time() + (timeout or self.timeout)
        while True:
            if time.time() > deadline:
                raise ProbeAbort(f"timed out waiting for reply to {req_id}")
            msg = self._read_msg()
            if msg.get("req_id") == req_id:
                if msg.get("type") == "error":
                    raise ProbeAbort(
                        f"daemon error for {req_id}: code={msg.get('code')} "
                        f"message={msg.get('message')}"
                    )
                return msg
            # Deltas / snapshots for other sessions: ignore (we never
            # subscribe on this connection, so this should be rare).

    def request(self, op, req_id):
        self._send({"req_id": req_id, "op": op})
        return self._wait_for(req_id)

    def list_runs(self, req_id):
        reply = self.request(
            {"type": "list_runs", "job": None, "bot": BOT, "limit": 50}, req_id
        )
        if reply.get("type") != "runs":
            raise ProbeAbort(f"unexpected list_runs reply type: {reply.get('type')}")
        return reply.get("runs") or []

    def close(self):
        try:
            if self.rfile:
                self.rfile.close()
        except Exception:
            pass
        try:
            self.sock.close()
        except Exception:
            pass


def connect_client(socket_path, attempts=1):
    last = None
    for _ in range(attempts):
        try:
            return SocketClient(socket_path)
        except Exception as exc:  # noqa: BLE001 - retried by caller policy
            last = exc
            time.sleep(0.2)
    raise ProbeAbort(f"cannot connect to throwaway daemon socket {socket_path}: {last}")


# --------------------------------------------------------------------------
# Provider log helpers
# --------------------------------------------------------------------------

def read_provider_rows(log_path):
    rows = []
    try:
        text = Path(log_path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return rows
    for line in text.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            rows.append(json.loads(line))
        except json.JSONDecodeError:
            continue
    rows.sort(key=lambda r: r.get("seq") or 0)
    return rows


def rows_of_kind(rows, kind):
    return [r for r in rows if r.get("response_kind") == kind]


# --------------------------------------------------------------------------
# Tool-outcome classification (the unknown in-flight wording problem)
# --------------------------------------------------------------------------

FEATURE_MISSING_MARKERS = ("action must be", "must be start, list")
ERROR_MARKERS = (
    "no such", "not running", "not found", "does not exist", "unknown run",
    "no running", "is finished", "has finished", "already finished",
    "already completed", "already done", "is complete", "no longer running",
    "rejected", "cannot message", "can't message", "not alive",
    "finished run", "run is done", "run completed",
)
BROAD_ERROR_MARKERS = ERROR_MARKERS + (
    "finished", "completed", "error", "invalid", "failed", "cannot",
    "can't", "unknown",
)


def classify_message_outcome(text, expect_error):
    """Return one of: feature_missing, clean_error, accepted, empty,
    unexpected_accept. See README 'Contract assumptions'."""
    if text is None:
        return "empty"
    low = text.lower()
    if not low.strip():
        return "empty"
    if any(m in low for m in FEATURE_MISSING_MARKERS):
        return "feature_missing"
    if expect_error:
        if any(m in low for m in BROAD_ERROR_MARKERS):
            return "clean_error"
        return "unexpected_accept"
    if any(m in low for m in ERROR_MARKERS):
        return "clean_error"
    return "accepted"


# --------------------------------------------------------------------------
# Probe driver
# --------------------------------------------------------------------------

class Probe:
    def __init__(self, args):
        self.args = args
        self.wot = resolve_binary("wot", "WOT_BIN", args.bin_dir)
        self.wotd = resolve_binary("wotd", "WOTD_BIN", args.bin_dir)
        self.run_dir = None
        self.socket_path = None
        self.fallback_socket = None
        self.data_dir = None
        self.config_dir = None
        self.provider_log = None
        self.provider_proc = None
        self.daemon_proc = None
        self.daemon_log_path = None
        self.provider_out_path = None
        self.control_path = None
        self.env = None
        self.client = None
        self.req_counter = 0
        self.running_snapshots = []
        self.finished_run = None
        self.last_runs = []

    # -- setup ------------------------------------------------------------

    def next_req_id(self):
        self.req_counter += 1
        return f"probe-{self.req_counter}"

    def prepare_run_dir(self):
        base = APPROVED_TMP if APPROVED_TMP.is_dir() else Path(tempfile.gettempdir())
        try:
            self.run_dir = Path(tempfile.mkdtemp(prefix="wote2e-", dir=str(base)))
        except OSError:
            self.run_dir = Path(tempfile.mkdtemp(prefix="wote2e-"))
        sock = self.run_dir / "s.sock"
        # AF_UNIX paths are limited to ~104 bytes; fall back to a short
        # /tmp socket we create exclusively if the run dir path is long.
        if len(str(sock).encode("utf-8")) >= 100:
            for _ in range(5):
                cand = Path(tempfile.gettempdir()) / f"wote2e-{os.getpid()}-{int(time.time()*1000)%100000}.sock"
                if not cand.exists():
                    self.fallback_socket = cand
                    sock = cand
                    break
            else:
                raise ProbeAbort("could not find a short unused socket path")
        if sock.exists():
            raise ProbeAbort(
                f"refusing to touch existing socket {sock}: probe only uses "
                "its own freshly created throwaway socket"
            )
        self.socket_path = sock
        self.data_dir = self.run_dir / "data"
        self.config_dir = self.run_dir / "config"
        self.provider_log = self.run_dir / "provider.jsonl"
        self.provider_out_path = self.run_dir / "provider.out"
        self.daemon_log_path = self.run_dir / "wotd.log"
        self.control_path = self.run_dir / "control.json"
        (self.data_dir / "bots" / BOT).mkdir(parents=True, exist_ok=True)
        (self.config_dir).mkdir(parents=True, exist_ok=True)
        # Probe workspace file for the sub-agent's scripted `read`.
        (self.data_dir / "bots" / BOT / "AGENTS.md").write_text(
            "# default\nprobe-file-marker-lamp\n", encoding="utf-8"
        )
        settings = {
            "default_model": MAIN_MODEL,
            "default_mode": "yolo",
            "passive_learning": False,
            "compaction": {"enabled": False},
            "guard": {"stuck": False},
        }
        (self.config_dir / "settings.json").write_text(
            json.dumps(settings, indent=2) + "\n", encoding="utf-8"
        )
        print(
            f"probe run dir: {self.run_dir}\n"
            f"probe socket:  {self.socket_path} ({len(str(self.socket_path).encode())} bytes)",
            flush=True,
        )

    def build_env(self, fake_port):
        web_port = free_tcp_port()
        env = dict(os.environ)
        env.update(
            {
                "WOT_GO_ROOT": f"http://127.0.0.1:{fake_port}",
                "OPENCODE_API_KEY": "k",
                "WOT_DATA_DIR": str(self.data_dir),
                "WOT_CONFIG_DIR": str(self.config_dir),
                "WOT_SOCKET": str(self.socket_path),
                "WOT_WEB": f"127.0.0.1:{web_port}",
            }
        )
        return env

    def start_fake_provider(self):
        if not FAKE_PROVIDER.is_file():
            raise ProbeAbort(f"fake provider not found at {FAKE_PROVIDER}")
        env = dict(os.environ)
        env.update(
            {
                "FAKE_STEER_TOKEN": STEER_TOKEN,
                "FAKE_MAIN_MODEL": MAIN_MODEL,
                "FAKE_SUB_MODEL": SUB_MODEL,
                "FAKE_EFFORT": "high",
                "FAKE_CONTROL_FILE": str(self.control_path),
            }
        )
        out = open(self.provider_out_path, "wb")
        self.provider_out = out
        self.provider_proc = subprocess.Popen(
            [
                sys.executable,
                str(FAKE_PROVIDER),
                "--port",
                "0",
                "--log",
                str(self.provider_log),
                "--delay-sec",
                str(self.args.sub_delay),
                "--control-file",
                str(self.control_path),
            ],
            env=env,
            stdout=out,
            stderr=subprocess.STDOUT,
            cwd=str(self.run_dir),
        )
        deadline = time.time() + 15
        port = None
        while time.time() < deadline:
            if self.provider_proc.poll() is not None:
                break
            try:
                text = self.provider_out_path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                text = ""
            m = re.search(r"listening port=(\d+)", text)
            if m:
                port = int(m.group(1))
                break
            time.sleep(0.1)
        if port is None:
            tail = ""
            try:
                tail = self.provider_out_path.read_text(encoding="utf-8", errors="replace")[-2000:]
            except OSError:
                pass
            record("harness/provider-boot", False, f"fake provider did not announce a port; output tail: {snippet(tail)}")
            raise ProbeAbort("fake provider boot failed")
        # Health check.
        try:
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            conn.request("GET", "/health")
            resp = conn.getresponse()
            body = resp.read().decode("utf-8", "replace")
            conn.close()
            if resp.status != 200:
                raise ProbeAbort(f"fake provider /health returned {resp.status}")
        except ProbeAbort:
            raise
        except Exception as exc:
            record("harness/provider-boot", False, f"fake provider health check failed: {exc}")
            raise ProbeAbort("fake provider health check failed")
        record(
            "harness/provider-boot",
            True,
            f"fake provider on 127.0.0.1:{port}, log={self.provider_log}: {snippet(body, 120)}",
        )
        return port

    def start_daemon(self):
        log_fh = open(self.daemon_log_path, "wb")
        self.daemon_log_fh = log_fh
        self.daemon_proc = subprocess.Popen(
            [str(self.wotd)],
            env=self.env,
            stdout=log_fh,
            stderr=subprocess.STDOUT,
            cwd=str(self.run_dir),
            start_new_session=True,
        )
        deadline = time.time() + 20
        last_err = None
        while time.time() < deadline:
            if self.daemon_proc.poll() is not None:
                break
            try:
                self.client = connect_client(self.socket_path, attempts=1)
                self.last_runs = self.client.list_runs(self.next_req_id())
                break
            except Exception as exc:  # noqa: BLE001
                last_err = exc
                if self.client is not None:
                    self.client.close()
                    self.client = None
                time.sleep(0.25)
        if self.client is None:
            tail = ""
            try:
                tail = self.daemon_log_path.read_text(encoding="utf-8", errors="replace")[-2000:]
            except OSError:
                pass
            record(
                "harness/daemon-boot",
                False,
                f"throwaway wotd did not accept socket ops: {last_err}; log tail: {snippet(tail)}",
            )
            raise ProbeAbort("daemon boot failed")
        record(
            "harness/daemon-boot",
            True,
            f"wotd pid={self.daemon_proc.pid} version={self.client.server_version} "
            f"socket={self.socket_path} initial runs={len(self.last_runs)}",
        )

    def refresh_runs(self):
        if self.client is None:
            self.client = connect_client(self.socket_path)
        try:
            self.last_runs = self.client.list_runs(self.next_req_id())
        except Exception:
            # One reconnect attempt; the daemon is ours alone.
            try:
                self.client.close()
            except Exception:
                pass
            self.client = connect_client(self.socket_path)
            self.last_runs = self.client.list_runs(self.next_req_id())
        # Every poll (phase 1 and the wait-for-finish loop alike) records
        # running delegate snapshots: the sub-agent outlives the main turn
        # by design (delayed first step), so most running snapshots are
        # taken while waiting for it to finish.
        for run in self.last_runs:
            if run.get("kind") == "delegate" and run.get("status") == "running":
                self.running_snapshots.append(dict(run))
        return self.last_runs

    # -- phases -------------------------------------------------------------

    def chat_args(self, prompt):
        return [
            str(self.wot), "chat", "--yes", "--mode", "yolo",
            "-m", MAIN_MODEL, prompt,
        ]

    def run_phase1(self):
        prompt = (
            "E2E_PHASE1 Please delegate a slow read to a sub-agent with "
            "wait false, then message it, then list and get it, then answer."
        )
        proc = subprocess.Popen(
            self.chat_args(prompt),
            env=self.env,
            cwd=str(self.run_dir),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        deadline = time.time() + self.args.timeout
        poll_errors = 0
        while proc.poll() is None:
            if time.time() > deadline:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                record("harness/phase1-turn", False, f"wot chat phase1 timed out after {self.args.timeout}s")
                return ""
            try:
                self.refresh_runs()  # records running snapshots itself
            except Exception as exc:  # noqa: BLE001
                poll_errors += 1
                if poll_errors <= 2:
                    print(f"  (poll list_runs failed once: {exc})", flush=True)
            time.sleep(0.1)
        out, _ = proc.communicate(timeout=10)
        rows = read_provider_rows(self.provider_log)
        starts = rows_of_kind(rows, "main_delegate_start")
        ok = proc.returncode == 0 and "PROBE_PHASE1_DONE" in out and bool(starts)
        record(
            "harness/phase1-turn",
            ok,
            f"`wot chat` exit={proc.returncode}, PROBE_PHASE1_DONE in output="
            f"{'PROBE_PHASE1_DONE' in out}, delegate-start issuances={len(starts)}, "
            f"running snapshots polled so far={len(self.running_snapshots)}; "
            f"output tail: {snippet(out[-500:])}",
        )
        return out

    def wait_sub_finished(self):
        deadline = time.time() + self.args.timeout
        run_id = self.delegate_run_id()
        while time.time() < deadline:
            runs = self.refresh_runs()
            target = None
            for run in runs:
                if run_id and run.get("id") == run_id:
                    target = run
                    break
                if run.get("kind") == "delegate" and run.get("name") == "probe-sub":
                    target = run
                    run_id = run.get("id")
                    break
            if target is not None and target.get("status") != "running":
                self.finished_run = target
                # Tell the fake provider which run is finished (phase 2).
                try:
                    self.control_path.write_text(
                        json.dumps({"finished_run_id": target.get("id")}) + "\n",
                        encoding="utf-8",
                    )
                except OSError:
                    pass
                return target
            time.sleep(0.25)
        return None

    def delegate_run_id(self):
        for snap in self.running_snapshots:
            if snap.get("id"):
                return snap["id"]
        for run in self.last_runs or []:
            if run.get("kind") == "delegate":
                return run.get("id")
        # Fall back to the id the fake provider extracted from tool results.
        for row in read_provider_rows(self.provider_log):
            rid = row.get("run_id_extracted")
            if rid:
                return rid
        return None

    def run_simple_phase(self, label, prompt, timeout=None):
        try:
            cp = subprocess.run(
                self.chat_args(prompt),
                env=self.env,
                cwd=str(self.run_dir),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                timeout=timeout or self.args.timeout,
            )
            return cp.returncode, cp.stdout or ""
        except subprocess.TimeoutExpired as exc:
            return -1, (exc.stdout.decode("utf-8", "replace") if isinstance(exc.stdout, bytes) else (exc.stdout or ""))

    # -- cleanup ------------------------------------------------------------

    def stop_daemon(self):
        if self.daemon_proc is None:
            return
        stopped = False
        # Preferred path per AGENTS.md: `wot daemon stop` under the same env.
        # Refuse if the pid file does not name the daemon we spawned.
        pid_path = self.socket_path.with_suffix(".pid") if self.socket_path else None
        pid_ok = False
        pid_seen = None
        try:
            if pid_path and pid_path.is_file():
                pid_seen = int(pid_path.read_text(encoding="utf-8").strip())
                pid_ok = pid_seen == self.daemon_proc.pid
        except Exception:  # noqa: BLE001
            pid_ok = False
        if pid_ok and self.wot is not None:
            try:
                cp = subprocess.run(
                    [str(self.wot), "daemon", "stop"],
                    env=self.env,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    text=True,
                    timeout=20,
                )
                print(f"cleanup: `wot daemon stop` exit={cp.returncode}: {snippet(cp.stdout, 200)}", flush=True)
            except Exception as exc:  # noqa: BLE001
                print(f"cleanup: `wot daemon stop` failed: {exc}", flush=True)
        elif pid_seen is not None:
            print(
                f"cleanup: pid file names {pid_seen}, not our spawned pid "
                f"{self.daemon_proc.pid}; refusing `wot daemon stop`, will only "
                "terminate our own process below",
                flush=True,
            )
        # Wait for our own process; terminate only it if still alive.
        try:
            self.daemon_proc.wait(timeout=10)
            stopped = True
        except subprocess.TimeoutExpired:
            pass
        if not stopped and self.daemon_proc.poll() is None:
            print(f"cleanup: terminating our wotd pid={self.daemon_proc.pid}", flush=True)
            try:
                os.killpg(os.getpgid(self.daemon_proc.pid), signal.SIGTERM)
            except Exception:  # noqa: BLE001
                self.daemon_proc.terminate()
            try:
                self.daemon_proc.wait(timeout=10)
                stopped = True
            except subprocess.TimeoutExpired:
                self.daemon_proc.kill()
                self.daemon_proc.wait(timeout=10)
                stopped = True
        print(f"cleanup: throwaway wotd stopped={stopped}", flush=True)

    def stop_provider(self):
        if self.provider_proc is None:
            return
        if self.provider_proc.poll() is None:
            self.provider_proc.terminate()
            try:
                self.provider_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.provider_proc.kill()
                self.provider_proc.wait(timeout=5)
        print("cleanup: fake provider stopped", flush=True)

    def cleanup(self):
        try:
            if self.client is not None:
                self.client.close()
        except Exception:  # noqa: BLE001
            pass
        self.client = None
        self.stop_daemon()
        self.stop_provider()
        for fh in (getattr(self, "daemon_log_fh", None), getattr(self, "provider_out", None)):
            try:
                if fh:
                    fh.close()
            except Exception:  # noqa: BLE001
                pass

    def maybe_remove_run_dir(self):
        if self.args.keep_dir:
            print(f"kept run dir (--keep-dir): {self.run_dir}", flush=True)
            return
        if any(not r["ok"] for r in RESULTS):
            print(f"kept run dir (failures present): {self.run_dir}", flush=True)
            return
        try:
            shutil.rmtree(self.run_dir)
            print(f"removed run dir: {self.run_dir}", flush=True)
        except OSError as exc:
            print(f"could not remove run dir {self.run_dir}: {exc}", flush=True)
        if self.fallback_socket:
            try:
                self.fallback_socket.unlink(missing_ok=True)
            except Exception:  # noqa: BLE001
                pass

    # -- assertions ---------------------------------------------------------

    def assert_run_finished_harness(self):
        run = self.finished_run
        if run is None:
            record("harness/sub-run-finished", False, "no finished delegate run observed via list_runs")
            return
        report = run.get("report") or ""
        ok = run.get("status") == "succeeded" and "STATUS: success" in report
        record(
            "harness/sub-run-finished",
            ok,
            f"run id={run.get('id')} status={run.get('status')} report={snippet(report)}",
        )

    def assert_effort_wire(self, rows):
        sub_rows = [r for r in rows if r.get("is_sub")]
        ok_rows = [
            r for r in sub_rows
            if r.get("model") == SUB_MODEL and r.get("reasoning_effort") == "high"
        ]
        record(
            "harness/effort-wire",
            bool(ok_rows),
            f"sub-agent provider requests={len(sub_rows)}, with model={SUB_MODEL} and "
            f"reasoning_effort=high: {len(ok_rows)}; sample models/efforts: "
            + ", ".join(
                f"seq{r.get('seq')}:{r.get('model')}/{r.get('reasoning_effort')}"
                for r in sub_rows[:4]
            ),
        )

    def assert_A(self):
        run_id = self.delegate_run_id()
        running = None
        for snap in self.running_snapshots:
            if run_id is None or snap.get("id") == run_id:
                running = snap
                break
        if running is None:
            if self.finished_run is not None:
                running = self.finished_run
                note = "no running snapshot captured; evaluated against the finished run record"
            else:
                record("A", False, "no delegate run (running or finished) was ever returned by list_runs")
                return
        else:
            note = "evaluated against a snapshot taken while status=running via list_runs"
        keys = sorted(running.keys())
        subset = {
            k: running.get(k)
            for k in ("id", "kind", "name", "status", "model", "effort", "context_pct")
            if k in running
        }
        missing = [k for k in ("model", "effort", "context_pct") if k not in running]
        problems = []
        if "model" in missing or running.get("model") != SUB_MODEL:
            problems.append(f"model={running.get('model')!r} (want {SUB_MODEL!r})")
        if "effort" in missing or str(running.get("effort")).lower() != "high":
            problems.append(f"effort={running.get('effort')!r} (want 'high')")
        if "context_pct" in missing:
            problems.append("context_pct key absent")
        else:
            pct = running.get("context_pct")
            if pct is not None and (
                isinstance(pct, bool) or not isinstance(pct, (int, float)) or not (0 <= pct <= 100)
            ):
                problems.append(f"context_pct={pct!r} not null-or-number-in-[0,100]")
        feature_missing = bool(missing)
        record(
            "A",
            not problems,
            f"{note}; run keys={keys}; subset={json.dumps(subset, ensure_ascii=False)}"
            + (f"; problems: {'; '.join(problems)}" if problems else ""),
            feature_missing=feature_missing,
        )

    def assert_B(self, rows):
        # Locate the tool outcome of the phase-1 `message` step: it is
        # tool_results[1] on the request where the fake issued `list`.
        outcome = None
        for row in rows_of_kind(rows, "main_delegate_list"):
            trs = row.get("tool_results") or []
            if len(trs) >= 2:
                outcome = trs[1]
                break
        cls = classify_message_outcome(outcome, expect_error=False)
        accepted = cls == "accepted"
        record(
            "B/message-accepted",
            accepted,
            f"delegate message outcome classification={cls}; outcome={snippet(outcome or '<none>')}",
            feature_missing=(cls == "feature_missing"),
        )

        sub_final_rows = rows_of_kind(rows, "sub_final")
        if not sub_final_rows:
            record("B/token-in-sub-requests", False, "no sub_final provider requests were logged")
        else:
            counts = [r.get("steer_count") for r in sub_final_rows]
            ok = all(c == 1 for c in counts)
            record(
                "B/token-in-sub-requests",
                ok,
                f"sub_final request seqs={[r.get('seq') for r in sub_final_rows]} "
                f"steer-token counts per request={counts} (want exactly [1, ...])",
                feature_missing=(cls == "feature_missing"),
            )

        report = (self.finished_run or {}).get("report") or ""
        count = report.count(STEER_TOKEN)
        record(
            "B/token-in-report",
            count == 1 and "STATUS: success" in report,
            f"finished run report contains steer token {count}x (want 1x); report={snippet(report)}",
            feature_missing=(cls == "feature_missing"),
        )

    def assert_C(self, rows, label, final_kind):
        finals = rows_of_kind(rows, final_kind)
        outcome = None
        if finals:
            trs = finals[0].get("tool_results") or []
            if trs:
                outcome = trs[-1]
        cls = classify_message_outcome(outcome, expect_error=True)
        ok = cls == "clean_error"
        record(
            f"C/{label}",
            ok,
            f"classification={cls}; outcome={snippet(outcome or '<none>')}",
            feature_missing=(cls == "feature_missing"),
        )

    # -- main flow ------------------------------------------------------------

    def run(self):
        if self.wot is None or self.wotd is None:
            print(
                "FAIL [harness/binaries] wot="
                f"{self.wot} wotd={self.wotd}; resolve with WOT_BIN/WOTD_BIN "
                "env or --bin-dir (default ~/.cargo/bin)",
                flush=True,
            )
            return 2
        print(f"wot binary:  {self.wot}\nwotd binary: {self.wotd}", flush=True)
        print(
            "env for daemon+CLI: WOT_GO_ROOT=http://127.0.0.1:<fake-port> "
            "OPENCODE_API_KEY=k WOT_DATA_DIR=<run>/data WOT_CONFIG_DIR=<run>/config "
            "WOT_SOCKET=<run>/s.sock WOT_WEB=127.0.0.1:<free-port> "
            "(settings.json pre-seeded: default_model=fake-main, default_mode=yolo, "
            "passive_learning=false, compaction.enabled=false, guard.stuck=false)",
            flush=True,
        )
        abort_code = 0
        try:
            self.prepare_run_dir()
            fake_port = self.start_fake_provider()
            self.env = self.build_env(fake_port)
            self.start_daemon()

            self.run_phase1()
            finished = self.wait_sub_finished()
            if finished is None:
                record("harness/sub-run-finished", False, "sub-agent run never left status=running (or was never seen)")
            rows = read_provider_rows(self.provider_log)

            # Negative phases, now that the phase-1 run is finished.
            if finished is not None:
                rc, out = self.run_simple_phase(
                    "finished",
                    "E2E_PHASE_FINISHED send a delegate message to the finished run.",
                )
                record(
                    "harness/phase-finished-turn",
                    rc == 0 and "PROBE_PHASE_DONE" in out,
                    f"`wot chat` exit={rc}; output tail: {snippet(out[-400:])}",
                )
            rc, out = self.run_simple_phase(
                "unknown",
                "E2E_PHASE_UNKNOWN send a delegate message to an unknown run id.",
            )
            record(
                "harness/phase-unknown-turn",
                rc == 0 and "PROBE_PHASE_DONE" in out,
                f"`wot chat` exit={rc}; output tail: {snippet(out[-400:])}",
            )

            rows = read_provider_rows(self.provider_log)
            self.assert_run_finished_harness()
            self.assert_effort_wire(rows)
            self.assert_A()
            self.assert_B(rows)
            self.assert_C(rows, "finished-run", "main_phase_finished_final")
            self.assert_C(rows, "unknown-run", "main_phase_unknown_final")
        except ProbeAbort as exc:
            print(f"ABORT {exc}", flush=True)
            abort_code = 2
        finally:
            self.cleanup()

        failures = [r for r in RESULTS if not r["ok"]]
        print(
            f"summary: {len(RESULTS) - len(failures)}/{len(RESULTS)} assertions passed; "
            f"failures={[r['name'] for r in failures]}",
            flush=True,
        )
        if self.args.verbose:
            self.dump_tails()
        self.maybe_remove_run_dir()
        if abort_code:
            return abort_code
        return 0 if not failures else 1

    def dump_tails(self):
        for label, path in (
            ("daemon log tail", self.daemon_log_path),
            ("fake provider stdout tail", self.provider_out_path),
        ):
            try:
                text = Path(path).read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            print(f"--- {label} ({path}) ---\n{text[-3000:]}", flush=True)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="E2E probe for the sub-agent strip (RunInfo model/effort/context_pct) "
        "and mid-run delegate steering."
    )
    parser.add_argument("--bin-dir", default=None, help="directory containing wot and wotd (WOT_BIN/WOTD_BIN override per binary)")
    parser.add_argument("--keep-dir", action="store_true", help="keep the throwaway run dir (default: kept only if assertions fail)")
    parser.add_argument("--sub-delay", type=float, default=3.0, help="seconds the fake delays the sub-agent's first step (default 3.0)")
    parser.add_argument("--timeout", type=float, default=90.0, help="per-phase timeout in seconds (default 90)")
    parser.add_argument("--verbose", action="store_true", help="dump daemon/provider log tails at the end")
    args = parser.parse_args(argv)
    probe = Probe(args)
    return probe.run()


if __name__ == "__main__":
    raise SystemExit(main())
