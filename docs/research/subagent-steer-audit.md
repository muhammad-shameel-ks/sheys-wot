# Sub-agent steering (`delegate` action `message`) — architecture audit

Read-only trace audit (no code run, no behaviour probed live) against `docs/steer-audit`
@ `5532846` (origin/main). Feature under review: a parent wot sends a message to a
running sub-agent mid-run; a new `SessionEvent` is appended to the sub session's log at
send time and consumed at the next step boundary as a user-role message. Sibling feature:
daemon exposes `RunInfo.model`/`effort`/`context_pct` for a desktop strip.

## Q1 — Step-boundary injection point

### Where "between steps" is

`Agent::run_steps` (`crates/core/src/agent.rs:1408-1447`) is the loop:

```text
1422  for _ in 0..max_steps {
1423      sync_mcp(session, &mut log).await?;
1424      result = step(session, turn, cancel, &mut log).await?;
1425      kick_precompact(session, &mut log);
1426      match result { Done => return, Continue => {} }
1430      if let Some(reason) = self.guard(&mut log) { append Paused; return Paused }
1434  }
```

`guard` (`agent.rs:1452-1474`) is explicitly "checked between steps over the run digest"
and returns `Paused{Stuck|SpendCap}`. One `step` (`agent.rs:1561-1736`) is: auto-compact
check (`1568-1579`) → `history::build_messages` (`1580`) → stream to completion
(`1622-1653`) → append `ToolCallStarted` for every call (`1670-1681`) → `Usage` (`1682-1696`)
→ `AssistantMessageDone` (`1697-1701`) → `exec_calls` (`1711`) → `Continue`.

**The only legal injection point for a steer drained from the store is the top of the
`run_steps` loop body (before `sync_mcp`/`step` at 1423-1424), or equivalently right after
`exec_calls` returns `Proceed` inside `step` — never inside `step` between
`ToolCallStarted` appends (1670) and `exec_calls` (1711), and never during streaming
(`1622-1653`).** At the loop top the previous tool batch is fully finished (every call has
a `ToolCallFinished`: sequential `agent.rs:2198`, parallel wave `1864-1873`), so
injecting there cannot split a batch.

### How per-step history is constructed (both, and they must agree)

1. **Loaded once per run, then kept current in memory.** `run_steps` does the "one full
   load of the run" (`agent.rs:1414-1421`): `RunLog::new(store.events_since(session, 0))`.
   Every event the run itself appends is recorded back via `append_logged` →
   `log.push_logged` (`1317-1328`, `758-762`). The comment at `1414-1417` is load-bearing:
   *"Events committed by others mid-run (a queued message, a rewind) are picked up by the
   next run's load"* — i.e. by default an externally appended steer is **invisible to the
   running turn**. `RunLog` also carries two incremental folds updated per append:
   the `compact::context_tokens` digest (`456-483`, `observe_token` `796-875`) and the
   stuck-guard digest (`478-480`, `stuck::GuardDigest`).
2. **Rebuilt from the log slice every step.** `step` calls
   `history::build_messages(system, log)` (`1580`) which folds the whole (post-rewind,
   post-compaction-cut) log into provider messages (`crates/core/src/history.rs:79-174`).
   Overflow-retry rebuilds again (`1599`), compaction rebuilds come free. There is no
   in-memory `Vec<ChatMessage>` appended to across steps — anything the builder pushes
   ad-hoc onto `messages` in `step` would vanish on overflow-retry (`1589-1609`),
   resume (fresh load, `1399-1406`+`1418`), and compaction. **A steer must enter history
   only as a log event interpreted by `build_messages`.**

Precedent for ingesting external events mid-run already exists: `secret_request` polls
`events_since(session, since)` and `push_logged`s foreign events into the run log
(`agent.rs:2388-2405`, wake via journal broadcast `2413-2435`). The steer drain should
generalise that pattern to the step boundary.

### The seq-position trap (the hard part)

A steer appended *at send time* lands at its send-time seq, which is usually **mid-step**:
between `AssistantTextDelta`s and `ToolCallStarted`s during streaming, or between
`ToolCallStarted` and `ToolCallFinished` during `exec_calls`. If `build_messages` renders
it like `UserMessage` at that position (`history.rs:116-120`: flush pending assistant,
close unresolved calls with synthetic `[interrupted]` results, push user message), the
rebuilt prompt gets: assistant-with-tool-calls → synthetic interrupted tool results →
steer user message → the real `ToolCallFinished` results. That is wrong twice over
(duplicate/synthetic results, and tool results after an intervening user message —
providers generally require tool results to answer the preceding tool-calls message).

Therefore with a single send-time event, **`build_messages` must defer emission**:
buffer `SteerReceived` while walking, and emit it (as its own user message) only when
the pending assistant is flushed *and* no tool calls are unresolved — concretely at the
first of: last `ToolCallFinished` of a batch (unresolved empties), `AssistantMessageDone`
with no calls, `UserMessage`/`Resumed` (after their flush+close), or end-of-log. This is
a pure function of the log, so resume/compaction rebuilds reproduce it byte-identically.
The framing text must be a fixed code constant applied to stored fields only
(e.g. `[Parent wot message, mid-task]:\n{text}`) — no seq, no timestamp, no step number.

A second, purely mechanical trap in the drain: the running `RunLog`'s last seq is not a
safe cursor. Sequence: agent appends `ToolCallStarted` seq 10 (in log) → steer seq 11
(external) → agent appends `ToolCallFinished` seq 12 (in log, `log_last = 12`).
`events_since(12)` then misses seq 11 forever *in this run*. The drain needs its own
scan cursor (like `since` in `secret_request`, `agent.rs:2388-2397`), must dedupe events
already in the log (by seq, not by `seq > log_last`), and must insert missed events in
seq order — `push_logged` appends at the end (`761`), which for a between-steps drain is
semantically the boundary position and matches the deferred history rule, **provided**
the token/guard folds are forced to rebuild (`tok_dirty`/`guard_dirty`, cf.
`observe_token` `804-811`/`observe_guard` `768-772`) when insertion is not a clean tail
append, so the live digest equals the whole-log fold. Persistence/seq allocation itself
is safe: `Store::append` runs in an `Immediate` transaction computing `MAX(seq)+1`
(`crates/core/src/store.rs:515`, `540-545`), so external and agent appends interleave
without gaps or dup seqs.

### Compaction tiers (`crates/core/src/compact/`)

- **Shake**: `plan_shake` only stubs old `ToolCallFinished` outputs (`mod.rs:480-504`);
  unaffected except token totals — the steer must be counted in all three token walkers
  with identical grouping: `RunLog::compute_tokens` (`agent.rs:554-…`), `RunLog::observe_token`
  (`796-875`), and `compact::built_messages_tokens` (`mod.rs:261-372`), plus
  `compact::event_tokens` (`223-241`, used for post-Usage deltas in `context_tokens`
  `376-405`). These walkers are documented to mirror `build_messages` "rule for rule"
  (`mod.rs:254-259`); the parity test at `mod.rs:1138-1245` must gain a mid-batch steer
  fixture. `context_tokens` trusts the last `Usage` only after the last
  `Compacted`/`Shaken` (`380-402`) — a steer after that Usage is counted via
  `event_tokens`, so returning 0 for it (the current wildcard) silently undercounts.
- **Cut points**: `cut_points` treats `UserMessage` as an unconditional boundary
  (`mod.rs:413-414`) but guards step starts with `!unfinished_calls` (`415-421`, impl
  `442-456`). A steer event is **not** a safe unconditional cut (its seq is mid-batch).
  Recommendation: steers are never cut points; the next genuine boundary covers them.
  If a cut nevertheless falls after a steer, the steer is in the discarded region and
  must reach the summarizer/snap archive: today `summary::serialize` (`summary.rs:28-70`)
  and `excerpts` (`73-96`) only emit `UserMessage`/assistant/tool lines and drop unknowns
  (`_ => {}` at `65`/`88`) — add a `[Steer]: …` (or `[User]`) line in `serialize` (snap
  uses the same function, `snap.rs:123`) and include steers in `excerpts` so the memory
  save pass (`mod.rs:757-782`) sees them. `remote` compaction rebuilds via
  `build_messages` (`mod.rs:739-743`) and is covered by the history arm.
- **PreCache** (`kick_precompact`, `agent.rs:1244-1301`): snapshots the log at a step
  end; a steer arriving after the snapshot but before commit does not invalidate a ready
  summary — the commit check validates base seq + that `first_kept_seq` is still a cut
  point (`mod.rs:628-639`), which steers (non-cut-points) don't disturb.
- **Auto-compact at step start** (`1568-1579`) runs *before* `build_messages` over the
  drained log, using the digest `context_hint` (`agent.rs:1213-1215`,
  `mod.rs:603-605`). Draining at loop top means the steer participates in (and may be
  summarized by) that compaction — correct and deterministic, at the cost of added
  latency (see Q4).

### Guard semantics — a decision the builder must make explicitly

`GuardDigest::observe` resets the run on `UserMessage` and on `Resumed`
(`crates/core/src/stuck.rs:88-98`): tokens zeroed, ring/pending cleared (`63-70`).
Treating a steer *exactly* like a user message in the guard would (a) clear `pending`,
so in-flight `ToolCallFinished`s find no pending call and never enter the ring
(`111-121`), and (b) reset run tokens, letting repeated steers evade `max_run_tokens`
(`agent.rs:1463-1472`). Recommended: **steer does not reset the guard run** (keep
`pending` and token total; optionally clear the action ring/monologue state so a
redirected model isn't instantly re-paused for the pre-steer loop — but pending must
survive). The same choice applies to `state::fold`'s run-start tracking
(`crates/core/src/state.rs:105-107`, `310-315`): do not add steers to `run_starts`, or
`SessionUsage.run_tokens` resets per steer and diverges from the guard.

### Guardian — do not reuse `UserMessage`

`guardian::recent_instructions` (`crates/core/src/guardian.rs:82-94`) takes the last 3
`UserMessage` texts as "the owner's recent instructions" authorizing risky calls. A
steer is parent-*model* text, not owner text. This alone disqualifies reusing
`UserMessage` for steers (see Option C), and the builder must keep a dedicated variant
out of `recent_instructions` (no change needed there if the variant is distinct).

## Q2 — Event & fold

### Declaration

`SessionEvent` is one serde-tagged enum (`crates/protocol/src/event.rs:565-743`,
`#[serde(tag="type", rename_all="snake_case")]`); `MessageQueued`/`MessageDequeued`
(`634-642`) are the closest precedent — history-invisible, snapshot-folded into
`SessionSnapshot.queue` (`event.rs:349-351`, folded at `state.rs:126-130`).
`ts-rs` bindings regenerate via `just types` (AGENTS.md; `#[ts(export…)]` on the enum).

### Where a new variant is silently dropped today (all compile via wildcards)

Most folds match with `_ => {}` arms, so adding a variant compiles everywhere while
being ignored in exactly the wrong places. Every one of these needs an explicit arm:

| Site | Effect if missing |
|---|---|
| `history::build_messages` (`history.rs:168`) | Steer never reaches the model |
| `RunLog::compute_tokens` + `observe_token` (`agent.rs:862`) | Token estimate undercounts; auto-compact threshold wrong |
| `compact::built_messages_tokens` (`mod.rs:366`), `event_tokens` (`239`) | `context_tokens` parity broken |
| `compact::cut_points` (`mod.rs:422`) | (Deliberate non-cut — see Q1, document it) |
| `summary::serialize`/`excerpts` (`summary.rs:65`, `88`) | Steer lost when compacted/memory-saved |
| `stuck::GuardDigest::observe` (`stuck.rs:153`) | Desirable *only* with the Q1 decision made consciously |
| `state::next_status` (`state.rs:12-24`, wildcard `22`) | OK as-is: steer keeps `Running` |
| `state::fold_numbered_timed` 1st pass (`state.rs:136`) / 2nd pass (`294`) | Steer invisible in snapshots |
| `tools::sessions` transcript renderer (`crates/core/src/tools/sessions.rs:354-450`) | `sessions read/grep` won't show the steer (should-fix for parent visibility) |
| `next_status` in store append (`store.rs:538`) | Automatic once above is decided |

Store/journal need **no** changes: `kind_tag` extracts the wire `type` generically
(`store.rs:190-200`), `Journal::append` broadcasts any committed event
(`crates/core/src/journal.rs:31-55`), and the daemon server replays/forwards by seq
with gap-recovery (`crates/daemon/src/server.rs:452-512`).

### Snapshot fold + `SessionSnapshot` fields

`fold_numbered_timed` (`state.rs:77-324`) builds `messages` (user/assistant bubbles),
`notices` (compacted/skill_learned, `219-293`), `queue`, `pending_*`, and usage
counters. Two coherent shapes for a steer:

- **As a user `Message`** (needs a `TurnId` in the variant — must be *unique per steer*,
  generated at send, stored in the event): renders as a bubble mid-transcript in both
  snapshot and (with a matching desktop arm) live views. Collision warning: reusing the
  running turn's id makes desktop keys `msg/{turn}` collide with the original user
  message (`apps/desktop/src/main.rs:3713`, `3927`).
- **As a `Notice`** (`state.rs:235-255` pattern, `at_message = messages.len()`):
  renders as a pill; no turn-id needed. But then the steer text lives only in the
  notice detail, and late joiners see it — fine.

Either is defensible; **live delta rendering must match the snapshot shape exactly**
(see Q6 for the failure mode if they diverge). A third option — a new
`SessionSnapshot.pending_steers` field (with `#[serde(default)]`, `event.rs:331-352`
pattern) — is only needed if the daemon wants to surface *unconsumed* steers; that
implies a consumed/unconsumed distinction in the fold (cf. `queue`), i.e. the two-event
Option B below.

### Desktop fold

Desktop does not deserialize `SessionEvent` typed — it matches the JSON `type` string in
`apply_delta` (`apps/desktop/src/main.rs:3873-4407`); unknown types fall to the catch-all
at `4386-4390` (seq still advances at `3888`, dedupe at `3885`, no crash). Snapshots are
applied generically from `messages`+`notices` (`3632-3835`). So a new variant breaks
nothing loudly; it is simply invisible live until a resubscribe, then appears (if the
core fold emits it) — a live/snapshot divergence the builder must close with one
`apply_delta` arm mirroring the snapshot choice (Notice pattern at `4208-4213` for
notice-shaped, `user_item` at `3925-3938` for message-shaped). The throwaway web UI has
the same string-switch shape and likewise ignores unknown delta types
(`apps/web/index.html:412-469`, no default arm) — safe, but the steer will be
invisible there until added; acceptable for a debugging UI, note it in the PR.

## Q3 — Today's behaviour if `send_message` targets a running sub session (trace)

Daemon `send_message` (`crates/daemon/src/daemon.rs:2234-2300`): session must exist
(`2241`); if `busy` (session in the `running` map, `2263-2267`) or the folded queue is
non-empty (`2268-2269`), it appends `MessageQueued{id,text}` (`2275-2281`, deduped by
id inside the queue check at `2270`), stores per-message `TurnOptions` in memory
(`2271-2274`), and returns `Ack` — the sender is told nothing about queue-vs-steer.
Sub-agents *are* in `running`: `start_sub_agent` inserts the token before spawning
(`crates/daemon/src/jobs.rs:263-267`).

**The queue drain that normally follows a turn exists only in `spawn_turn`**
(`daemon.rs:2990-3058`): after the turn, `running.remove` (`3040-3043`), then
`Completed|Failed|Duplicate|None → drain_queue(false)`, `Cancelled → drain_queue(true)`,
`Paused → nothing` (`3050-3055`). `drain_queue` (`2396-2541`) pops the head (or the
urgent id), calls `spawn_turn(Work::Send)` (`2481`), and only then appends
`MessageDequeued{sent:true}` (`2486-2493`).

**`start_sub_agent` does not use `spawn_turn` and never drains.** Its spawn
(`jobs.rs:272-298`): `agent.run_turn(...).await` (`274`) → `sub_outcome` (`275`) →
`running.remove` (`276-279`) → `me.finish_run(&started, status, &report)` (`280`,
`303-313`, unconditional `UPDATE runs SET status…` at `store.rs:367-373`) →
`index_session` (`281`) → optional report-to-parent `send_message` (`282-297`). No
`drain_queue` anywhere in that path. (The desktop already documents this:
"a message sent to a running agent run queues but never drains when the turn ends
today" — `apps/desktop/src/jobs_page.rs:1812-1821`.)

### Exact failure sequence

1. Sub run running; someone (desktop composer on the transcript, CLI, or a future
   `delegate message`) sends to the sub session. `send_message` queues it
   (`MessageQueued`, Ack). Stranded-in-log from this moment.
2. Sub turn completes: `finish_run` marks the run `Succeeded/Failed/…`; the queued
   message is *not* drained. It sits in `SessionSnapshot.queue` forever (until a
   rewind). The `Ack` from step 1 was already a lie by omission.
3. **Zombie turn (deterministic):** any *second* `send_message` to that session now
   sees `busy=false` but `queue` non-empty (`2269`), queues its own text, rechecks
   `!running && !waiting_on_user` — status is `Idle` after `TurnCompleted`
   (`state.rs:21`) — and calls `drain_queue(session, false)` (`2292-2293`). Drain
   spawns a brand-new turn (`Work::Send`) in the finished sub session: fresh
   `UserMessage`, transcript grows after the run row is terminal, report/`STATUS`
   already recorded from the *first* turn, parent already notified. Worse, that zombie
   turn is built via `turn_config`, which for run kinds sets `unattended=true` but
   `allowed_tools=None` (`daemon.rs:2168-2191`) — unlike the original run whose spec
   tools were applied after config (`jobs.rs:256`) — so a `read_only` delegate's zombie
   turn runs with the *full* tool registry (bash/write included, subject to guardian).
4. **Zombie turn (race):** even a single send can hit the window between
   `running.remove` (`jobs.rs:276-279`) and `finish_run` (`280`): `busy=false`,
   `queue` empty → `spawn_turn` claims the slot (`daemon.rs:2997-3009`) and starts a
   second turn concurrently with `finish_run` writing the terminal status/report
   computed from the first turn only. `sub_outcome`'s report is read at `275`, before
   either.
5. Paused case differs: after `Paused{NeedsApproval|Stuck|…}` the status is `Paused`,
   so `waiting_on_user` (`2357-2364`) blocks the speculative drain in step 3 — the
   message strands quietly instead (see Q5). A later manual `Op::Resume` turn that
   completes *will* drain the queue via `spawn_turn`'s post-turn drain (`3052`),
   running the stranded text as a fresh attended-style turn in the sub session.

So: a naive `delegate message` built on `send_message` inherits stranded-queue +
zombie-turn semantics, with a tool-widening twist. The builder must (a) reject sends to
non-running runs at the daemon entry point, and (b) ensure steer delivery never routes
through `MessageQueued`/`drain_queue` for run-kind sessions (or guard `drain_queue`
against run kinds whose run row is finished).

## Q4 — Cancellation granularity

`start_sub_agent` passes a child of the shutdown token (`jobs.rs:263`, inserted in
`running` at `264-267`); `cancel_run` cancels exactly that token
(`jobs.rs:135-157`, reached from `Op::CancelRun` `daemon.rs:952-961` and delegate
`cancel`). The token is polled with `biased` `tokio::select!` at:

- stream open (`agent.rs:1582-1586`, overflow retry `1600-1604`),
- every streaming recv (`1623-1631` → `finish_cancelled`),
- parallel tool wave (`1839-1856`: drops futures, appends `cancelled` finishes),
- approval wait (`2145-2165`) and tool exec (`2188-2195`: dropping the tool future),
- guardian review (`2268-2274`, itself capped at 10 s, `guardian.rs:98`),
- secret wait (`2413-2419`).

Notably **not** polled during: `sync_mcp`'s `hub.ensure(…, 8s)` (`agent.rs:997-999`,
called at every step top, `1423`), and compaction's model calls (`compact::run` →
summary stream loop `summary.rs:216-222`, memory `curate` `mod.rs:763-774`) — a cancel
during those lands only at the next select.

Bash under cancel: the sequential path drops `tool.call`'s future (`2194`); bash sets
`kill_on_drop(true)` (`crates/core/src/tools/bash.rs:198`) so dropping kills the shell
child — but the timeout path's process-group kill (`-KILL -- -pid`, `290-295`,
`process_group(0)` at `224`) is *not* taken on the cancel-drop path; grandchildren
outside the direct child surviving is possible (not determinable from code alone —
depends on the command's own process tree; flag, don't chase).

**Worst-case steer latency** = the remainder of the current step, because steers are
only drained at the boundary and do not cancel anything: rest of the model stream
(unbounded — no timeout in the recv loop) + the full in-flight tool batch (each bash
up to its timeout: 120 s default / 900 s max, `bash.rs:16-17`, `185-189`; sequential
calls sum) + guardian (≤10 s if invoked) + next step's `sync_mcp` ensure (≤8 s) +
possible auto-compaction model call before the prompt is rebuilt (`1568-1580`). If the
current step is the final one (no tool calls), the steer is never seen at all — the
turn completes. This must be documented in the `delegate message` tool description so
the parent model doesn't promise instant redirection.

## Q5 — Paused / blocked sub-agents

How a sub run pauses:

- **Guardian ask (`NeedsApproval`)**: unattended branch (`agent.rs:2076-2119`) — guardian
  `Ask` (or a non-autonomous secret) appends a failed `ToolCallFinished`
  ("not run: it needs the owner's approval", `2101-2108`) and returns `Blocked`;
  `step` appends `Paused{NeedsApproval}` (`1714-1723`). `sub_outcome` maps it to
  `RunStatus::Blocked` (`jobs.rs:356-362`).
- **Stuck / spend cap**: `guard` after a step (`agent.rs:1430-1433`) or step-limit
  (`1435-1446`) → `Paused{Stuck|SpendCap}` → `Incomplete` (`jobs.rs:363-368`).
- **Guardian denied ×3**: `Paused{GuardianDenied}` (`agent.rs:1724-1733`) → `Incomplete`.

In all cases `start_sub_agent`'s spawn removes the token and calls `finish_run`
(`jobs.rs:276-280`): **the run row is terminal (`Blocked`/`Incomplete`) and the parent
has been (or will be) notified with that status.** Nobody resumes unattended runs
automatically — there is no resume path in `jobs.rs`/`recover.rs` (startup recovery
* fails* orphaned running runs, `recover.rs:11-14`, `store.rs:437-443`, and repairs
running/awaiting sessions to `TurnFailed`, leaving `Paused` alone, `recover.rs:101-123`).
The only resume is a human `Op::Resume` (`daemon.rs:1084`, `2974-2988`: requires
`Paused` status, spawns `Work::Resume` → `agent.resume` appends `Resumed` + fresh
`run_steps`, `agent.rs:1399-1406`). Note that resumed turn does not update the run row
(generic `spawn_turn` has no run hook) and does not re-apply the delegate's tool spec —
pre-existing gaps the steer feature should not silently rely on.

Consequences for "delivered at next step" while paused:

- There *is* no next step: `run_steps` has returned and the token is gone. A steer
  appended now can only be consumed if a human resumes the session — at which point it
  lands in a *resumed* turn whose run row already reported `Blocked` to the parent.
  Consumption itself would be order-safe (single log, `Resumed` flushes/closes in
  `build_messages` `130-133`; deferred steers must emit at/after `Resumed`), but the
  semantics ("parent steers a run that already reported blocked") are wrong.
- **Recommendation: daemon rejects steers for any run whose status is not `Running`
  (including `Blocked`/`Incomplete`), and rejects when the session has no live token
  in `running`.** That makes "delivered at next step" well-defined: only a live
  `run_steps` loop can consume it.
- Out-of-order risk if rejection is skipped: a steer appended while paused + a queued
  `MessageQueued` (Q3 step 5) + a manual resume → resumed turn consumes the steer
  mid-turn, then the queue drains after it — the parent's interruption arrives one
  whole turn late, after the owner already intervened. Rejection eliminates the class.
- TOCTOU: status check then append vs `finish_run` are not atomic w.r.t. each other
  (runs `UPDATE` `store.rs:367-373` vs events append `store.rs:503-563` are separate
  transactions; the `running.remove` at `jobs.rs:276-279` precedes `finish_run`).
  Holding the `running` map lock across check+append (and checking token presence
  under it) shrinks the window to "turn ended between append and its next step" —
  steer in log, run completes unseen. That residue is inherent and acceptable *if* the
  tool result wording says "delivered to the sub-agent's log" rather than "seen".

## Q6 — Jobs page surface

Run transcripts are ordinary session subscriptions: `RunInfo.session`
(`crates/protocol/src/secret.rs:131-132`) → Jobs page "Open transcript"
(`apps/desktop/src/jobs_page.rs:1160-1170`, `1797-1810`) → `open_session_by_id`
(`apps/desktop/src/main.rs:5171-5206`: subscribes `since_seq: null`, lands on the chat
page; placeholder sessions get `kind = "chat"` at `5176` — cosmetic). Rendering is the
generic chat transcript (`apply_snapshot_inner` `3632-3835` for snapshots,
`apply_delta` `3873-4407` live) — there is no sub/job-specific transcript renderer, and
`SessionSnapshot` carries no `kind` (`event.rs:331-352`).

Therefore:

- A steer renders sanely **iff** core fold + desktop live arm agree (Q2): snapshot
  rebuilds are wholesale replaces (`3652-3667`), so a resubscribe converges; the risk
  is only the live window where the steer is invisible (unknown-type catch-all,
  `4386-4390`) and then pops in on the next snapshot — including possibly *reordering*
  relative to assistant text streamed in between if the live arm is a Notice but the
  snapshot is a Message (or vice versa).
- Seq assumptions: desktop dedupes `seq <= ses.seq` (`3885-3888`); daemon forwarding
  expects `last+1` continuity and replays gaps from the store (`server.rs:488-512`).
  A steer is one ordinary seq'd event (store `MAX(seq)+1`, `store.rs:540-545`) — no
  event-count assumption anywhere breaks. Notice keys embed seq (`notice/mcp-{seq}`,
  `main.rs:4209`) — a steer notice keyed the same way is stable.
- `jobs_page.rs` itself only parses `RunInfo` fields explicitly (`parse_run`,
  `375-395`; `RunRow` `45-57`) — steer events don't touch it, but the strip fields
  (Q7) are invisible there until `parse_run`/`RunRow` gain them. The stale copy at
  `1812-1821` ("queues but never drains… Open transcript to follow along") must be
  updated when steering lands.
- Desktop transcript *window* (`visible_from`, `3764`) and item gens are content-
  agnostic; no change needed.

## Q7 — Strip data (`RunInfo.model`/`effort`/`context_pct`), secondary

Current state: `RunInfo` has no model/effort/context fields
(`crates/protocol/src/secret.rs:120-138`); the `runs` table mirrors that
(`store.rs:81-94`, insert `345-365`, select `396-424`); `Op::ListRuns` is a bare
`store.list_runs` passthrough (`daemon.rs:942-951`); desktop polls it ~every 10 s
(`apps/desktop/src/main.rs:4831-4837`, op at `jobs_page.rs:193-195`, limit 30).

Cheapest correct `context_pct` for running runs, in order:

1. **Do not** call `subscribe_snapshot`/`store.snapshot_with_events` per run per poll.
   That path parses the *entire* log JSON (`store.rs:658-679`, `events_since_timed`
   `585-616`) and the `(session, seq)` snapshot cache (`daemon.rs:1431-1459`,
   `171-193`) *always misses* for a running session because every delta bumps `seq` —
   so each 10 s poll would re-parse + re-fold + re-enrich (including a full
   `system_prompt` rebuild and `compact::context_tokens` walk, `1470-1509`) **per
   running run**. That's the trap.
2. **Targeted last-Usage query** (precedent: `last_assistant_text` `store.rs:692-731`,
   `last_turn_failed_message` `906-922`, `last_pause_reason` `926-942`): one indexed
   row — `events_session_kind` index exists (`store.rs:109`) — e.g.
   `SELECT payload FROM events WHERE session_id=? AND kind='usage' ORDER BY seq DESC
   LIMIT 1`, parse one payload, take `spend.input_tokens`. This is exactly the core
   fold's context fallback (`state.rs:316-321`) without the fold. Enrich **only
   `Running` runs** in the `ListRuns` handler (≤4 concurrent, `jobs.rs:27-28`), after
   the cheap `list_runs` query.
3. Window denominator: settings window override else `compact::context_window(model)`
   (the same resolution as `enrich_snapshot_usage`, `daemon.rs:1479-1493`) using the
   run's *effective* model (below). Caveat to document: last-Usage input is the prompt
   size at the last completed step; after a `Compacted`/`Shaken` it overstates until
   the next step's Usage (the trust rule in `compact::context_tokens`, `mod.rs:382-402`
   ignores pre-compaction Usage). For a strip gauge that's acceptable; if precision
   matters, also fetch the newest `usage|compacted|shaken` seqs in the same indexed
   style and fall back to `None` when compaction is newer — still O(1) rows.
4. `model`/`effort`: capture the *effective* values at start, not the raw spec.
   `start_sub_agent` builds `TurnOptions` from `spec.model`/`spec.effort`
   (`jobs.rs:233-247`), then `turn_config` resolves defaults (model fallback
   `daemon.rs:2132-2136`, effort defaulting `2211-2221`, `unattended` rules
   `2168-2176`). Record `cfg.models[0]` / `cfg.effort` after `turn_config` returns
   (`jobs.rs:248-256` is the capture point), persist via new `runs` columns +
   `migrate()` ALTER pattern (`store.rs:112-139` sessions pattern), `#[serde(default)]`
   on the protocol fields for old/new daemon-client skew (AGENTS.md compat rule).
   Script runs (`jobs.rs:498-515`) have no model — leave empty/`None`, strip hides it.
   Every `RunInfo` constructor and the `create_run`/`list_runs_where` column lists
   must be updated together, plus desktop `parse_run`/`RunRow`.

## Recommended design (pick one)

**Option A — single send-time event + deferred history emission (recommended).**
Matches the expected shape; durability/audit from send time; no zombie-turn surface.

- Protocol: `SessionEvent::SteerReceived { turn: TurnId /*unique per steer*/,
  id: String, from_bot: String, text: String }` (`event.rs:570` enum). `id` is the
  idempotency key on append; `turn` is a fresh id so snapshot/desktop keys never
  collide with the running turn.
- Daemon entry (`Delegator::message` in `crates/core/src/tools/delegate.rs:80-97`
  trait + `Handle` in `crates/daemon/src/jobs.rs:590-673`): look up run by id **scoped
  to the calling bot** (pattern: `get` `651-659`, `cancel` `668-672`); reject unless
  `status == Running`, session present, kind is a delegate run (not script/`job`
  cron runs — decide explicitly; job runs have `parent_session: None`), and a token is
  present in `running` — checked *and appended under the `running` lock* where
  feasible. Reuse the `send_message` caps: non-empty, `MAX_MESSAGE_BYTES`
  (`daemon.rs:2242-2256`). Append via `journal.append(..., Some(id))` so retries
  dedupe at the store (`store.rs:517-530`). **Never** route through
  `MessageQueued`/`drain_queue`.
- Agent drain: at the top of the `run_steps` loop (`agent.rs:1422`, before
  `sync_mcp`), fetch `events_since(session, cursor)` with a *separate scan cursor*,
  skip seqs already in `RunLog`, `push_logged` the rest (generalising
  `agent.rs:2394-2405`); force fold rebuild if any insert wasn't a tail append.
- History: buffer-and-defer in `build_messages` (Q1 rule), fixed framing constant;
  mirror in `compute_tokens`/`observe_token`/`built_messages_tokens`/`event_tokens`
  (count at emission, `estimate + 4`, set `last_user_len`), `serialize`/`excerpts`
  (`[Steer]:`), sessions renderer (`[seq N] [Steer]:`); **no** cut point; **no** guard
  reset (keep pending+tokens; optional ring clear); **no** `run_starts` entry;
  **no** `recent_instructions` (guardian) inclusion.
- Snapshot/desktop: fold steer to a user `Message` (turn = event's turn) — or Notice,
  but pick one and mirror it in `apply_delta`; update the jobs-page honest copy
  (`jobs_page.rs:1812-1821`).
- Defence in depth for Q3: guard `drain_queue`/`send_message` spawning turns in
  run-kind sessions whose run row is finished (check `get_run` status before
  `spawn_turn` for `kind=sub|job`), so the pre-existing zombie path can't resurrect a
  finished run even via the generic composer.

**Option B — two-phase (pending + delivered-as-UserMessage-at-boundary).** Daemon
appends `SteerReceived` at send (history-invisible, like `MessageQueued`); the agent,
at the boundary, appends `SteerDelivered{text, turn: fresh}` itself via
`append_logged`. History/token folds then treat `SteerDelivered` *exactly* like
`UserMessage` at its natural (boundary) seq — no deferred-emission logic anywhere,
cut-point-by-UserMessage is safe, snapshot shows pending steers via a new
`pending_steers` snapshot field until delivered. Costs: two variants, a delivered-set
scan (pure fold over the log), new snapshot field + desktop pending pill. This is the
lower-risk history implementation if the builder balks at Option A's deferral; the
consumed event must still be a *distinct* variant (not `UserMessage`) for the guardian
reason in Q1, with history/token arms copied from `UserMessage`.

**Option C — reuse `UserMessage` at send time. Reject.** Mid-batch seq position breaks
tool-result ordering (Q1 trap); resets guard run + run-tokens (steer-spam evades spend
cap); feeds parent-model text into guardian owner-instructions (`guardian.rs:82-94`);
snapshot/desktop turn-key collisions. Also **notify-only channel (no event)** is
rejected: loses durability/audit, still needs an event for rebuild parity, and the
per-turn `Agent` is constructed inside the sub spawn (`jobs.rs:257-274`) so a channel
registry is extra plumbing for a strictly worse story.

Note on reachability: with `wait: true` (the default) the parent is blocked inside
`delegate`'s `wait` (`delegate.rs:226-244`, daemon `Handle::wait` `jobs.rs:625-649`)
until the run finishes — it cannot issue `message` from that turn at all. Steering is
only reachable with `wait: false` (report arrives later, `delegate.rs:220-225`) or from
another session of the same bot. The tool description must say so.

## Review checklist (invariants to verify in the builder's diff)

Prompt-cache / rebuild:

- [ ] Steer enters the prompt **only** via a log event interpreted by
      `build_messages`; no ad-hoc push onto the `messages` vec in `step`.
- [ ] Rebuild-from-store == live prompt after consumption, byte-identical, including
      a steer whose seq sits **between `ToolCallStarted` and `ToolCallFinished`**
      (fixture required) and a steer in the final (tool-less) step.
- [ ] Token parity: `RunLog` digest `context_tokens` == `compact::context_tokens` ==
      `messages_tokens(build_messages)` on a log containing a mid-batch steer
      (extend `compact/mod.rs:1138` test).
- [ ] Framing is a pure function of stored event fields (no seq/ts/step-number);
      overflow-retry path (`agent.rs:1589-1609`) still shows the steer once.

Exactly-once / ordering:

- [ ] Drain uses a scan cursor independent of `log_last`; events already in the log
      are skipped by seq; missed mid-run external events are found (test the
      seq-10/11/12 interleaving from Q1).
- [ ] Repeated drain polls never duplicate a steer in the live `RunLog` (live prompt
      == rebuilt prompt is the assertion that catches this).
- [ ] Idempotent send: same steer id appended twice → one event
      (`store.append` idem, `store.rs:517-530`); tool-level retries documented.
- [ ] Multiple steers emit in seq order, each exactly once, after the in-flight batch.
- [ ] Tool-batch atomicity: no steer emission between an assistant tool-calls message
      and its tool results in any rebuild (assert message-role sequence in test).

Lifecycle safety:

- [ ] Daemon rejects: unknown run, wrong bot, non-`Running` status (incl.
      `Blocked`/`Incomplete`/finished), script runs (no session), job-cron runs if
      out of scope. Check+append atomicity vs `finish_run` considered (lock or
      documented residue).
- [ ] No steer path calls `send_message`/`drain_queue` for run-kind sessions; generic
      `send_message` to a finished sub session can no longer spawn a zombie turn
      (Q3 sequences 3–4 covered by a daemon test).
- [ ] Paused runs: steer rejected (not silently queued for a hypothetical resume);
      if the builder chose accept-and-hold instead, the resume-consumption semantics
      and run-row staleness are documented and tested.
- [ ] Guardian: steer text does **not** appear in `recent_instructions`; guard/spend
      semantics for steers are the documented choice (Q1) and incremental digest ==
      whole-log `detect`/`run_tokens` (pattern `stuck.rs:394-418`).

Folds & clients:

- [ ] Every wildcard site in the Q2 table has an intentional arm or an intentional,
      commented non-arm.
- [ ] Snapshot shape (Message vs Notice) == live `apply_delta` shape in desktop;
      jobs-page copy at `jobs_page.rs:1812-1821` updated.
- [ ] Compaction: steer in discarded region reaches `serialize` (summary + snap
      archive) and `excerpts`; steer is not a cut point; `PreCache` commit still
      validates.
- [ ] Sessions transcript tool (`tools/sessions.rs`) renders steers.
- [ ] `just types` regenerated if protocol changed; old-client skew considered
      (unknown delta type ignored by desktop/web — verified by reading, not assumed).

Strip (sibling):

- [ ] `context_pct` from targeted last-Usage query for `Running` runs only; no
      `snapshot_with_events`/`subscribe_snapshot` in the `ListRuns` handler; cache-miss
      per poll analysed.
- [ ] Window uses effective model resolution; compaction-staleness caveat documented.
- [ ] `model`/`effort` captured post-`turn_config` (effective, not raw spec), stored
      via migrated columns, `#[serde(default)]` wire compat, script runs empty.

## Could not be determined from code alone

- Provider tolerance for a user message between tool-calls and tool results — avoided
  by design above, but if the builder's ordering differs, only a live provider call
  settles it (offline trace only, per instructions).
- Whether bash grandchildren survive the cancel-drop path (Q4) — depends on the
  command's process tree, not the code.
- Product decisions masquerading as code: steer scope (delegate-only vs job runs),
  accept-vs-reject for paused runs, guard ring reset on steer, identical-text steer
  dedupe policy, and whether `wait:true` parents steering from a second session is a
  supported flow. Each is flagged where it bites above.
- Web UI (`apps/web/index.html`) beyond the delta switch — read `412-469` only; full
  snapshot rendering of a steer-as-Message was not traced.
