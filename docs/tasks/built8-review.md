# Built8 review — final scoring (Messages / Sidebar + locks)

Verdict: **Messages PASS 8.6 (60/70), Sidebar PASS 8.6 (60/70);
Memory and Settings locks stand at 8.6 — ship the whole app.**
Messages drops one point from its built7 lock (61→60) for exactly one
reason: the send scroll anchor is behaviour-incomplete on short
transcripts (no bottom spacer — builder-flagged open item, OQ1),
which caps States at 8. It is the only deduction this round and it
does not block ship: the anchor works where it matters (long
content), fails benignly where it doesn't (short content is already
fully visible), and no false state is ever shown. Sidebar holds its
built7 60 on the new living-rows anatomy, verified in code, runtime
tests and both framed activity states. Memory/Settings files are
git-empty since the built4/built7 passes (evidence below) — locks
stand without rescoring.

| Part | Built7 | Built8 | Δ | Categories <7 | Verdict |
|---|---|---|---|---|---|
| Messages A | 8.7 (61/70) | **8.6 (60/70)** | −0.1 (States −1, spacer) | none | **PASS** |
| Sidebar | 8.6 (60/70) | **8.6 (60/70)** | 0 | none | **PASS** |
| Memory B | 8.6 (60/70) lock | **8.6 (lock)** | 0 | none | **PASS (lock)** |
| Settings A | 8.6 (60/70) lock | **8.6 (lock)** | 0 | none | **PASS (lock)** |

Cross-screen gate (`docs/design.md` §7): zero §1 violations in the
paths read — user bubbles are neutral BUBBLE_BOT, latest avatar and
tool/sidebar indicators use only the chat/row wot's own accent,
amber/red are semantic (approval/error), thumbs are neutral TEXT3→TEXT.
Colour holds at 8 in every part (dark-only frames, unchanged).

Scope read (only these): `docs/design.md` (built8 lock: dark user
bubble, send anchor, latest avatar, message actions, living sidebar
rows); `docs/tasks/built4-review.md` + `built3-review.md` (locks and
M-D/B-D/SB-D debt IDs, from the built7 record); `docs/research/identity-system.md`
(accent law); `docs/research/animation-audit.md` (fps30 pacing,
live-mount rescue); screenshots `docs/built8/{thinking,actions,launch}.png`,
`docs/built6/proof-{1-slash-popup,7-draft-pill}.png` (composer states
carried from built7); `main.rs` sections (user bubble render,
`scroll_key_to` send anchor, latest working avatar, message actions
copy/like/time, sidebar activity derivation + rows, floating pill
retained in frame); `git log 1ab9d09..HEAD` (lock evidence); Shey
`design/INDEX.md` then `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. No other files read. No edits made (this
file only).

Evidence limits: all frames dark-only — Colour caps at 8. Proof
frames from built6 predate built8 sidebar activity; credited only
for composer states carried unchanged. New motions (latest-avatar
orbit/breathe, sidebar indicators, preview pulse) are code + runtime
tests + still frames (orbit dots and amber indicator visible in
stills), not films — proof debts below, per the standing boundary
(proof-only does not cap; shipped incompleteness does). No live
send-anchor scroll, live tool turn, or connected-mode frame is in
evidence; gates per boss: 88 desktop tests passed, clippy
`-D warnings` clean, fmt clean.

## Boss eyeball notes — verified

- **thinking.png:** dark raised user bubbles ✓; latest avatar (teal
  blob with tiny orbit dots) leading the thinking row ✓, older runs
  faceless ✓; sidebar Launch Bot preview "Thinking…" with accent
  orbit indicator at right ✓.
- **actions.png:** latest run led by its avatar, "Worked 6 s", then
  Copy/Like/Dislike icon row ✓; no timestamp shown — correct, the
  demo turn's ts is unknown and the row omits rather than invents;
  sidebar shows "Needs approval" + amber dot from real pending
  approval state ✓; Send slot shows the disabled arrow (empty
  draft) ✓.
- **launch.png:** floating pill over the transcript top (in this
  frame sitting in the gap above the first line), approval card,
  latest avatar + orbit before "Working · 0s" ✓.

## Open questions — answered one line each

- **OQ1 (no bottom spacer; short-content send anchor incomplete):**
  Acceptable [P1][build-fix] debt, **not** a ship-blocker — the anchor
  lands correctly on long content (where it matters) and no-ops
  benignly on short content (the whole transcript is already in view,
  no false state shown); it caps Messages States at 8 until the
  spacer lands (M-E1). Rule: `docs/design.md` §3 send anchor (locked
  behaviour, partially shipped); `design/psychology.md` honesty line
  (nothing fake shown).
- **OQ2 (floating pill overlaps first-line text):** Accept as locked
  reference behaviour — the pill is a small transient overlay the
  reference also shows, text scrolls under it and is readable above
  and below, and top-padding would break the locked empty-centre
  placement; no point deducted (consistent with built7). Rule:
  `docs/design.md` §3 centre pill (floating over transcript).
- **OQ3 (thumbs drawn simple at 16px):** Acceptable app style — the
  same drawn-bar family as every other glyph (asterisk/check/chevron),
  legible in frame, labelled for AT ("Like"/"Dislike"), active state
  carried by fill (TEXT vs TEXT3) not by detail; no must-fix. Rule:
  `docs/design.md` §3 drawn-shape 16px icons, one family/weight.

---

## Messages A — dark bubbles, send anchor, latest avatar + actions (built8)

Page structure (`thinking.png`/`launch.png`): text-only header →
floating centre pill → bubble-free older runs (Worked meta, no face)
→ dark raised user bubbles (right, radius 18) → latest run led by
the 28px working avatar → approval card (launch) → avatar + orbit →
"Working · 0s" thinking row → composer (Stop while running).
Finished state (`actions.png`): user bubble → latest avatar alone →
reply text → "Worked 6s" → Copy/Like/Dislike row (no time: unknown).

Credited as built — **user bubbles:** Claude-style dark raised fill
`BUBBLE_BOT` (#2a2a2a), body-white 15px text, radius 18 (`USER_BUBBLE_RADIUS`),
px14 py10, max 504px ≈70% of the 720 column, chunked wrap + mention
chips retained (`main.rs:83-84,4358-4426`); edit morph (radius 16,
640 max, Save/Cancel) retained. Three authorships still read as
three shapes: dark bubble right, bubble-free left, centred relay.
**Send anchor:** armed on send with the previous last-user key,
resolved in `try_send_anchor` once the daemon/demo fold lands the
new row — `release_stick_bottom("messages")` +
`scroll_key_to("urow/{key}", 56)` (`:2109-2156`), retried every poll
(`:1829-1830`), 15s give-up, pure target tested (`:9016-9041`, demo
resolves at once). Short-content limit is real and builder-flagged:
with no bottom spacer Rune cannot scroll a short transcript far
enough for the row to sit 56px below the top — judged under OQ1.
**Latest avatar:** `latest_run_start` finds the first assistant/tool
after the last user/relay boundary (`:2608-2616`, tested `:9054`);
one 28px face leads that run, or the thinking row when nothing has
answered (`:7304-7311,7367-7371`); working = breathe scale loop
fps30 + 3-dot accent orbit rotating fps30 in a 36px slot offset so
the face lands on the text edge (`latest_avatar_view` `:2668-2708`);
finished = plain face; older runs get none. **Actions row:** only
under the latest finished run, gated `!working && !paused`
(`:7327-7332`); Copy is real clipboard via `Tx::copy_then`, label
swaps to "Copied" (fixed w56 slot) only on Ok (`:2783-2819`); Like/
Dislike drawn thumbs, mutually exclusive expanded-set toggles
(`toggle_reaction` `:2653-2663`, tested `:9080`; `thumb_icon`
`:2734ff`); relative time from the stored message ts (snapshot
`ts_ms` or turn-completed arrival), `None`→omitted when unknown
(`rel_time` `:2635-2649`, tested `:9063`; framed honestly absent in
actions.png). Retained from built7: centre pill overlay + menu,
composer popups/keyboard, tool grouping (still code+tests, M-D9),
timed Worked/relay-time, Send/Stop slot.

| Category | Variant | Built7 | Built8 | Δ vs built7 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 (latest face restores in-run identity) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 (bubble/avatar/actions framed) |
| Minute detail | 9 | 9 | **9** | 0 (504/18/px14 per lock; pill overlap locked) |
| States | 9 | 9 | **8** | −1 (anchor incomplete on short content, OQ1) |
| Motion proof | 9 | 9 | **9** | 0 (orbit film retained; new loops fps30 in code) |
| Copy | 9 | 8 | **8** | 0 (live-relay-time cap stands) |

**Overall 8.6 — PASS** (60/70; bar met, floor met). The one-shot
build is faithful to the new lock in every framed particular; the
sole deduction is the builder-declared spacer gap, a shipped
partial behaviour (not a proof gap), so States — not Motion —
carries it. Everything else new (dark bubbles, latest avatar,
actions) is framed, tested and truthful (Copied only on clipboard
success, time omitted when unknown, thumbs never both active).

**Motion inventory — Messages (built8):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation/pulse `.fps(30)` | Filmed (retained); elapsed live |
| Latest avatar breathe + orbit | scale 1.6s + rotation 2.4s, `.fps(30)` (`:2680-2685`) | Code + stills (dots framed); unfilmed [debt] |
| User bubble enter / edit morph | `enter_rise`/`enter_in_instant`; MORPH on edit | Code pass; morph unfilmed |
| Send anchor scroll | `Tx::scroll_key_to(key, 56)` + stick release (`:2152-2153`) | Code + unit test; **short-content incomplete (M-E1)**; scroll film owed |
| Actions row enter | `enter_snap` + 0.08 delay (`:2849-2851`) | Framed still; motion unfilmed |
| Tool asterisk/shimmer, slot morph, popups | as built7 | Code/tests; films owed (M-D9) |
| Reduce Motion | Rune classes for loops | [debt] proof-only |

Motion proof **9/10** retained on the filmed orbit evidence; new
loops are paced fps30 and transform/opacity-only in code.

### Remaining fixes — Messages

1. **M-E1 [P1][build-fix]** Bottom spacer for the send anchor: add a
   trailing spacer (viewport height − 56px anchor gap) after the
   stream content so `scroll_key_to("urow/…", 56)` can always land
   the new user row 56px below the transcript top, including on
   short transcripts; keep stick-release/re-arm-at-end semantics
   (`:2136-2156`). This is the States point. Rule: `docs/design.md`
   §3 send scroll anchor; `design/done.md` Craft (works with real
   short data — a first chat is the common case).
2. **M-E2 [P2][build-fix]** Lock text: §2's "single floor exception"
   (`design.md:56`, daemon sublabel) is now stale — action-row time
   is also locked at 12px (`design.md:42`, shipped `:2861`). Extend
   the exception sentence to both sublabel-class words. Rule:
   `design/taste.md` consistency doc (the lock is the doc).
3. **M-D9 [P2][debt]** (carried) Live proof: tool-step turn film
   (asterisk/shimmer/expand), send-anchor scroll film on long and
   short content, latest-avatar orbit film, RM-on crops. Rule:
   `design/done.md` Craft; `design/motion.md` Reduced motion.
4. **M-D5/M-D6 [P2][debt]** (carried) Live relay time on the delta
   (caps Copy); relay+jobs UTC→local together (OQ2-built7). Rule:
   Signature C; honesty line.
5. **M-D12 [P2][debt]** (carried) Tokenise hard-coded shadow hex in
   the centre pill (`#00000055`). Rule: `docs/design.md` §2.

---

## Sidebar — living rows (built8)

Page structure: unchanged shell (top strip/pill, Wots + Chats scroll,
pinned Library/Settings/profile footer with daemon sublabel), now
with live activity: face breathes and the trailing dot becomes a
per-kind accent indicator (orbit/asterisk/pencil/star/amber/red),
preview carries the real verb with an opacity pulse. Idle rows are
byte-identical to the static row.

Credited as built — **activity from real state only:**
`bot_activity` (`main.rs:2900-2955`) checks loaded sessions first
(pending approvals / `awaiting_approval` → NeedsApproval; paused →
NeedsApproval if reason matches else Error with no verb; running →
running tool kind via `tool_activity_kind`, streaming turn →
"Writing…", else "Thinking…"), and only falls back to the daemon's
aggregated `Bot.status` for unloaded wots ("Working…" — no invented
detail, `:2949-2954`); `None` = idle static row. Tested
`sidebar_activity_only_from_real_state` (`:9091ff`: idle static,
each kind, paused, fallback). **Indicators:** `activity_indicator`
(`:2961-3040`) — 12px slot, accent orbit (thinking), spinning
asterisk (tool), wiggling pencil bar (editing), star pulse
(memory/skill), amber opacity pulse (needs approval), static red
(error), every loop `.fps(30)`, transform/opacity only; face gets
an fps30 breathe wrapper for Thinking/Tool/Editing/Memory
(`:5023-5037`); preview verb pulses opacity .5–1 fps30, else the
daemon preview text (`:5038-5050`); trailing slot swaps dot↔indicator
without moving the text column (`:5051-5060`). Framed: "Thinking…"
+ orbit (thinking.png), "Needs approval" + amber dot (actions.png/
launch.png). Retained: SB-C1 chrome, SB-D3/x26–x64 alignment (runtime
test, built7), daemon sublabel + Retry-only-disconnected, delete→Undo,
Library cells. Not credited beyond code: tool/editing/memory/error
indicators unframed; connected sublabel still runtime-test-only;
no indicator film.

| Category | Variant | Built7 | Built8 | Δ vs built7 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 (own-accent + semantic only) |
| Components | 9 | 9 | **9** | 0 (living row framed 2 kinds) |
| Minute detail | 9 | 9 | **9** | 0 (x26/x64 unchanged) |
| States | 8 | 8 | **8** | 0 (4 kinds unframed; connected sublabel) |
| Motion proof | 8 | 8 | **8** | 0 (loops fps30 in code; films owed) |
| Copy | 9 | 9 | **9** | 0 (verbs never invented) |

**Overall 8.6 — PASS** (60/70; unchanged). The living row is a
strict addition over the static row: identical when idle, truthful
when active (every verb traceable to a session field or the daemon
status, tested), and confined to the row wot's own accent or a
semantic hue. Indicator variety is earned per-kind, not decoration —
each glyph maps to the activity it names.

**Motion inventory — Sidebar (built8 additions):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Face breathe (active rows) | scale wrapper `.fps(30)` (`:5035`) | Code; stills only |
| Thinking indicator | orbit rotation + slot pulse `.fps(30)` | Framed still (thinking.png); unfilmed |
| Tool asterisk / pencil / star / amber | rotation/slide/scale/opacity `.fps(30)` (`:2988-3031`) | Code + tests; unframed |
| Preview verb pulse | opacity .5–1 1.6s `.fps(30)` (`:5044`) | Code; framed text only |
| Error indicator | static red dot | By design (no motion) |
| RM | Rune loop classes hold static | [debt] proof-only |

### Remaining fixes — Sidebar

1. **SB-E3 [P2][debt]** Proof set for living rows: one frame/film per
   indicator kind (tool asterisk, editing pencil, memory star,
   error red) + connected-sublabel frame + carried SB-D4 set (drag
   film, Sure?/Undo frames, short-height clip, overflow open,
   light/200%). Rule: `docs/design.md` §5 sidebar states;
   `design/done.md` Craft; `design/motion.md` Reduced motion.

---

## Memory / Settings — locks stand (git evidence)

- **Memory 8.6 PASS stands.** `git log 1ab9d09..HEAD --
  apps/desktop/src/library.rs` is empty (commits since built7 HEAD
  `1ab9d09`: `7271df5` lock-text/docs only, `9c0a109` built8
  main.rs + design + frames). No rescore; B-D4/B-D5/B-D6 debts carry.
- **Settings 8.6 PASS stands.** Same command for
  `settings_page.rs` is empty (unchanged since `0f749de`, through
  the built4/5/7 locks). No rescore; S-D5 proof debt carries.

## Ship verdict (whole app)

- **Messages — PASS 8.6, ship.** One deducted point for the
  builder-declared spacer gap (M-E1, [P1][build-fix] next), which
  fails benignly and never shows a false state.
- **Sidebar — PASS 8.6, ship.** Living rows are truthful, framed in
  two kinds, tested in all; SB-E3 proof rides along.
- **Memory / Settings — PASS 8.6 by lock** (git-empty, above).

**Whole app ships: all four parts ≥8.5, no category below 7.**
Top remaining fix: M-E1 bottom spacer (one layout element, restores
Messages to its 8.7 lock on re-review).
