# Jobs backend audit — protocol, daemon, and core (read-only)

Scope read in this worktree: `AGENTS.md` Jobs/message-queue sections, `crates/protocol/src/op.rs`,
`event.rs`, `secret.rs` (`JobInfo`/`RunInfo`), `crates/daemon/src/jobs.rs`, `daemon.rs`,
`server.rs`, `crates/core/src/jobs.rs`, `store.rs`, `agent.rs` (unattended/guardian paths),
`crates/core/src/tools/job.rs` (wot-facing) and `delegate.rs`, `crates/cli/src/job.rs`, and the
daemon job tests (`crates/daemon/tests/daemon.rs:2699-2994`). Line numbers are worktree-relative
to those files. No code was run; steer findings are code-path deductions (see §3 caveats).

Two job kinds exist throughout: `agent` (a fresh sub-agent session does `task`) and `script`
(shell, no AI). Jobs never report back to the owning wot (`core/src/jobs.rs:3-9`,
`daemon/src/jobs.rs:443-455` sets `report_to_parent: false`; script path has no parent at all).

## 1. Data available today — per job and per run

### 1a. Per job: `Op::ListJobs` → `ServerMessage::Jobs { jobs: Vec<JobInfo> }`

- Op: `ListJobs { bot: Option<BotId> }` — `protocol/src/op.rs:252-256`. `bot: None` = all wots.
- Reply type: `protocol/src/event.rs:49-53` (`Jobs { req_id, jobs }`).
- Built by `Daemon::job_reply(bot)` — `daemon/src/jobs.rs:62-87`: loads all core `Job`s,
  filters `j.bot == bot` when given, maps 1:1 to `JobInfo` (fields below). Every job-mutating op
  also replies with a fresh `Jobs` list, with different scoping:
  - `CreateJob` → `job_reply(Some(&bot.0))` (that wot's jobs) — `daemon/src/daemon.rs:493`
  - `SetJob` (pause/resume) → `job_reply(None)` (all jobs) — `daemon.rs:495-500`
  - `DeleteJob` → `job_reply(None)` — `daemon.rs:502-505`
  - `RunJob` → `job_reply(Some(&job.bot))`, replied *immediately after start*, before the run
    finishes — `daemon.rs:507-517`. So `last_*` in that reply still describes the previous run.
- `JobInfo` fields — `protocol/src/secret.rs:78-101` (13 fields, all a desktop rail gets):

  | Field | Type | Notes |
  |---|---|---|
  | `id` | string | e.g. `job-<hex><n>` — `core/src/jobs.rs:226` |
  | `bot` | string | owning wot — `secret.rs:81` |
  | `name` | string | ≤60 chars, `[A-Za-z0-9-_ ]` — `core/src/jobs.rs:170-179` |
  | `kind` | string | `"agent"` \| `"script"` — `secret.rs:83-84`, `core/src/jobs.rs:26-27` |
  | `cron` | string | raw 5-field cron (daemon local time) — `secret.rs:85-86`. **No human-readable form exists anywhere on the wire** (no humanize helper in protocol/core search); the UI must render it itself, optionally anchored on `next_run_ms`. Parse accepts 5 fields or `@`-prefixed — `core/src/jobs.rs:80-88` |
  | `task` | string | agent jobs: full task text; `""` for script jobs — `secret.rs:87-88`, stored trimmed `core/src/jobs.rs:231` |
  | `script` | string | script jobs: **full script text**; `""` for agent jobs — `secret.rs:89-90`, `core/src/jobs.rs:232`. This is the script-view source; it is in every `ListJobs` reply (≤16 KiB, §6) |
  | `secrets` | `Vec<String>` | vault secret *names* the script gets as env vars (names only, no values) — `secret.rs:91-92` |
  | `enabled` | bool | pause state — `secret.rs:93` |
  | `next_run_ms` | `number \| null` | epoch ms; `None` = disabled or no future match — `secret.rs:94-95`, `core/src/jobs.rs:51-52`; cleared on pause, recomputed on resume — `core/src/jobs.rs:276-280` |
  | `last_status` | `RunStatus \| null` | status of most recent *finished* run — `secret.rs:96-97` |
  | `last_run_ms` | `number \| null` | finish time of most recent run — `secret.rs:98-99` |
  | `last_summary` | `string \| null` | first ~200 chars of the last report — clipped at `daemon/src/jobs.rs:266` (`clip(report, 200)`) before `record_run`'s own 300-char cap (`core/src/jobs.rs:323`, never binding). For a run skipped >12 h late it is `"skipped: missed by N hours"` with **no run row created** — `daemon/src/jobs.rs:529-536` |

- **Notably absent from `JobInfo`:** `created_ms` — the core `Job` struct has it
  (`core/src/jobs.rs:50`, set at `jobs.rs:235`) but `job_reply` drops it
  (`daemon/src/jobs.rs:70-84`). No "currently running run id/status" field either: while a run
  is in flight `last_status`/`last_run_ms` still describe the previous run (updated only in
  `finish_run` → `record_run`, `daemon/src/jobs.rs:261-268`). A running indicator must be
  derived from `ListRuns` (§4, §5).
- Storage: `<data>/jobs.json` (shared dir sibling of vault) — `daemon/src/daemon.rs:191-192,270-272`;
  whole-file JSON load/save per op — `core/src/jobs.rs:141-165`. Max 20 jobs per wot —
  `core/src/jobs.rs:23,220-224`.

### 1b. Per run: `Op::ListRuns` → `ServerMessage::Runs { runs: Vec<RunInfo> }`

- Op: `ListRuns { job: Option<String>, bot: Option<BotId>, limit: Option<u32> }` —
  `protocol/src/op.rs:283-291` ("of one job, of one wot, or all"). Daemon applies
  `limit.unwrap_or(20).min(200)` — `daemon/src/daemon.rs:518-527`. **No offset/cursor/total.**
- Reply: `protocol/src/event.rs:54-58`. Rows from SQLite `runs` table, newest first
  (`ORDER BY started_ms DESC, id DESC`) — `core/src/store.rs:315-356`.
- `RunInfo` fields — `protocol/src/secret.rs:117-138`:

  | Field | Type | Notes |
  |---|---|---|
  | `id` | string | `run-<last10 of a SessionId>` — `daemon/src/jobs.rs:45-48` |
  | `bot` | string | owning wot |
  | `kind` | string | `"delegate"` \| `"job"` — `secret.rs:123-124`. A **bot-wide** `ListRuns` mixes delegated runs in; filter `kind == "job"` / `job_id != null` client-side for a jobs rail |
  | `job_id` | `string \| null` | job id for job runs; `null` for delegate runs — `secret.rs:125` |
  | `name` | string | job name (delegate names clipped to 60 chars at spawn, `jobs.rs:570`) |
  | `task` | string | **clipped to 500 chars** at run creation — `daemon/src/jobs.rs:186` (`clip(&r.task, 500)`). For agent *job* runs this is the job's task only (the augmented prompt with past-run summaries + notes path is `text`, `jobs.rs:420-436`, and is not stored here; it *is* the first user message of the transcript). For script runs it is **not the script**: `"script: " + first line clipped to 200` — `jobs.rs:472-475`. Get the script from `JobInfo.script` (§1a) |
  | `status` | `RunStatus` | `running \| succeeded \| failed \| blocked \| incomplete \| cancelled` — `secret.rs:103-115` |
  | `report` | string | dual-purpose: agent runs = sub-agent's **full final assistant message** (see truncation below); script runs = scrubbed output tail (see §2). `""` while running — `jobs.rs:188,477` |
  | `session` | `string \| null` | transcript session id for agent runs; **`null` for script runs** — `secret.rs:131-132`, `jobs.rs:189,478` |
  | `parent_session` | `string \| null` | delegate runs only; `null` for all job runs — `jobs.rs:190,449,479` |
  | `started_ms` | number | epoch ms |
  | `finished_ms` | `number \| null` | `null` while running; set by `finish_run` — `core/src/store.rs:299-305`. Duration = `finished - started`, UI-computed (no duration field) |

- There is **no separate `output_tail` field** — `report` *is* the output tail for script runs.
- Agent report production (`sub_outcome`, `daemon/src/jobs.rs:271-344`): on normal completion the
  report is the **entire last assistant message** from the transcript snapshot (`jobs.rs:282-311`),
  stored verbatim (`store.rs:299-305`); `STATUS: failed` as the last `STATUS:` line flips status
  to `Failed` (`jobs.rs:299-310`). On `TurnFailed` the report is the failure message; on cancel
  `"cancelled"`; on pause see §6 guardian mapping (`jobs.rs:313-343`). The 6000-char clip at
  `jobs.rs:247` applies only to the copy delivered to a delegate's parent session, not to the
  stored `report`.
- Failures that never create a run row still land on the job: `run_job` with a deleted wot
  (`jobs.rs:348-359`), busy-cap rejection in `start_sub_agent` before `create_run`
  (`jobs.rs:151-158` → recorded at `jobs.rs:377-384`), and >12 h-late skips (`jobs.rs:529-536`)
  update only `JobInfo.last_*`. A history built purely from `ListRuns` will miss those slots;
  `last_summary` ("skipped…", "could not start…") is the only trace.

## 2. Run output / activity access

### Agent runs — transcript session

- `RunInfo.session` is a real session id. It is created and kind-tagged at spawn:
  `create_session` + `set_session_kind(job|sub)` — `daemon/src/jobs.rs:178-179`; stored on the
  run row at `jobs.rs:189`.
- Access is the standard session machinery, no kind check: `Op::Subscribe { session, since_seq }`
  (`protocol/src/op.rs:144-147`) → server checks only that the session exists
  (`daemon/src/server.rs:321-331`), then sends `Snapshot` (or replays deltas `> since_seq` when
  `since_seq` is given, `server.rs:358-381`) and forwards live `Delta`s.
- `SessionSnapshot` (`protocol/src/event.rs:286-303`) gives: `messages` (user/assistant text only —
  fold keeps just those, `core/src/state.rs:112-137`), `pending_approvals`, `spend`
  (tokens/cost — the only spend data for a run; `RunInfo` has none), `notices`, `pending_secrets`,
  `queue` (queued steer messages, §3).
- Tool-level activity is **only in the delta stream**, not the snapshot: `ToolCallStarted`
  (raw args JSON), `ToolCallFinished` (bounded, scrubbed output), `AssistantTextDelta`,
  `Usage`, `GuardianReview { call, verdict, reason }`, `Paused { reason }`,
  `MessageQueued`/`MessageDequeued`, `TurnCompleted`/`TurnFailed`, `ApprovalRequested` —
  `protocol/src/event.rs:422-584`. A client wanting full activity (including after the fact)
  should `Subscribe { since_seq: Some(0) }` to replay every delta from the durable log
  (`server.rs:376-381`); a plain subscribe (snapshot only) yields messages + queue + spend but
  no tool-call history.
- So: **live AI activity + steer composer both hang off `RunInfo.session`** — subscribe for
  deltas, snapshot for queue/spend, `SendMessage` for steer (§3).

### Script runs — report tail only, full output nowhere

- No session (`session: null`), no transcript, no live stream. The run row is created with
  `report: ""` / `status: Running` at start (`daemon/src/jobs.rs:466-483`); output appears only
  at finish.
- At finish the report is `clip(scrub(output), 4000)` **chars** — `jobs.rs:508-514`
  (scrubbed first, then clipped). The bash output itself is already bounded twice before that:
  per-stream head+tail capture capped at 16 KiB (`core/src/tools/bash.rs:35-75,236-237`,
  `MAX_OUTPUT_BYTES = 16*1024` at `core/src/tools/mod.rs:23`), rendered as
  `exit: <code>\n--- stdout ---\n…\n--- stderr ---\n…` with `[... N bytes omitted ...]` markers
  (`bash.rs:81-89,251-260`), then `bound(..., 16384)` head/tail again (`bash.rs:260`,
  `mod.rs:178-197`). Exit code is embedded in the report text (`exit: 3`); success ⇔ code `"0"`
  (`bash.rs:258-261`). There is **no structured exit-code/timeout field** and no log file on
  disk for script jobs — `start_script` (`jobs.rs:458-517`) writes nothing besides creating the
  bot dir; the captured output lives only in memory until `finish_run`. (Contrast background
  bash *tasks*, which do get `<data>/tasks/<id>.log` — `AGENTS.md:92-97`; script jobs don't use
  that machinery.) Script timeout is fixed 900 s (`jobs.rs:505`, bash max `bash.rs:17`).
- What survives beyond the 4000-char report: nothing. The middle is omitted at capture time and
  again at clip time; the script text itself is fully available via `JobInfo.script` (§1a).

### Retention

- Job runs: newest **30 per job** kept; `prune_runs(job, KEEP_RUNS)` on every finish —
  `daemon/src/jobs.rs:265-268`, `core/src/jobs.rs:29`, SQL delete-not-in-newest —
  `core/src/store.rs:358-366`. Transcript sessions of pruned runs are *not* deleted (only the
  `runs` row goes), but with the row gone the UI has no link from job → session anymore.
- Delegate runs (`job_id = null`) are never pruned (prune is per-job, `jobs.rs:265`).
- Daemon restart: all runs left `running` (agent *and* script) are marked `failed` /
  `"interrupted: the daemon restarted"` at startup — `core/src/store.rs:368-375`,
  `daemon/src/recover.rs:11-14`.

## 3. Steer — sending a message into a sub/job session

Short answer: the ops accept it (there is **no `is_run_kind` refusal** in the send path), but
for a *running* sub-agent the queued message is **stranded** — it does not start when the run
turn ends. Details, all from `daemon/src/daemon.rs` unless noted:

### 3a. Running AI job (agent run in flight)

1. Client sends `Op::SendMessage { session: run.session, text, idempotency_key, options }`
   (`protocol/src/op.rs:153-159`; handler `daemon.rs:461-466`). `send_message`
   (`daemon.rs:1407-1462`) validates only: session exists (`1414`), non-empty (`1415-1417`),
   `≤ MAX_MESSAGE_BYTES` = 200 KiB (`daemon.rs:36,1418-1423`), non-empty idempotency key
   (`1424-1429`), backend + `turn_config` (`1430-1434`). **No session-kind check.**
2. Busy detection: the sub-agent's turn occupies the daemon `running` map
   (`daemon/src/jobs.rs:223-226`). So `busy == true` → the message is queued:
   `MessageQueued { id: key, text }` appended (deduped by key), `TurnOptions` kept in memory
   only (`daemon.rs:206-207,1441-1454`), `Ack` returned, and `drain_queue(session, false)` is
   called as a race guard (`daemon.rs:1455-1457`).
3. That drain attempt **fails and re-queues**: `drain_queue` emits `MessageDequeued{sent:true}`
   (`daemon.rs:1579-1586`), then `spawn_turn` refuses with `Busy` because the sub-agent still
   holds the slot (`daemon.rs:1978-1985`), and `drain_queue` re-appends `MessageQueued`
   (`daemon.rs:1592-1605`). Net state: message visible in `SessionSnapshot.queue`
   (fold: `core/src/state.rs:97-101`), client got `Ack`. Subscribers may see a
   queued→dequeued→queued flicker.
4. **The gap:** when the sub-agent turn actually ends, its wrapper
   (`daemon/src/jobs.rs:230-256`) removes the running slot, calls `finish_run`, indexes, and
   optionally reports to a delegate parent — it **never calls `drain_queue`**. (`drain_queue`
   is called only from `send_message`, `send_queued_now` idle path, and the normal
   `spawn_turn` completion path — `daemon.rs:1456,1533,2030-2035`; sub-agents don't go through
   `spawn_turn`.) Compare a normal chat: on `Completed|Failed|Duplicate` the queue drains,
   on `Paused` it waits (`daemon.rs:2030-2035`). For a job/delegate run the queued steer
   therefore sits in `snapshot.queue` indefinitely until some later trigger:
   - another `SendMessage` to that session while idle — it queues behind, then
     `drain_queue(false)` starts the **oldest** queued message, which may be the stranded
     steer, not the new text (`daemon.rs:1441-1456,1553-1557`); or
   - `Op::SendQueuedNow` while idle → `drain_queue(session, true)` starts the urgent one
     (`daemon.rs:1530-1534`).
5. `Op::SendQueuedNow { session, id }` ("send immediately", `protocol/src/op.rs:160-165`)
   **while the sub-agent is running**: requires the id to be queued (`daemon.rs:1517-1519`),
   marks it urgent, and cancels the running token (`daemon.rs:1520-1535`). The token is the
   same one the sub-agent registered (`jobs.rs:223-226`), so the agent ends as
   `TurnOutcome::Cancelled` (`core/src/agent.rs:722-735` appends `TurnFailed{"cancelled"}`),
   which `sub_outcome` maps to (`Cancelled`, `"cancelled"`) — `jobs.rs:324` — and the **run row
   is finished as `cancelled`** (`jobs.rs:261-268`). But per (4) nothing drains the queue
   afterwards: the urgent steer is stranded in the queue of a now-cancelled run. (In a normal
   chat, `Cancelled` → `drain_queue(only_urgent=true)` runs exactly that message —
   `daemon.rs:2033,1553-1555`.) `Op::Cancel { session }` (`daemon.rs:611-627`) and
   `Op::CancelRun { id }` (§6) have the same cancel-without-drain effect on a sub session.
6. Limits on the steer path: 200 KiB text, key required, per-message `TurnOptions` in memory
   only (lost on daemon restart; queued *text* is durable in the event log). No queue-length
   cap found in `send_message`/`drain_queue`.

### 3b. Finished AI run's session (terminal `RunInfo`, session idle)

- `SendMessage` takes the non-busy path → `spawn_turn(Work::Send)` (`daemon.rs:1459-1461`):
  a brand-new turn **does run** in the same transcript session. There is no refusal for
  `sub`/`job` kinds anywhere in this path.
- But the new turn is still an *unattended sub-agent* turn: `turn_config` re-derives it from
  the session kind — `unattended = true`, `approval = Auto`, `max_steps = 60` (options can
  clamp 1–200), memory read-only, and no `jobs`/`delegate`/`background` tools
  (`daemon.rs:1351-1376,1395-1403`); system prompt is again the sub-agent prompt
  (`daemon.rs:1674-1678`). The approver differs (normal approval hub via `spawn_turn`,
  `daemon.rs:1994`, vs the original run's `AutoApprover(Deny)`, `jobs.rs:219`) but is
  unreachable in practice: the unattended guardian gate intercepts anything needing approval
  before any card (`core/src/agent.rs:1115-1159`, §6). `allowed_tools` from the original
  delegate spec is not persisted on the run, so a steered turn runs with `allowed_tools = None`
  (all unattended-allowed tools) rather than the original narrowing (`jobs.rs:215` is transient).
- **The run record does not reopen.** Nothing updates the `runs` row: `status` stays
  `succeeded/failed/blocked/…`, `report` and `finished_ms` stay at the original finish. The
  steered turn's completion goes through `spawn_turn` only (which *does* drain further queued
  messages, `daemon.rs:2030-2035`, and does `maybe_review`/`route_reply` on completion,
  `daemon.rs:2024-2027`). A UI keying off `ListRuns` will show a terminal run while its
  transcript grows new turns; a UI keying off the session snapshot (`status: Running`,
  `daemon.rs` via `core/src/state.rs:15-18`) sees the activity. These two truths diverge —
  §5.
- Paused (`blocked`/`incomplete`) runs: snapshot status is `Paused`
  (`core/src/state.rs:20`), queue does not drain on pause (`daemon.rs:2034`). Two ways back in,
  both via the session, neither updating the run row:
  - `SendMessage` → new unattended turn as above (history includes the tool result
    `"not run: it needs the owner's approval (…)"`, `core/src/agent.rs:1142-1148`);
  - `Op::Resume { session }` (`protocol/src/op.rs:306-308`) — requires snapshot `Paused`
    (`daemon.rs:1953-1960`), then `Work::Resume` → `agent.resume` appends `Resumed` and
    continues with a fresh `TurnId` and **no new user text** (`core/src/agent.rs:596-604`).
    The model re-steps from history (the blocked call was recorded as not-run); the guardian
    judges again if it re-asks. This is a plausible "continue" surface but its semantics
    vis-à-vis the already-`blocked` run row are undefined by any test/docs found.

### 3c. Script runs

No session exists, so there is nothing to `SendMessage`/`Subscribe` to. Steer is impossible;
the only run-control op is `CancelRun`, which is broken for scripts (§6).

## 4. Live updates — how a desktop learns things

- **No unsolicited job/run broadcasts exist.** `ServerMessage::Jobs`/`Runs` are only ever
  request replies carrying `req_id` (`protocol/src/event.rs:49-58`; sent only at
  `daemon/src/server.rs:266-267` in the reply path). Grep finds no other construction sites in
  the daemon. A job firing on schedule, finishing, being paused by the wot via its `job` tool,
  or a run transitioning `running → succeeded` produces **no message** to connected clients.
- The owner's own session transcript is the only live channel for wot-initiated job changes,
  and only if the desktop is subscribed to that (unrelated) session.
- Cron execution itself: daemon ticks every 20 s (`daemon/src/daemon.rs:1102-1106` →
  `job_tick`, `daemon/src/jobs.rs:520-542`); `take_due` advances `next_run_ms` *before* starting
  (`core/src/jobs.rs:290-308`), so `next_run_ms` changes silently in the store.
- Agent-run liveness: subscribing to `run.session` (§2) gives real-time deltas including
  `TurnCompleted`/`TurnFailed`/`Paused` — but the `RunInfo` finalization (status word from
  `STATUS:` line, `report`, job `last_*`) happens daemon-side *after* `run_turn` returns
  (`jobs.rs:230-239,261-268`), so transcript-terminal ≠ run-row-terminal at the same instant.
- Script-run liveness: nothing until `finish_run`; while running, polling shows
  `status: running, report: ""`.
- Practical consequence: the desktop must **poll** `ListJobs{bot}` / `ListRuns{job|bot}`
  (clients match replies by `req_id`, `crates/client/src/lib.rs:134-135`), optionally combined
  with a `Subscribe` on the open agent run's session for activity deltas. The throwaway web UI
  makes no job calls at all (only generated types mention the ops); the CLI is one-shot
  request/response (`crates/cli/src/job.rs:139-231`). There is no established poll interval.

## 5. GAPS for the planned UI

`[ui-only]` = achievable with today's protocol. `[needs-backend]` = needs new/changed protocol
or daemon behavior.

| Planned surface | Gap | Tag |
|---|---|---|
| Right rail: jobs for current wot | `ListJobs{bot}` returns everything needed (`name/kind/cron/task/script/secrets/enabled/next/last_*`, §1a) | [ui-only] |
| Right rail: running indicator per job | `JobInfo` has no running flag; `last_*` lags during a run. Derive from `ListRuns{bot}` (`status == running`, filter `kind == "job"`) | [ui-only] via polling; push/cheap flag = [needs-backend] (§4) |
| Click job → run history | `ListRuns{job: id, limit}` newest-first (§1b). Hard ceiling: 30 runs kept/job (§2) — more history needs retention change | [ui-only] for ≤30; deeper history [needs-backend] |
| Click run → script output | `report` is scrubbed + clipped to 4000 chars, exit code only embedded in text, no live output, no full log on disk (§2) | tail view [ui-only]; full/live/structured output [needs-backend] |
| Click run → script definition | `JobInfo.script` (full text) + `secrets` names (§1a) | [ui-only] |
| Click run → AI activity (live + replay) | `Subscribe{session, since_seq: Some(0)}` replay + live deltas incl. tool calls/`GuardianReview` (§2); snapshot alone lacks tool detail | [ui-only] |
| AI steer composer (running run) | Ops accept messages, but queued steer never auto-starts when the sub turn ends, and `SendQueuedNow` cancels the run row without starting the steer (§3a.4–5). Workaround exists (re-trigger drain after finish via another `SendMessage`/`SendQueuedNow`) but is fragile | reliable steer [needs-backend] |
| AI steer composer (finished run) | `SendMessage` to the session starts a new unattended turn today (§3b), but the `RunInfo` stays terminal/stale and original `tools` narrowing is lost | works [ui-only] if UI treats it as session continuation; coherent run semantics [needs-backend] |
| Blocked-run surface (`needs_approval`) | `RunInfo.status == blocked` + report text (`jobs.rs:331-334`) and transcript `Paused{NeedsApproval}` delta exist; **no approval card is ever pending to answer** (§6) — there is no "approve this run" op; only `Resume`/new message (§3b) | display [ui-only]; an approve-and-continue flow [needs-backend] (or a product decision to expose `Resume`) |
| Cancel running AI run | `CancelRun{id}` works: cancels token, `Ack` (`daemon.rs:528-537`, `jobs.rs:100-122`); row flips to `cancelled` asynchronously — poll to confirm | [ui-only] |
| Cancel running script run | `CancelRun` **fails**: `cancel_run` requires `run.session` and a `running`-map token (`jobs.rs:107-121`); script runs have neither (spawned untracked, `jobs.rs:484-515`) → `NotFound "no such running sub-agent"` | [needs-backend] |
| Live updates (job fired/finished/changed) | No broadcast (§4); poll `ListJobs`/`ListRuns`, plus optional session subscribe for the open agent run | polling [ui-only]; push [needs-backend] (new `ServerMessage` variants + daemon broadcast) |
| Cron human form ("weekdays 09:00") | Raw cron + `next_run_ms` only; no humanized field/helper (§1a) | [ui-only] (client-side cron rendering) |
| Create job | `CreateJob{bot,name,kind,cron,task,script,secrets}` complete (`op.rs:259-270`, `daemon.rs:468-494`) | [ui-only] |
| Edit job (cron/task/script) | **No update op.** `SetJob` only toggles `enabled` (`op.rs:271-275`). Edit = `DeleteJob` + `CreateJob` (new id; old `runs` rows remain keyed to the old `job_id` and become unreachable from the new job) | [needs-backend] |
| Pause/resume/delete/run-now | `SetJob{enabled}`, `DeleteJob{id}`, `RunJob{id}` all exist and reply fresh `Jobs` (§1a) | [ui-only] |
| Job created-at / per-run model, effort, tools, spend on `RunInfo` | `created_ms` dropped in mapping (§1a); `SubSpec` not persisted (§3b); spend only in transcript snapshot | fields [needs-backend] (spend via snapshot [ui-only]) |
| Delegate runs leaking into jobs rail | Bot-wide `ListRuns` includes `kind:"delegate"` rows; filter client-side (§1b) | [ui-only] |

## 6. Risks / constraints

- **Run sessions are not hidden server-side.** `list_sessions` returns *all* sessions with a
  `kind` field (`core/src/store.rs:553-580`); `sub`/`job` exclusion from chat lists is a client
  duty (`protocol/src/event.rs:274-278`, `AGENTS.md:176`, UI contract). The daemon tests assert
  the kind marker exists (`daemon/tests/daemon.rs:2801-2804,3038-3047`) — i.e. filtering is
  expected downstream.
- **One approval, at creation — and only on some paths.** The wot `job` tool gates
  create/delete/pause/resume behind `Risk::Other` with an approval summary showing the full
  script/task/cron/secrets (`core/src/tools/job.rs:71-130`; `list`/`runs` are read-only,
  `job.rs:73`). The CLI confirms script jobs interactively unless `--yes`
  (`cli/src/job.rs:162-170`). But a direct `Op::CreateJob` from any connected client is **not**
  approval-gated (`daemon.rs:468-494` just calls `jobs.add` with a 1-minute minimum gap vs the
  tool's 15 — `core/src/jobs.rs:208-214`, `tools/job.rs:32-33`). The desktop *is* that trusted
  client, so confirmation UX is the UI's responsibility.
- **Guardian in unattended runs; no approval cards.** Runs are `unattended` with `Auto`
  approval (`daemon/src/daemon.rs:1353-1357`). Free calls run; anything needing approval goes
  to the guardian (`core/src/agent.rs:1115-1159`): secrets-holding calls first via
  `guardian_gate` (autonomous secrets only; else normal rules — which in unattended also end
  at the guardian, `agent.rs:1085-1102,1219-1245`). Outcomes:
  - *allow* → call runs; *deny* → tool error `"blocked by the guardian: …"` fed back to the
    model, run continues (`agent.rs:1129-1135`);
  - *ask* (or guardian unavailable/garbled → ask, `core/src/guardian.rs:117-141`) → tool result
    `"not run: it needs the owner's approval (…)"`, then `Paused{NeedsApproval}` ending the turn
    (`agent.rs:1141-1156,881-889`) → run marked `blocked` with report
    `"blocked, needs the owner: {detail}"` (`jobs.rs:330-334`), job `last_status = blocked`.
    Stuck/spend-cap pauses map to `incomplete` instead (`jobs.rs:335-339`; statuses defined
    `secret.rs:106-115`).
  - Every guardian verdict is logged as `SessionEvent::GuardianReview` in the run transcript
    (`agent.rs:1285-1292`) — visible via subscribe, never in `RunInfo`.
  - A desktop must therefore **not** expect `pending_approvals`/`ApprovalRequested` on a run
    session, and must not present `Op::Approve` as the unblock path (there is no card to
    approve; unblocking is `Resume`/new message per §3b, with the guardian re-judging).
- **No-overlap & scheduling.** `run_job` refuses if the job's newest run is still `running`
  (`jobs.rs:360-371`, `ErrorCode::Busy`); the tick advances `next_run_ms` before starting so a
  crash can't double-fire (`core/src/jobs.rs:290-308`); missed >12 h is skipped (job summary
  only, no run row), <12 h late runs with a lateness note if >5 min (`jobs.rs:437-442,529-536`;
  `MAX_LATE_MS` `core/src/jobs.rs:22`). Tick cadence 20 s (§4).
- **Caps.** Sub-agents: max 4 running overall, 3 per wot (`jobs.rs:26-28,151-158`) — applies to
  agent jobs and delegates; **script jobs bypass this cap** (separate spawn path,
  `jobs.rs:458-517`) though per-job no-overlap still applies. Jobs/wot ≤20; name ≤60 chars;
  agent `task` 1–4000 chars; script 1–16 KiB (`core/src/jobs.rs:23-30,168-205`). Script runtime
  ≤900 s (§2). Steer/message ≤200 KiB (§3).
- **Agent-job context seeding.** Each agent run is a fresh session whose first user message is
  `[Job "name", run <local time>]` + task + summaries of last 5 finished runs (report clipped
  400 chars each) + notes-file path (`<bot dir>/jobs/<slug>/notes.md`, created empty on first
  run) (`jobs.rs:388-455`). Previous-run summaries come from `ListRuns` rows — pruned/failed-to-
  start runs (§1b) silently drop out of that context.
- **Secrets.** Script jobs receive vault values as env vars via the bash tool's `secrets`
  param (`jobs.rs:503-506`); output is scrubbed before storage (`jobs.rs:508`). `JobInfo.secrets`
  exposes names to any `ListJobs` caller — display names only, treat as sensitive-ish metadata.
- **Restart semantics.** Orphaned `running` runs (agent and script) are failed at startup
  (§2); queued steer texts survive in the event log but their `TurnOptions` don't (§3a.6);
  script processes are not resumed or tracked (§3c, §5 cancel gap).

## Proposed data flow

Mapping each planned UI surface to today's ops (or the §5 gap). No new-surface design beyond
this mapping.

| UI surface | Data flow today | Gap ref |
|---|---|---|
| Right rail — jobs list for current wot | On wot select / panel open / after any mutation reply: `Op::ListJobs{bot}` → `Jobs` reply `JobInfo[]` (§1a). Render `name`, `kind`, `enabled`, `cron` (client-humanized), `next_run_ms`, `last_status/last_run_ms/last_summary`. Mutations: `SetJob{id,enabled}` (pause/resume), `DeleteJob{id}`, `RunJob{id}` (`op.rs:271-282`) — each replies a fresh `Jobs` list to render directly | Edit-in-place: [needs-backend]. Created-at: [needs-backend] |
| Right rail — running indicator | Poll `Op::ListRuns{bot, limit}` (filter `kind=="job"`) alongside `ListJobs`; a job is "running" iff a run with `status=="running"` and that `job_id` exists (§4). Optionally `Subscribe` the running agent run's session for pause/complete deltas | Push notification: [needs-backend]; polling [ui-only] |
| Click job → run history | `Op::ListRuns{job: job.id, limit: 30}` → `Runs` reply, newest first (§1b). Row shows `status`, `started_ms`, `finished_ms` (duration computed), `name`. Delegate rows excluded by `job_id` match | >30 history: [needs-backend] |
| Click run (script) → output | `RunInfo.report` from the same `ListRuns` reply (§2): scrubbed, ≤4000 chars, `exit: N` prefix parsed client-side for the code | Full/live/structured output: [needs-backend] |
| Click run (script) → script view | `JobInfo.script` + `JobInfo.secrets` (names) from the rail's `ListJobs` data (§1a) — no extra op | [ui-only] |
| Click run (agent) → activity | `Op::Subscribe{session: run.session, since_seq: Some(0)}` → replayed `Delta`s (tool calls, guardian reviews, text) + live deltas; `Snapshot` in same subscribe gives `messages`/`queue`/`spend` (§2). Unsubscribe on panel close (`Op::Unsubscribe`, `op.rs:148-150`) | [ui-only] |
| Click run (agent) → report | `RunInfo.report` (full final assistant message) + transcript tail from subscribe (§1b, §2) | [ui-only] |
| Steer composer (agent run, running) | `Op::SendMessage{session: run.session, text, idempotency_key}` → `Ack`; message appears in `Snapshot.queue` / `MessageQueued` deltas (§3a). "Send now" button = `Op::SendQueuedNow{session, id}`; remove = `Op::RemoveQueued{session, id}` (`op.rs:162-170`, `daemon.rs:591-606`) | Auto-start after turn + send-now-while-running: [needs-backend] (§3a.4–5); today show queued state honestly from `snapshot.queue` |
| Steer composer (agent run, finished/paused) | Same `SendMessage` → new unattended turn in same session (§3b); activity continues via the same subscription; `Resume{session}` alternative for paused (§3b). Run row in history does **not** change | Coherent run-row semantics: [needs-backend] |
| Cancel run button | `Op::CancelRun{id: run.id}` → `Ack` for agent runs; confirm by polling `ListRuns` until `cancelled` (§3a.5, §6) | Script runs: [needs-backend] |
| Blocked banner on run | `RunInfo.status=="blocked"` + `report` (`"blocked, needs the owner: …"`) from `ListRuns`; detail + `GuardianReview` verdicts from transcript deltas (§6). No approve action exists | Approve-and-continue: [needs-backend]; display [ui-only] |
| Create job (agent/script) | `Op::CreateJob{bot,name,kind,cron,task\|script,secrets}` → `Jobs` reply (§1a, §6 — UI owns the confirmation the CLI/tool paths have) | [ui-only] |
| Freshness overall | Poll loop over `ListJobs{bot}` + `ListRuns{job}` for the open job; session `Subscribe` for the open agent run's deltas (§4). Mutations by the wot (job tool) or cron are only visible on next poll | Push: [needs-backend] |
