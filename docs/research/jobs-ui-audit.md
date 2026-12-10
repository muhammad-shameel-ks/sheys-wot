# Jobs UI audit + revamp UX plan skeleton

- Date: 2026-12-10 · Worktree: `sheys-wot-ui-revamp` · Scope: research only, no code.
- Target (user, gist): "add another sidebar to the right side which shows the jobs of that current
  bot. When I click on the jobs it should show the history of the runs it made and when I click on
  it I should be able to see the tool output also and then it should indicate the current running
  jobs also. When I click on the current running jobs I should be able to see the output. For jobs
  that are not AI (script jobs) I should be able to see the script and scroll and view everything.
  For AI jobs I should be able to see its activity like a normal chat and send a steer message as I
  normally would." Reference: right-side panel titled "{Wot}'s computer" with a "Routines" list
  (name left, schedule right e.g. "Overnight sourcing — Nightly 1am", "+ New routine") over a
  dimmed workspace backdrop. Plus: the Jobs list itself should become a table like MCP/Skills.
- Method: read `AGENTS.md`, `apps/desktop/src/jobs_page.rs` (full), page/nav/shell/composer paths in
  `main.rs`, table patterns in `mcp_page.rs` + `library.rs` (skills), rail precedent in
  `settings_page.rs`, wire types in `crates/protocol`, steer path in `crates/daemon`. File:line
  citations are to the worktree at audit time.

---

## 1. Current Jobs page anatomy today, and what's missing vs target

### 1.1 How the page is reached and fed

- `Page::Jobs` ("Jobs & Runs", `main.rs:263-280`) is one of five cells in the sidebar Library icon
  row — Memory / **Jobs** / MCP / Skills / Secrets (`main.rs:6235-6242`). A chat-header overflow
  menu exists for Memory/Skills/MCP/Persona but has **no Jobs entry** (`main.rs:6372-6378`).
- On page/bot change, `poll` calls `jobs_page::on_open` (`main.rs:2565-2574`); offline it seeds
  demo rows once (`jobs_page.rs:172-181`), online it sends `list_jobs {bot:null}` +
  `list_runs {job:null, bot:null, limit:30}` (`jobs_page.rs:115-124`). **Both are all-bots,
  unfiltered** — there is no "current bot" scoping on read. Replies fold via `handle_jobs` /
  `handle_runs` (`main.rs:2485-2486`, `jobs_page.rs:233-257`). Refresh happens only on open and
  after the page's own actions (toggle `set_job` :598-602, run-now :632-633, delete :650-654,
  cancel :814-815) — nothing keeps RUNNING state live while the page sits open.
- Data (`crates/protocol/src/secret.rs:78-138`): `JobInfo` = id, bot, name, kind
  (`agent|script`), cron (5-field, daemon local time), task, script, secrets[], enabled,
  next_run_ms, last_status, last_run_ms, last_summary. `RunInfo` = id, bot, kind
  (`delegate|job`), job_id, name, task, status (`running|succeeded|failed|blocked|incomplete|
  cancelled`, :106-115), report, session (agent runs only, :131-132), parent_session,
  started_ms, finished_ms. Desktop mirrors these in `JobRow`/`RunRow` (`jobs_page.rs:20-57`);
  `JobsState` (:59-78) holds jobs, runs, expanded-run set, armed-delete set, create-form fields —
  **no selected job, selected run, search query, or rail state exists**.

### 1.2 Page layout (single scrolling column)

`jobs_page::view` (`jobs_page.rs:825-1090`) renders inside the shell's `page-scroll` column
(max-width 980, `main.rs:8957-8976`), top to bottom:

1. **Intro paragraph** (:843-856) — explains agent vs script jobs; mentions "newest runs first,
   up to 30".
2. **Create-job card** (:858-1045), always visible at top: "Create job / for @{bot}" (owner =
   `display_bot()` or default, :105-113), Kind toggle Agent/Script pills (:895-911), Name input,
   Cron input with the full field-by-field label ("minute hour day-of-month month weekday — e.g.
   0 9 * * *", :942-962), Task-or-Script body (h90, :964-988), comma-separated vault-secrets field
   for script jobs only (:990-1018), red inline validation (:1020-1029; rules in
   `submit_create` :259-284), Create button right-aligned (:1031-1044). **No edit UI for an
   existing job** (`set_job` is only ever sent with `enabled`, :600), no cron picker, no human
   schedule preview, no next-run preview before creating.
3. **"Jobs (n)" head + job cards** (:1047-1066). Each card (`job_card` :411-660, SURFACE r18,
   staggered SNAP enter :422-425):
   - Row 1: name (15/600, truncates), kind pill (:396-409), 8px enabled dot (green / `#3a3a3a`,
     :445-454) + "On"/"Paused" text.
   - Row 2: `@bot` (mention colour) + **raw cron string** in mono (:462-483).
   - Snippet: task prose or script (mono), max 2 lines (:485-504); secrets line if any (:506-515).
   - Last-run row: status pill (`status_pill` :369-394 — running teal with pulsing dot
     :390-392, succeeded green, failed red, blocked amber, else muted) + last_summary, 2 lines
     (:517-550).
   - Times line, mono: "Next run YYYY-MM-DD HH:MM · Last run …" or "No next run scheduled"
     (:552-566). Note: `fmt_ms` renders **UTC** (:338-357) while cron is daemon-local — the
     wall-clock shown need not match the cron fields the user typed.
   - Actions (:581-658): **Pause/Resume** (`set_job enabled`), **Run now** (`run_job`; offline
     inserts a fake running run, :611-630), **Delete** two-tap arm ("Confirm delete", armed set
     :74-75). No Edit, no "view this job's runs" affordance.
4. **"Runs (n)" head + run cards** (:1068-1087) — newest-first as delivered, **all jobs and bots
   mixed** (the `job:null` fetch). Each card (`run_row` :662-823):
   - Header is a button toggling expand (:683-698): status pill, name, meta
     "@bot · Job · YYYY-MM-DD HH:MM" (:716-721), chevron glyph. **No duration** is computed even
     though `started_ms`/`finished_ms` are present (:55-56).
   - Expanded (:736-778): raw `Job {job_id}` text, "Task: …" plain text, then **report as plain
     wrapped text** or "No report yet", then "Finished {ts}". No scroll region, no mono block for
     script output, no copy affordance, no exit-code emphasis.
   - Actions (:780-821), shown when the run has a session or is running: **Open transcript** →
     `open_session_by_id` (:791-798), and **Cancel** when running → `cancel_run` (:803-818).
     Script runs have `session: null` (protocol :131), so their only view is the inline report.
5. **Empty states** are single muted text lines — "No jobs yet…" (`jobs-empty` :1054-1061),
   "No runs yet…" (`runs-empty` :1075-1082). No CTA button.

**Demo seed** (`seed_demo` :126-170, offline-only, seeded once :76-77,172-177): "Daily briefing"
(agent, enabled, `0 9 * * *`) + "Disk cleanup" (script, paused) jobs; run `r1` running (agent,
session `run-session-1`) + `r2` succeeded (script, report `"exit 0\n/tmp cleaned 1.2G"`). Telling
flaw: j1's `last_status` is `"succeeded"` (:134) while r1 is running — the demo itself proves
there is **no derived/current-running state** on a job card; `last_status` is whatever the wire
last said.

### 1.3 How run transcripts open today (the steer path, verified)

- "Open transcript" calls `open_session_by_id` (`main.rs:2647-2677`): creates a placeholder
  session if needed (**kind hardcoded `"chat"`**, :2653), subscribes (`since_seq: null`), sets
  `sel = Session(id)`, switches `page = Page::Chat`, clears panels/popup/recall, and adopts the
  session's bot as `selected_bot`. The run therefore renders as a **full normal chat page**:
  transcript scroller with tool-activity groups, approval cards, secret cards, paused banner
  (`main.rs:8680-8819`), queue strip above the composer (:8980-9011), and the composer itself.
- **Composer is present** on every Chat page (`main.rs:9179-9201`); nothing in the chat view or
  `send_current` gates on session kind. Trailing slot derives from draft/running state
  (`slot_state` :3056-3063): running → **Stop** (`stop_turn` → `cancel` op, :3031-3043,
  :9077-9083), non-empty draft → armed **Send**, empty → dimmed disabled arrow.
- **Send behaviour = the normal queue.** `send_current` on a session sends `send_message`
  (:2789-2811). Daemon `send_message` (`crates/daemon/src/daemon.rs:1407-1462`) has no run-kind
  rejection: if a turn is running (or the queue is non-empty) the message becomes a
  `MessageQueued` event and runs when the turn ends (:1436-1457); otherwise it spawns a turn
  (:1460). A queued message can be promoted with **Send now** (`send_queued_now` stops the running
  turn and runs it first, daemon :1515-1519; UI strip `main.rs:8993-8997`) or **Remove**
  (:8998-9006). Run-kind sessions get unattended config (Auto approval, 60-step cap, read-only
  memory, no job/delegate tools) at turn-config time (daemon :1353-1360, `is_run_kind` :156-159).
  So "steer like a normal chat" **already works end-to-end** — it is just undiscoverable from Jobs.
- Two quirks the revamp must fix/handle: (a) the placeholder kind `"chat"` (:2653) is never
  corrected — `apply_snapshot` preserves existing kind (:1879) and `SessionSnapshot` carries no
  kind field (`crates/protocol/src/event.rs:286-303`), while `apply_sessions` skips `sub|job`
  (:1797-1799); the mislabelled session can leak into the sidebar "Chats" list, which filters
  `kind == "chat"` (:8050-8055). The opener knows the run kind (`RunInfo.kind/session`) and must
  pass it. (b) Sending to a **finished** run currently starts a fresh turn in that session whose
  effect on the terminal `runs` row (status/report) is daemon behaviour not verified here —
  treat as a build spike (see §5 Q2/Q3). Blocked runs (`Paused{needs_approval}`, AGENTS.md:175)
  surface in chat via the paused banner + Resume (:8767-8812, header Resume :8582-8602), which a
  rail detail view should point at, not duplicate.

**Matching the UI contract** (AGENTS.md:175-176): "Sessions with kind `sub`/`job` are runs, not
chats: show them under their job/run" and `paused{needs_approval}` should surface on the job —
today both are only visible after leaving Jobs for the Chat page.

### 1.4 Missing vs target (gap list)

| Target ask | Today |
|---|---|
| Right sidebar of current bot's jobs | No right rail anywhere; shell root is `sidebar(260) \| divider \| main` only (`main.rs:9204-9211`). Jobs list is all-bots (`bot:null`). |
| Click job → history of its runs | Impossible: one global runs list (limit 30 across everything, `jobs_page.rs:122`); `list_runs` supports a `job` filter that the desktop never sends. |
| Click run → see tool output | Agent runs: must leave the page ("Open transcript"). Script runs: inline report as plain text, no scrollable mono output block, no script view. |
| Indicate current running jobs | Only a per-card `last_status` pill when the wire says `running`; no section, no derived state (demo seed contradicts itself, §1.2), no live refresh while open. |
| Script job → see script, scroll, view everything | Script shows only as a 2-line card snippet (:485-504) and inside run `task` text. No dedicated view. |
| AI job → activity like chat + steer | Works via Chat page (§1.3) but undiscoverable; from Jobs the only hint is "Open transcript". |
| Schedule readable ("Nightly 1am") | Raw cron in mono everywhere; absolute UTC times; no humaniser exists in desktop. |
| Jobs list as a table (MCP/Skills parity) | Stack of r18 cards; no header row, no search, no bot chips (MCP has both, §2). |
| Create from the panel ("+ New routine") | Create is a large always-on card atop the page; no entry point from anywhere else. |
| Edit a job | None (name/cron/task/script/secrets are create-only). MCP/Skills both have edit-prefill (§2). |

---

## 2. Layout options for the right sidebar

### Shell constraints (evidence)

- Left sidebar fixed **260px** (`main.rs:8063`); window default 1280×800, minimum **900×600**
  (`main.rs:9311-9312`). Main column is therefore ~1019px at default size (page capped at 980,
  :8973) and only ~639px at minimum width.
- All non-Chat/non-Settings pages scroll inside `page-scroll` capped at `max_w(980)`
  (`main.rs:8957-8976`). **Settings is exempted** into its own full-height shell (rail + internal
  scroll + pinned footer) precisely because "inside `page-scroll` its `h_full` rail would be
  unbounded and the footer would scroll away" (`main.rs:8943-8956`). A Jobs right rail with a
  pinned header / "+ New routine" footer needs the same exemption.
- Settings rail precedent: 200px left rail (`settings_page.rs:2039-2050`) + 1px divider + pane
  (`:2156-2169`), selection via `expanded` keys (:1226-1258). Mirroring it on the right reuses
  proven kit behaviour (h_full, shrink, internal scroll col :2142-2154).
- Chat page geometry fights a global rail: composer is `max_w(720)` centred (:9142, :9193-9199),
  bot identity is a floating centre pill over the transcript (:8913-8931), transcript width and
  send-anchor math assume the full main column. Adding a permanent third column to the root row
  shrinks/recentres all of that.
- Precedents for the table: MCP grouped table — header row h36 (:383-407), hairline-separated
  rows, empty/no-match rows inside the same r12 card (:1158-1212), search pill (:1091-1106),
  bot chips (:1053-1084), name-prefix-first ranking (:329-373), Edit-prefill + scroll-to-form
  (:482-521, :509-512), two-pill arm/confirm/cancel delete (:614-669). Skills table is the same
  pattern (`library.rs:2380-2397`, :2933-2978, search :2909-2931). Jobs has none of these yet.

### Options

**(a) Jobs page becomes master–detail:** left = jobs table, right rail = detail of the selected
job/run. *For:* matches the proven Settings shell (:8943-8956 + rail precedent) and MCP/Skills
table pattern; selection state (`selected_job`, `selected_run` — new in `JobsState`) is one source
of truth; detail can host script scroll + run history without leaving the page. *Against:* alone,
it puts the **list** in the table and only detail in the rail — the reference/user ask is that the
rail itself shows the jobs ("Routines").

**(b) Global right rail in the shell (chat shell):** third root column, visible in Chat (and
optionally on Jobs), dimming backdrop per reference. *For:* running jobs visible while chatting;
steer without navigation; matches the screenshot's over-workspace placement. *Against:* largest
surgery — root row (:9204-9211), composer centring (:9193-9199), centre pill (:8913-8931); rail
data lifecycle today is page-open-driven (`on_open` dispatch :2565-2574) so an always-visible rail
needs its own refresh/tick story; at min width 900 the transcript is squeezed to ~320px.

**(c) Right rail inside the Jobs page only:** Jobs view returns `row[content | rail]`; rail =
Routines list → runs → detail drill-down (the reference panel, page-local). *For:* smallest blast
radius; Settings exemption copy-paste; rail list satisfies the ask verbatim. *Against:* if the
rail is *only* a list, the table duplicates it with no shared selection story — needs (a)'s
selection to make sense.

### Recommendation: (a)+(c) merged — a Jobs-page right rail with drill-down, table on the left

Build the Jobs page as its own shell (Settings-style exemption, `main.rs:8943-8956` pattern):
**left = grouped jobs table** (MCP/Skills pattern), **right = 320px rail** titled
"{Bot}'s computer" containing Routines list → selected job's runs → selected run's detail
(§4). Both surfaces share one selection. Reasons tied to patterns: the exemption + h_full rail is
proven (`settings_page.rs:2039-2169`); the table is proven (MCP :1158-1212); the steer path needs
zero new daemon work because Chat already supports it (§1.3) — agent detail's "Open transcript"
reuses `open_session_by_id`. Defer (b) to a variant (§6 V3): it is the screenshot's literal shape,
but it should be *proven* against composer/centre-pill breakage, and the page-local rail component
is exactly what gets promoted into the shell later if V3 wins. Width budget: at 1280, main≈1019 →
rail 320 + divider + table ≈660 (feasible for 5 columns); at 900, main≈639 → rail must collapse
to an overlay (scrim precedent: wot-admin modal `main.rs:9212-9222`) or stack under the table —
spec breakpoint in §3.4.

---

## 3. Interaction spec skeleton

### 3.1 Jobs table (left/main column, replaces the card stack)

Toolbar row (MCP pattern, `mcp_page.rs:1107-1144`): search pill ("Search jobs…", grows) +
**New job** button (focuses/scrolls to the create card, MCP edit-scroll precedent :511) +
status line under it. Bot chips above the toolbar (MCP :1053-1084): default = current bot,
plus "All wots"; switching bot clears the query (MCP :1073) and re-scopes the rail.

Grouped table card (r12, header h36, hairlines — MCP :1161-1211): columns

| Column | Content |
|---|---|
| Status | Dot + word: **Running** (pulsing dot, `status_dot("running")` `main.rs:4932-4936`) when a run of this job is running (derived from runs, not just `last_status`); else On (green) / Paused. |
| Name | 14.5/600 truncate-grow (MCP row :430-439); selected row raised `SURFACE2` (settings rail precedent). |
| Kind | Agent/Script pill (existing `kind_pill` jobs_page :396-409). |
| Schedule | **Humanised cron** ("Nightly · 1:00 AM", "Weekdays 9:00 AM") — new pure fn, raw cron mono as secondary line/tooltip; fallback = raw cron. |
| Next / Last | Relative + absolute ("Tue 01:00 · in 3h"); last-run status mini-pill. |
| Actions | Run now · Pause/Resume · Edit · Delete (two-pill confirm, MCP :614-669 — replaces Jobs' single-label arm :580,641-645). |

Row click selects the job → rail drills to its runs (§3.2 L2). Empty table shows the
`mcp-empty`-style row inside the card (`mcp_page.rs:1171-1186`) + "New job" affordance.

### 3.2 Right rail — "{Bot}'s computer" (320px, three drill levels)

Fixed rail header: bot title ("{Bot}'s computer", prettified like reference) + job count;
pinned footer: **"+ New routine"** (opens/focuses create card in main column, §3.3). Rail body
scrolls internally (Settings pane precedent `settings_page.rs:2142-2154`).

- **L1 Routines.** Optional pinned **Running** section first (only when ≥1 run of this bot is
  running): pulsing dot + name + elapsed ("running 4m"). Then routine rows: status dot (left,
  only when running/failed-last), **name left (grow, truncate), human schedule right**
  (TEXT3, reference layout), chevron-less, whole row is the button. Click → L2. Empty bot:
  "No routines yet" + footer CTA.
- **L2 Runs of selected job.** Back header "‹ Routines", job name + kind pill + human/raw
  schedule + enabled state; action row **Run now / Pause–Resume / Delete** (mirrors table).
  Run rows newest-first (per-job fetch `list_runs{job}` replaces today's global :122): status
  dot/pill, started relative ("Today 01:00"), **duration** ("2m 05s"; running = live elapsed),
  chevron. Click → L3. "No runs yet" empty line. Blocked latest run shows amber dot + the
  `needs_approval` reason text (UI contract AGENTS.md:175).
- **L3 Run detail.** Back to runs; title + status pill + started/finished/duration line.
  - *Script job:* **Script** block (mono, inset fill like create inputs `jobs_page.rs:932`)
    showing the job's full `script`; **Output** block — own scroll region, mono 12.5,
    labelled untrusted/tool-output styling, containing the run `report` (exit line + tail);
    Copy button. This is the "scroll and view everything" ask; today's unbounded inline text
    (`run_row` :761-768) becomes a bounded scroller.
  - *Agent job:* report block (final `STATUS:` summary) + **Open transcript** button (existing
    :791-798 → full Chat with composer/queue/steer, §1.3). Under it, a one-line steer hint
    when running: "Send a message in the transcript — it queues behind the current step;
    Send now interrupts it." Blocked runs: amber note + "Open transcript to resume"
    (paused banner/Resume live in Chat, `main.rs:8767-8809`). Inline chat embedding in the
    rail is explicitly *not* v1 (chat stream/composer are page-scoped, :8935-9201) — see Q2.
  - *Running (either kind):* **Cancel** button in L3 header (existing `cancel_run` :814) +
    pulsing dot; script output area shows report-so-far ("No output yet" until the run ends —
    report only lands at completion, protocol :129).

### 3.3 Create / edit / delete / pause / run-now / cancel placement

- **Create:** existing create card (fields + validation :858-1045, :259-334) moves below the
  table toolbar; both table "New job" and rail "+ New routine" scroll to and focus it (Name
  field). Cron field gains a live humanised preview line under the input. `submit_create`
  already scopes owner to current bot (:259-260) — rail create inherits the rail's bot.
- **Edit:** table row **Edit** prefills the same form (MCP `start_edit` precedent
  `mcp_page.rs:484-521`), button becomes "Save job", sends `set_job` with
  name/cron/task/script/secrets (daemon op exists, AGENTS.md:117 — **build spike:** desktop
  today only sends `enabled` :600; verify daemon `set_job` accepts the other fields).
- **Pause/Resume, Run now:** table row actions + L2 action row (same handlers :588-636).
- **Delete:** two-pill arm→"Confirm delete"/Cancel in-row (MCP :614-669); rail L2 delete uses
  the same arm in place (no modal). Armed state cleans up on reply (existing :241-242).
- **Cancel run:** L3 header when `status == running` (+ existing run-row placement during
  transition). Never in rail L1/L2 rows (avoid misclicks while browsing history).

### 3.4 Search, filter, responsive rules

- Search pill ranking copies MCP: name-prefix hits first, then substrings over
  name/task/script/bot/status-labels, case-insensitive (`mcp_page.rs:329-373`); no-match row
  inside the table (`:1187-1198`). Filters: kind segments (All/Agent/Script) beside search;
  bot chips as in §3.1. Rail L1 is *not* searched (it is current-bot only, already short);
  rail filter = "show paused too" is unnecessary — paused routines render dimmed with dot off.
- Widths: ≥1100px window — table (all columns) + 320 rail side by side. 900–1100 — rail becomes
  right overlay with scrim (modal precedent `main.rs:9212-9222`), toggled by job-row click /
  "Routines" button; table drops the Next/Last column. Never below 900 (window min :9311), so
  no phone layout is specced. Table header labels hide before cells truncate (Skills th pattern
  `library.rs:2372-2397`).

---

## 4. Reconciling "table" + "rail" in one proposal

They are two surfaces over one selection state, not two lists to maintain:

- **Table (management surface):** every job in the chip scope (current bot by default, "All
  wots" optional), dense columns, search/filter, all mutations (create/edit/pause/run/delete).
  This is where the MCP/Skills parity ask lands.
- **Rail (glance + drill surface):** current bot only, Routines rows (name + human schedule —
  no columns beyond that), Running pinned on top, drill L1→L2→L3 to runs and run detail.
  This is the reference screenshot and the user's steer/output path.
- One `selected_job_id` (+ `selected_run_id`) in `JobsState` drives both: table row click →
  rail L2; rail row click → table row highlights; L3 derives from the selected run. Deriving
  **Running** is shared logic: a job is running iff any run with `job_id == job.id` has
  `status == running` (fixes the seed contradiction §1.2 and the `last_status`-only pill).
  Liveness: rail/table refresh on `jobs`/`runs` replies plus a lightweight re-fetch while the
  Jobs page is open (today: open + own actions only, §1.1) so a finishing run clears its pulse
  without a page revisit.

---

## 5. Open questions for the user (with recommended defaults)

1. **Rail placement:** Jobs-page only, or also visible beside chat? *Default: Jobs-page only for
   this revamp* (recommended §2); the screenshot suggests chat-context, so V3 (§6) tests the
   global rail before committing shell surgery.
2. **Agent run detail:** report-in-rail + "Open transcript" (full Chat), or embed the chat
   activity inside the rail? *Default: report + Open transcript.* Embedding means extracting
   the page-scoped stream/composer (`main.rs:8935-9201`) — a separate project. Corollary spike:
   confirm what sending to a finished/blocked run does to its `runs` row (§1.3b) and spec the
   composer caption ("starts a new turn in this transcript") from the result.
3. **Steer semantics:** queued (waits for current step) vs Send now (interrupts the turn)?
   *Default: normal send = queued, exactly as Chat today* (`main.rs:8980-9011` queue strip;
   Send now remains the explicit interrupt). No new rail composer in v1 — steer happens in the
   opened transcript.
4. **Script/task editing:** view-only script in rail L3, with editing via table Edit form?
   *Default: yes* — rail shows script read-only; Edit (prefilled form, §3.3) is the single
   editing path for both kinds, matching MCP's edit-loads-form pattern (`mcp_page.rs:482-512`).
5. **Create flow:** rail "+ New routine" focuses the main-column create card, or an inline
   mini-form inside the rail? *Default: focus the existing card* (validation/fields already
   built, `jobs_page.rs:259-334`); inline rail form only if V1 proves the scroll-away painful.

---

## 6. Proposed variants for the design-variant loop + reviewer scoring

**V1 — "Routines rail + table" (recommended, §2).** Jobs own-shell (Settings exemption):
left grouped table (§3.1), right 320px rail with L1 Routines (Running pinned) → L2 runs →
L3 detail (script scroll block / agent report + Open transcript). Create card under toolbar.

**V2 — "Three-column master–detail" (Linear-style).** No drill levels: table | runs column |
detail column always side by side. Everything visible at once for power users; tests whether
rail drill-down feels shallow. Likely too wide below ~1280 (three columns in ~1019px) — the
variant exists to measure that.

**V3 — "Global rail over chat" (reference-literal).** V1's rail promoted into the shell root
(`main.rs:9204-9211` gains a third column, 300px, toggled), dimmed chat backdrop behind it;
Jobs page keeps the V1 table but rail persists into Chat so running jobs + steer are in-context
(agent L3 may host a compact steer box sending `send_message` to the run session, daemon queue
semantics §1.3). Tests the screenshot intent against composer/centre-pill breakage.

**Reviewer scoring plan** (score each variant on the same screens; default test window
1280×800 `main.rs:9312`, min window 900×600 `:9311`):

| Screen | Widths | Must prove |
|---|---|---|
| Jobs table + rail L1, one job running | 1280, 900 | Running pulse visible in rail section, table row, and L2 row simultaneously (motion: `status_dot` loop `main.rs:4936`) |
| Rail L2 runs (mixed statuses incl. blocked) | 1280, 900 | Duration per run; blocked amber state; back-nav |
| L3 script detail | 1280, 900 | Script block + output scrolls independently; long line wraps/clips honestly |
| L3 agent detail → Open transcript | 1280 | Report reads standalone; transcript opens with composer + queue strip; sending while running queues, Send now interrupts (motion: queue-strip enter `main.rs:8989-8990`) |
| Create (from rail footer) + Edit prefill | 1280 | Focus lands in Name; cron human preview; validation inline |
| Empty bot / no-match search | 1280, 900 | Table empty/no-match rows; rail "No routines yet" |

Motion states to prove in every variant: running pulse (rail + table + detail), drill
forward/back transitions and chevron affordance (SNAP/enter_snap precedents
`jobs_page.rs:422-425`, `mcp_page.rs:675-678`), row-selection fill change, steer-queue
enter + Send-now interrupt, rail overlay scrim at 900px. Score dimensions: task success
(find the running job → open its output <30s; steer a running agent job without losing
your place), reference fidelity (Routines rows, "+ New routine"), table parity with
MCP/Skills (header, hairlines, search ranking, edit/delete patterns), and shell safety
(composer centring and centre pill intact in V3).
