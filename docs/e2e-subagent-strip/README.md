# E2E probe: sub-agent strip fields + mid-run steering

Standalone, stdlib-only probe for two in-flight features:

1. **Sub-agent strip data** — a running delegate run returned by the
   `list_runs` socket op carries `model` / `effort` / `context_pct` that the
   desktop composer strip will render (this probe verifies the data
   contract, not the pixels).
2. **Mid-run steering** — a parent wot can message a running sub-agent via
   a new `delegate` tool action `message`, delivered at the sub-agent's
   next model step.

No Rust, no Cargo, no network beyond loopback. The probe boots a throwaway
`wotd` against `fake-provider.py`, drives scripted turns through the real
`wot chat` CLI, polls `list_runs` over the raw Unix socket while the
sub-agent is running, and asserts on the provider's JSONL request log plus
the run record.

## Run it

From the repository root:

```sh
python3 docs/e2e-subagent-strip/probe.py
```

Useful flags:

```sh
python3 docs/e2e-subagent-strip/probe.py --bin-dir ~/.cargo/bin --keep-dir --verbose
python3 docs/e2e-subagent-strip/probe.py --sub-delay 5 --timeout 120
WOT_BIN=/path/to/wot WOTD_BIN=/path/to/wotd python3 docs/e2e-subagent-strip/probe.py
```

Binary resolution (per binary, first hit wins): `WOT_BIN` / `WOTD_BIN`
environment variable (authoritative — a bogus path fails instead of
silently testing another build), then `--bin-dir`, then
`~/.cargo/bin/{wot,wotd}`, then `PATH`. The installed `~/.cargo/bin` builds
match `origin/main`; to test a feature branch, install that branch's
binaries somewhere and point the overrides at them.

Exit codes: `0` all assertions pass · `1` assertion failures ·
`2` the probe could not run (missing binaries, socket refusal, boot
failure). Typical runtime is a few seconds (the sub-agent's first step is
delayed 3s by default).

### Fixture only, by hand

```sh
python3 docs/e2e-subagent-strip/fake-provider.py --port 18991 --log /tmp/fake-provider.jsonl &
curl -s http://127.0.0.1:18991/v1/models
curl -s -N -X POST http://127.0.0.1:18991/openai/v1/chat/completions \
  -H 'Content-Type: application/json' -H 'Authorization: Bearer k' \
  -d '{"model":"fake-main","stream":true,"messages":[{"role":"system","content":"main"},{"role":"user","content":"E2E_PHASE1 go"}],"tools":[{"type":"function","function":{"name":"delegate"}}]}'
kill %1
```

## How it works

1. **Fake provider** (`fake-provider.py`, `ThreadingHTTPServer`, SSE).
   The daemon's client always sends `stream:true` and parses SSE
   (`crates/core/src/llm/openai.rs`), so completions are streamed.
   `WOT_GO_ROOT` prefixes three routes, all stubbed:
   `POST /openai/v1/chat/completions`, `GET /v1/models`
   (`fake-main`/`fake-sub`, reasoning efforts `low|high|max`, 100k context),
   `GET /v1/usage`.
   Calls are classified by system prompt / history:
   - *sub-agent* — system text contains `# You are a sub-agent` (current
     daemon code composes it after the built-in/persona sections rather
     than at offset 0, so containment, not prefix, matches). First step:
     response delayed `--delay-sec` (default 3s), then one `read` tool
     call; later steps: plain-text report ending
     `STATUS: success - probe sub-agent finished`, repeating the steer
     token iff the request history contained it.
   - *main phase 1* (default) — scripted by tool-result count in history:
     `delegate start` (`wait:false`, name `probe-sub`, `model=fake-sub`,
     `effort=high`, `tools=["read"]`) → `delegate message` to the run id
     extracted from the start result, carrying `STEER-TOKEN-4213` →
     `delegate list` → `delegate get` → final text `PROBE_PHASE1_DONE …`.
     The automatic `[Sub-agent … finished]` delivery turn back into the
     parent is answered with plain text so it cannot loop.
   - *phase finished / unknown* — prompts containing
     `E2E_PHASE_FINISHED` / `E2E_PHASE_UNKNOWN` script `delegate message`
     to the finished run id (probe-supplied via a control JSON file) /
     `run-does-not-exist-9999`; the next step echoes the tool outcome.
   - *guardian* — JSON `allow`, so a stray review cannot stall the probe.
   Every request is logged as one JSONL line (model, `reasoning_effort`,
   message count, roles, steer-token count, tool-result snippets, and the
   chosen response) — the probe asserts on this log.
2. **Probe** (`probe.py`) creates a fresh run dir
   (`wote2e-*` under the approved temp dir
   `/private/var/folders/ty/…/opencode`, system temp as fallback), refuses
   to use a socket path that already exists (throwaway-only invariant),
   pre-seeds `<config>/settings.json` and the default wot's `AGENTS.md`,
   starts the fake provider and its own `wotd`, then:
   - launches `wot chat --yes --mode yolo -m fake-main "E2E_PHASE1 …"` and
     polls `list_runs` (raw NDJSON socket client: `hello` → `ack` →
     replies matched by `req_id`) during the turn and while waiting for
     the run to finish, recording every *running* snapshot;
   - waits for the delegate run to leave `running`, writes the finished
     run id to the provider's control file, and runs the
     finished-run and unknown-run phases as separate `wot chat` calls;
   - evaluates the assertions below and always cleans up: `wot daemon stop`
     under the same env (only if the pid file names the exact pid the probe
     spawned), falling back to terminating only its own child process.
     The real daemon is never touched; there is no `pkill` anywhere.

### Exact environment the probe sets

For both `wotd` and the `wot` CLI subprocesses (inheriting the operator's
environment otherwise, e.g. `PATH`, `HOME`):

```
WOT_GO_ROOT=http://127.0.0.1:<ephemeral fake-provider port>
OPENCODE_API_KEY=k
WOT_DATA_DIR=<run-dir>/data
WOT_CONFIG_DIR=<run-dir>/config
WOT_SOCKET=<run-dir>/s.sock            (88 bytes in the smoke run; if the
                                        path were >=100 bytes, a short
                                        /tmp/wote2e-<pid>-<n>.sock fallback)
WOT_WEB=127.0.0.1:<free port>
```

`<run-dir>/config/settings.json` is pre-seeded with
`{"default_model":"fake-main","default_mode":"yolo","passive_learning":false,"compaction":{"enabled":false},"guard":{"stuck":false}}`
(yolo + `--yes` mean no approval prompts; passive off and compaction off
keep stray background provider calls out of the log).

The fake provider subprocess additionally gets `--port 0` (announces the
real port), `--log <run-dir>/provider.jsonl`, `--delay-sec 3.0`,
`--control-file <run-dir>/control.json`, and env `FAKE_STEER_TOKEN=
STEER-TOKEN-4213`, `FAKE_MAIN_MODEL=fake-main`, `FAKE_SUB_MODEL=fake-sub`,
`FAKE_EFFORT=high`.

## Assertions

Harness assertions (must pass on any build): `harness/provider-boot`,
`harness/daemon-boot`, `harness/phase1-turn`,
`harness/phase-finished-turn`, `harness/phase-unknown-turn`,
`harness/sub-run-finished`, `harness/effort-wire`
(sub-agent requests really carry `reasoning_effort=high`).

Feature assertions:

| ID | Check |
|---|---|
| `A` | Earliest *running* `list_runs` snapshot of the delegate run has `model="fake-sub"`, `effort="high"`, and a `context_pct` key whose value is null or a number in `[0,100]` (never fabricated). |
| `B/message-accepted` | The `delegate message` tool outcome during the run is an acceptance (not an error wording, not the current unknown-action error). |
| `B/token-in-sub-requests` | Every later sub-agent provider request (`sub_final` rows) contains `STEER-TOKEN-4213` exactly once. |
| `B/token-in-report` | The finished run's `report` (via `list_runs`) contains the token exactly once and ends with the `STATUS: success` line. |
| `C/finished-run` | `delegate message` to the finished run errors cleanly. |
| `C/unknown-run` | `delegate message` to `run-does-not-exist-9999` errors cleanly. |

"Cleanly" is classified from the tool-output text the model sees (the
provider history carries output text, not the tool's ok flag): the current
build's `action must be start, list, get or cancel` counts as
*feature missing*, broad error wordings (`no such`, `not running`,
`finished`, `unknown`, …) count as clean errors. See the contract
assumptions below — the integrator may need to extend the marker lists in
`probe.py` (`ERROR_MARKERS` / `BROAD_ERROR_MARKERS`) to the final wording.

## Expected results

### (a) Current main (`5532846`, installed `~/.cargo/bin` builds)

Harness mechanics **PASS** (7/13); every feature assertion **FAIL** with
`(feature missing on this build)`; probe exit code `1`. Verified by smoke
run — verbatim excerpt:

```
PASS [harness/provider-boot] fake provider on 127.0.0.1:50230, …
PASS [harness/daemon-boot] wotd pid=39897 version=0.1.0 …
PASS [harness/phase1-turn] `wot chat` exit=0, PROBE_PHASE1_DONE in output=True, …
PASS [harness/phase-finished-turn] `wot chat` exit=0; …
PASS [harness/phase-unknown-turn] `wot chat` exit=0; …
PASS [harness/sub-run-finished] run id=run-4f2f2e241b status=succeeded report=Read the probe workspace file. No steering arrived. STATUS: success - probe sub-agent finished
PASS [harness/effort-wire] sub-agent provider requests=2, with model=fake-sub and reasoning_effort=high: 2; …
FAIL [A] (feature missing on this build) evaluated against a snapshot taken while status=running via list_runs; run keys=['bot', 'finished_ms', 'id', 'job_id', 'kind', 'name', 'parent_session', 'report', 'session', 'started_ms', 'status', 'task']; … problems: model=None (want 'fake-sub'); effort=None (want 'high'); context_pct key absent
FAIL [B/message-accepted] (feature missing on this build) delegate message outcome classification=feature_missing; outcome=action must be start, list, get or cancel
FAIL [B/token-in-sub-requests] (feature missing on this build) sub_final request seqs=[7] steer-token counts per request=[0] (want exactly [1, …])
FAIL [B/token-in-report] (feature missing on this build) finished run report contains steer token 0x (want 1x); …
FAIL [C/finished-run] (feature missing on this build) classification=feature_missing; outcome=action must be start, list, get or cancel
FAIL [C/unknown-run] (feature missing on this build) classification=feature_missing; outcome=action must be start, list, get or cancel
summary: 7/13 assertions passed; failures=['A', 'B/message-accepted', 'B/token-in-sub-requests', 'B/token-in-report', 'C/finished-run', 'C/unknown-run']
```

This is the honest expected state on main: `delegate start`/`list`/`get`
already work (including the wire-level `reasoning_effort=high`), but
`RunInfo` has no `model`/`effort`/`context_pct` fields yet and `delegate`
has no `message` action yet.

### (b) Feature branch (strip fields + `delegate message` merged)

All 13 assertions **PASS**, probe exit code `0`: the running snapshot
carries `model="fake-sub"`, `effort="high"`, `context_pct` present
(number or null); the mid-run message is accepted and the token appears
exactly once in the sub-agent's next provider request and in its report;
finished/unknown message attempts produce clean error outcomes.

## Contract assumptions (integrator: please reconcile)

These were guessed from the current code + the feature description; each
is a place where the merged implementation may legitimately differ:

1. **`RunInfo` field names/types**: `model` (string), `effort` (string,
   e.g. `"high"`), `context_pct` (number 0–100 or null), all
   `#[serde(default)]` so older daemons omit them. If the merged type is
   e.g. `context_percent`, an enum object for effort, or a 0–1 fraction
   under a different name, assertion A needs a one-line update.
2. **`delegate message` payload keys**: guessed `action:"message"`,
   `id:<run-id>`, and the text under **both** `text` and `message` (the
   fake sends both spellings; the tool reads whichever it implements and
   ignores the other). If the merged action uses a different key
   (`content`, `steer`, …), add it to the two arg dicts in
   `fake-provider.py` (`main_delegate_message`, `main_msg_finished`,
   `main_msg_unknown`).
3. **Acceptance/error wording**: unknown yet. The probe classifies tool
   output text with marker lists (above). A success wording containing an
   error marker (or an error wording containing none of the broad
   markers) would misclassify B/C — but B's token-in-request/report
   assertions are wording-independent and remain authoritative.
4. **"Exactly once"**: asserted per later sub-agent *request* and in the
   final report. If the implementation legitimately injects the steering
   text twice (e.g. a system reminder plus the message itself), adjust
   `B/token-in-sub-requests` to "≥1" deliberately, not silently.
5. **Delivery timing**: the message is sent while the sub-agent's first
   provider request is still in flight (provider-side delay), i.e.
   strictly between steps — matching "delivered at the next step". An
   implementation that instead queues it as a new parent-style turn after
   the current step would still satisfy B; one that interrupts mid-step
   would show as an extra `sub_slow_read` row, which B tolerates.
6. **Sub-agent detection**: containment of `# You are a sub-agent` in the
   system prompt. Current main composes the persona sections after the
   built-in prompt, so the marker is not at offset 0 despite shorthand
   descriptions saying it "starts" the prompt.
7. **Scope**: this probe verifies the `list_runs` data contract the strip
   renders from, over the socket — it does not exercise desktop UI
   rendering. Pixel-level strip verification still needs the real UI.
8. If steering lands as a socket `Op` instead of (or in addition to) the
   `delegate` tool action, the phase scripts in `fake-provider.py` need a
   mode switch; the provider-log assertions can be reused as-is.

## Cleanup & safety notes

- The probe stops only the daemon it spawned (`wot daemon stop` under the
  identical env, pid-file verified against the spawned pid, fallback =
  SIGTERM to that pid only). Never `pkill wotd`; the user's real daemon
  (default socket under `~/.local/share/sheys-wot/`) is untouched — all
  probe traffic uses the run-dir socket.
- Run dirs are deleted on success, kept on failure (or with `--keep-dir`)
  and their path is printed, so a failing run's `provider.jsonl`,
  `wotd.log`, and data dir remain inspectable.
- Everything runs on loopback with `OPENCODE_API_KEY=k`; no real provider
  is contacted (`WOT_GO_ROOT` points at the fake).
