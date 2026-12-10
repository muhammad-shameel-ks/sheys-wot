# Built7 review — final scoring (Messages / Sidebar / Memory + Settings lock)

Verdict: **all four parts PASS (≥8.5, no category below 7) — ship the
app.** Messages **8.7 (61/70)**, Sidebar **8.6 (60/70)**, Memory
**8.6 (60/70)**, Settings **8.6 (60/70, lock stands — file unchanged
since built4, verified by git below)**. The built7 anatomy is the new
lock in `docs/design.md` (§3 centre-only identity, grouped tool
activity, composer popups, daemon sublabel) and it is shipped as
written: true floating centre pill overlay with header/run leaders
removed, @mention + slash composer system framed live, Claude-style
grouped tool steps (code + runtime tests; live-turn film still owed,
OQ3), daemon banner replaced by the profile sublabel with the same
reconnect Retry, and Memory's built4 hover/clamp/age behaviour
unchanged. No score was raised to reach the bar: Messages and Memory
hold their built4 totals on new/retained behaviour, Sidebar holds the
built5-restored 60 on the new footer anatomy.

| Part | Built4 | Built5 | Built7 | Δ vs built4 | Categories <7 | Verdict |
|---|---|---|---|---|---|---|
| Messages A | 8.7 (61/70) | — | **8.7 (61/70)** | 0 | none | **PASS** |
| Sidebar | 8.4 (59/70) | 8.6 (60/70) | **8.6 (60/70)** | +0.2 | none | **PASS** |
| Memory B | 8.6 (60/70) | — | **8.6 (60/70)** | 0 | none | **PASS** |
| Settings A | 8.6 (60/70) | 8.6 lock | **8.6 (60/70)** | 0 | none | **PASS (lock)** |

Cross-screen gate (`docs/design.md` §7): zero §1 violations in the
paths read — the centre pill's face is the chat wot in its own chat,
tool asterisk accent is the chat wot's, mention chips are neutral
raised with the known bot's mini face, daemon dot is amber/green
semantic only, no global accent anywhere in the new code paths.
Colour holds at 8 in every part solely because all frames are
dark-only; no light-mode frame exists yet.

Scope read (only these): `docs/design.md`; `docs/tasks/built4-review.md`;
`docs/tasks/built3-review.md` (M-D/B-D debt IDs); `docs/research/identity-system.md`
(priority correction + accent law); `docs/research/animation-audit.md`
(live-mount fix, loop pacing); screenshots `docs/built7/launch.png`,
`docs/built7/sidebar-bottom-crop.png`, `docs/built6/proof-{1-slash-popup,2-models-panel,4-usage-panel,5-mention-popup,6-centre-menu,7-draft-pill}.png`,
`docs/built4/memory.png`; `docs/built6/live-test.log`; `main.rs`
(centre pill/overlay, tool ranges/phrase/glyphs/expand, composer
`on_key` + slash inventory, daemon sublabel + `user_row`, top strip
retained in frame, runtime alignment test); `library.rs` (hover_group
reveal, row_widths clamp, tick_memory, fact_updated_label — by grep);
Shey `design/INDEX.md` then `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. Settings lock evidence: `git log
e626a12..HEAD -- apps/desktop/src/settings_page.rs` (empty). No other
files read. No edits made (this file only).

Evidence limits (bound every score): all frames dark-only at wide
desktop size — Colour caps at 8. The built6 proof frames predate the
built7 sidebar footer (they still show the old banner box); they are
credited only for composer/centre states, never for sidebar anatomy —
sidebar is judged on built7 launch + crop + code + runtime test.
Tool steps have **no demo frame and no live-turn film**: grouping,
phrases, glyphs and expand are judged on code + unit/runtime tests
(82 desktop tests passed per boss re-run; clippy `-D warnings` and fmt
clean). Live composer evidence: `live-test.log` shows connect (line 1),
skills fetched on slash open (line 13), script completing clean
(lines 22–23) with zero errors and no send ops in the log — the typed
`/mo` → `/models` → model tap → `/usage` → `@de` sequence per the
brief. No live chat turn, relay arrival, forget, delete press or
window drag is in any log, so those paths rest on code + tests as in
built4. Cover-the-logo: passes on Messages (floating pill face+name is
now the in-chat signature; bubble-free runs carry no leader by lock)
and Sidebar (roster blobs + crop alignment); structural partial on
Memory/Settings (Identity 7 caps, unchanged). Re-colour test: blobs,
floating pill/hero and relay divider resist a library recolour; the
rest is library-shaped and scored as such.

Scoring boundary (unchanged from built3–built5): proof-only debts
(behaviour in code, film/frame missing) do not by themselves cap a
category; shipped user-visible absences still cap at 8 — this round
that leaves exactly one standing cap, Messages Copy 8 (live relay
time, carried M-D5). Honest stand-ins (UTC relay time, clamp
heuristics, invisible-but-hit-testable reveal actions, hard-coded
pill shadow) are tagged [debt] and do not alone fail a part where
behaviour is truthful.

## Boss eyeball notes — verified

- **Centre pill overlaps transcript, header avatar gone, runs
  leader-free, @Social chip inline, Working ticking: verified** in
  `launch.png` and built6 proofs (Working · 0s/1s/3s/9s/13s/16s across
  frames — elapsed is live). The overlap is the locked anatomy
  (`design.md` §3 centre pill), not a framing accident: the pill is a
  true pinned overlay (`main.rs:6888-6893`), so first-line words pass
  under it while scrolling — accepted per lock and reference.
- **Sidebar crop: gear + avatar left edges align, names share the
  column, sublabel readable, Retry on the name line: verified** —
  Settings gear and AS avatar share the left edge, "Settings" and
  "Armand Segall" share the text column, amber dot + "Daemon not
  reachable" sits under the name, tiny Retry pill at the name line's
  right end. Full frame shows the same in the pinned footer.
- **Built6 proof states are real screens in their real places:**
  slash popup with command + skills sections, models panel with
  selected row + Default chip + truthful footer, usage panel with
  derived counts and honest `—` dashes, mention popup, centre menu
  open (240px, selected raised), draft pill centred in the empty
  transcript with armed purple Send. No specimen scaffolding ships.

## Open questions — answered one line each

- **OQ1 (Memory `group_opacity(0)` actions hit-testable while
  invisible):** Accept as [debt], do not gate ship — hover/focus
  lights the group before any deliberate press, touch keeps the
  press-toggle fallback, and Forget sits behind the real Undo window;
  gate hit-testing on opacity when the kit allows (B-D4). Rule:
  `design/states.md` Destructive (prefer undo); `design/tokens.md`
  states on every control.
- **OQ2 (relay time UTC matching jobs `fmt_ms` vs local):** Accept —
  honestly derived from the real ts, omitted when unknown, and
  consistent with the jobs page; convert relay + jobs to local offset
  together as one [debt] so they never diverge (M-D6). Rule:
  `design/taste.md` consistency doc; `design/psychology.md` honesty
  line.
- **OQ3 (tool steps runtime-test-only, no live turn film):** Messages
  can pass ship on code+tests — phrases, fps30 loops, REFLOW expand and
  approval exclusion are unit/runtime-tested and the filmed orbit/slot
  motions carry Motion — but the tool-step film is honestly still
  owed (M-D9) and must not be claimed as filmed. Rule:
  `design/motion.md` (loops paced, transform/opacity only — met in
  code); `design/done.md` Craft (every state shown — proof debt, not
  behaviour gap).

---

## Messages A — centre identity + grouped tools (built7)

Page structure (`launch.png`: text-only header "Launch Bot / Running ·
@launch-bot" + `…` → floating centre pill [20px face + name + chevron]
over the first transcript lines → bubble-free runs with Worked meta
(no leaders), inline @Social chip in run 2 → user pills → approval
card → thinking row "Working · 0s" → composer with Stop slot).
Composer states framed in built6 proofs: slash popup (`/mo` typed,
Commands `/models` row, Skills section), models panel (kimi-k3
selected/Default/check, "Applies to your next message" footer),
usage panel (derived-or-`—` rows), mention popup (Launch Bot row),
centre menu open (240px bot list, selected raised), draft empty
transcript (pill centred in-flow, armed Send in the draft wot's
colour).

Credited as built — **centre pill true overlay:** `centre_bot_pill`
(`main.rs:5966-6062`) is the display bot's 20px own-accent face + name
13/600 + drawn chevron in a SURFACE2 hairline pill (h32, px10, radius
full, hover/press SNAP, focus-preserving), pinned over the stream top
(`centre-pill-overlay`, pin top 10, `:6878-6896`); menu is 240px,
radius 12, enter_snap/POP, 24px faces + names + muted status,
selected raised SURFACE2; selection starts a new draft in a session
(never mutates it), menu closed on switch (test `:8116`). Header
carries name+status text only — no avatar in any chat view
(`:6573-6576`); run leaders removed by lock (assistant items render
bubble-free text + Worked only, `:3934-3945`); empty transcripts
centre the same pill in-flow (`:3418-3424`, test `:7516`). **Composer
system:** trailing-`@`/`/` triggers (start/after-whitespace only),
keyboard via `text_input.on_key` (`composer_on_key` `:5343-5416` —
Up/Down select, Enter accepts only an arrow-made selection so plain
Enter still sends, Tab accepts, Esc dismisses this query, Up on
empty composer walks history via `recall_target`); slash inventory
is real commands only (`:4917-4942` — `/compact` inserts for the
send-path `Op::Compact` parse, `/models` one-shot next-message
picker, `/usage` derived-or-dash panel, `/undo` local recall that
never unsends; activation `:5236-5260`); skill rows insert
`/skill-name ` as the new flagged convention (`:5275-5277`); skills
fetch on slash open (live log line 13; proof-1's "Skills appear
after opening Skills" note is the honest unloaded state). Mention
chips render inline as neutral raised pills, mini avatar for known
bots, bold for unknown (`mention_chip` `:2843-2897`; framed
`@Social` chip in launch). **Tool grouping:** consecutive groupable
tools form one borderless group, non-tools break runs and
approval-pending tools are excluded to their cards
(`tool_activity_ranges` `:2550-2566`, `tool_is_groupable` `:2543`,
test `:7573`); phrase map is human gerunds from the fold label with
filename/host extraction and middle-truncation, no jargon
(`tool_step_phrase` `:2671ff`, tests `:7636-7667`); running = drawn
asterisk in the chat wot's accent rotating 1.4s **fps30** plus label
opacity shimmer .55–1 **fps30** (`tool_asterisk` `:3559-3581`,
`:3691`), done = muted check, failed = red × (`:3662-3681`);
click expands under the same `tool/{call}` key with REFLOW to chip +
args + status + output tail + guardian line (`:3707-3783`). Retained
from built4: timed-snapshot Worked/relay time, measured relay clamp,
Send/Stop slot (`design.md` §3 lock now also cleans §5's stale Mic
line is **not** done — §5 still says "Mic, Send, and Stop",
`docs/design.md:69`; carried as M-D8), thinking orbit filmed,
`tx.animated()` rescue. Not credited beyond code/tests: tool steps
never framed or filmed live (OQ3/M-D9); `/compact` send-path and
`/undo` recall unframed; live relay time still absent (caps Copy);
pill shadow uses a hard-coded `#00000055` (`:5987,6016`, M-D12).

| Category | Variant | Built4 | Built7 | Δ vs built4 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 (pill is the in-chat signature now) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 (centre/tool/popup parts shipped; tool proof owed) |
| Minute detail | 9 | 9 | **9** | 0 (overlap is locked; shadow hex → debt) |
| States | 9 | 9 | **9** | 0 (popup/keyboard states framed + tested) |
| Motion proof | 9 | 9 | **9** | 0 (orbit film retained; tool loops code-paced) |
| Copy | 9 | 8 | **8** | 0 (live relay time cap stands) |

**Overall 8.7 — PASS** (61/70; bar met, floor met). The redesign is
the current lock executed faithfully: identity moved from per-run
leaders to the floating pill + header text (relay faces untouched),
composer gained a real, truthful command/mention system with correct
keyboard semantics (plain Enter still sends), and tool activity is
one grouped component with human phrases and paced glyph loops.
Nothing is faked: usage dashes, models "next message only", `/undo`
never-unsends and the skills-unloaded note are all honest. Copy
stays at 8 for the one carried shipped absence (live relay time);
tool-step framing is a proof debt (M-D9), explicitly not claimed as
filmed.

**Motion inventory — Messages (built7):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation 1.4s + pulse, `.fps(30)` | Filmed 60/60 (retained); elapsed live in proofs |
| Tool asterisk (running) | rotation 1.4s `.fps(30)` in chat-wot accent (`:3564`) | Code + tests; **unfilmed** [M-D9] |
| Tool label shimmer | opacity .55–1 1.4s `.fps(30)` (`:3691`) | Code only (kit has no text-gradient sweep — honest stand-in, commented) |
| Tool expand | REFLOW height, `tool/{call}` key reuse + chevron (`:3707-3706`) | Code + tests; unframed [M-D9] |
| Centre pill menu | `enter_snap` + POP, chevron under pill (`:6017-6018`) | Framed open (proof-6); motion unfilmed |
| Composer slot morph | keyed Send/Stop MORPH; empty Send static-disabled | Code + test; armed Send framed (proof-7) |
| Message/relay enter | `enter_rise` + `enter_in_instant` + poll `tx.animated()` | Live-mount fix retained |
| Popup enters (slash/mention/models/usage) | overlay panels above composer | Framed live (proofs 1/2/4/5); motion unfilmed |
| Reduce Motion | Rune classes; no RM-on crop/film | [debt] proof-only |

Motion proof **9/10** retained on the filmed orbit/slot evidence with
every new loop paced fps30 and transform/opacity-only in code; the
tool-step and popup motions join the proof debt rather than the score.

### Remaining fixes — Messages

1. **M-D9 [P2][debt]** Tool-step live proof (OQ3): boss live-turn
   film/frames showing running asterisk + shimmer, done check,
   failed ×, and one expanded step (chip/args/output/guardian);
   frame `/compact` executing via `Op::Compact` and `/undo` recall.
   Until then tool motion is code+tests only — do not claim it filmed.
   Rule: `design/done.md` Craft (every state shown); `design/motion.md`
   Reduced motion (asterisk/shimmer RM behaviour included).
2. **M-D5 [P2][debt]** Live relay time: carry event ts on the delta so
   live relays show the time word without reload (caps Copy at 8).
   Rule: identity Signature C; `design/psychology.md` honesty line.
3. **M-D6 [P2][debt]** Relay + jobs times UTC→local in one change
   (OQ2). Rule: `design/taste.md` consistency doc.
4. **M-D7 [P2][debt]** Remaining proof set: relay divider with time
   framed, RM-on thinking/tool crops, light-mode + narrow/200%
   frames (focused composer and armed Send are now framed in
   proofs — credited). Rule: `design/done.md` Craft; §7 cross-screen.
5. **M-D8 [P2][build-fix]** Lock text: `design.md` §5 still lists a
   Mic slot state (`:69`) — delete it; shipped slot is Send/Stop only.
   Rule: `design/taste.md` consistency doc.
6. **M-D12 [P2][debt]** Tokenise the centre pill/menu shadow
   (`c("#00000055")`, `main.rs:5987,6016`) to an existing constant —
   no hard-coded colour in new components. Rule: `docs/design.md` §2
   (existing constants only); `design/tokens.md` no hardcoded values.

---

## Sidebar — daemon sublabel footer (built7)

Page structure (built7 launch + crop): fixed top (draggable strip →
New chat pill y48 | search circle) → scrolling middle (Wots rows,
Chats + seeded row) → pinned footer (hairline · Library 5-cell row ·
Settings gear row · profile row [28px avatar, name + tiny Retry only
when disconnected, sublabel dot + status word]). No banner box
anywhere.

Credited as built — **banner deleted, sublabel shipped:**
`daemon_status_line` folds connected/version/label to one word
(`main.rs:977-989`, tested `:7831-7840`); profile row renders a 6px
semantic dot (green connected / amber not, `:6541-6545`) + muted
status word under the name (`:6547-6555`), and only while disconnected
a h24 outline Retry at the name line's right end on the same
`request_reconnect` flag as the old banner (`:6464-6509`, comment
`:6466-6468` — Retry on the name line is what lets the full
"Daemon not reachable" word fit under the name). Runtime test
(`:7845-7893`) asserts in both states: no `daemon-banner`/
`daemon-connected` nodes, sublabel present, Retry present only
disconnected. **Alignment x26/x64, runtime-measured:** the same test
asserts wot avatar, Settings gear and profile avatar left edges
within 3px (centres from the live tree), and the Settings label now
pads onto the shared text column (`:4640-4641` — gear 16 + 22 gap →
label x64, matching profile/wot names at x64); crop visual confirms
gear/avatar edges and label/name columns coincide. SB-D3 profile
geometry retained (28/radius14, px10/ml10, `:6510-6530`). Top strip
and header drag retained in frame (clear strip, pill below, header
first). Not credited beyond code: connected sublabel is runtime-test
evidence, not a framed shot (offline framed in launch+crop);
12px sublabel/Retry words (`:6505,6550`) sit below the §2 13px floor
under the specific §3 lock (`design.md:52`) — lock inconsistency
carried below, not scored against the builder who followed the lock
word-fit rationale.

| Category | Variant | Built4 | Built5 | Built7 | Δ vs built4 |
|---|---|---|---|---|---|
| Identity | 9 | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | 9 | **9** | 0 (sublabel anatomy per lock) |
| Minute detail | 9 | 8 | 9 | **9** | +1 (x26/x64 unified + SB-D3 retained) |
| States | 8 | 8 | 8 | **8** | 0 (connected sublabel unframed) |
| Motion proof | 8 | 8 | 8 | **8** | 0 (proof caps stand) |
| Copy | 9 | 9 | 9 | **9** | 0 (status words unchanged) |

**Overall 8.6 — PASS** (60/70; bar met exactly, floor met). The
footer loses a whole banner box and gains nothing worse: daemon
state reads once, in words + dot, under the profile name, with Retry
exactly when disconnected and on the same verified reconnect path.
Minute holds at the restored 9 with the stronger x26/x64 system now
runtime-tested (the built4 −1 was the profile block alone; built5
closed it and built7 extends the same column to the Settings label).
States/Motion hold built4/5 proof caps — the connected sublabel
frame joins SB-D4's list, it does not hold a point.

**Motion inventory — Sidebar (built7):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops; running widens eyes | Filmed window-wide (retained) |
| Library cells / Settings row | hover + press 0.97 SNAP | Live taps hit (built6 log class) |
| Daemon sublabel | static dot+word swap (banner `enter_rise` deleted with the box) | Unframed transition; code pass |
| Profile Retry | SNAP pill, press scale | Framed (crop); motion unfilmed |
| Top chrome drag | strip + header `.window_drag()` | Verified placement; drag film owed |
| Delete → Undo, scroll clip, hero/RM | as built4 | Shipped + tested; films owed |

### Remaining fixes — Sidebar

1. **SB-E1 [P2][build-fix]** Lock consistency: daemon sublabel and
   Retry words are 12px (`main.rs:6505,6550`) against the §2 floor
   (no reading text below 13px) — either amend §2 with an explicit
   sublabel exception or raise both to 13px and re-prove the
   disconnected word-fit at sidebar width. Builder followed §3
   (`design.md:52`); fix the lock, not the geometry, first. Rule:
   `docs/design.md` §2 type floor vs §3 daemon sublabel;
   `design/tokens.md` type floor.
2. **SB-D4 [P2][debt]** Proof set (updated): connected-sublabel frame
   (runtime-tested, unframed), live drag film, Sure?/Undo frames,
   short-height clip with seeded row, overflow-open frame, RM-on
   hero film, light + 200% frames. Rule: `design/done.md` Craft;
   `design/motion.md` Reduced motion.

---

## Memory B — compact hairline rows (built7)

Page structure: unchanged from built4 (`memory.png` re-supplied and
re-verified: owner header + search/Dream, segmented filter, hairline
fact rows with kind chip/stars/#id/Shared/tags, footer ages, revealed
first-row actions, core notes below).

Credited as built — **unchanged since the built4 PASS, re-verified by
grep at the same sites:** true `hover_group` reveal with
`group_opacity(0→1)` 150ms tween (`library.rs:1623,1182`), press-toggle
tap fallback retained, Show/Undo pinned; measured clamp via
`on_layout_tx` → `row_widths` (`:1629-1633`) with tier fallback
(`:918`); `tick_memory` poll flush (`:252`, tested `:3164`); footer
`updated … ago` from `updated_at_ms`, omitted when 0 (`:851,1495`,
tested `:3206`). No built7 change to this part is in scope or
evidence — the built7 work touched composer/sidebar/tool paths only.

| Category | Variant | Built4 | Built7 | Δ vs built4 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 (structural ceiling) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 9 | 9 | **9** | 0 |
| States | 9 | 9 | **9** | 0 |
| Motion proof | 9 | 9 | **9** | 0 |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.6 — PASS** (60/70, unchanged). The lock stands on the
same evidence as built4; OQ1 here is built4's OQ2/B-D4, answered
above (accept as [debt]).

### Remaining fixes — Memory (carried, renumbered debts only)

1. **B-D4 [P2][debt]** Gate reveal-action hit-testing on group lit
   state when the kit allows (OQ1). Rule: `design/states.md`
   Destructive; `design/tokens.md` states on every control.
2. **B-D5 [P2][debt]** Proof set: hover-reveal film, focused-search
   frame, narrow/200% clamp frames, RM-on, light mode. Rule:
   `design/done.md` Craft; `design/motion.md` Reduced motion.
3. **B-D6 [P2][debt]** Clamp heuristic → rendered-line measurement
   (0.55× fixed-14px budget + 752px pre-measure fallback). Rule:
   `docs/design.md` §7 B17b.

---

## Settings A — lock stands (no rescore)

`git log e626a12..HEAD -- apps/desktop/src/settings_page.rs` is
**empty**: the file has not changed since the built4-era commit
`e626a12` (its last touch is `0f749de`, the built3 fix round). The
built4/built5 verdict therefore stands without rescoring:
**8.6 PASS (60/70)** — focus rings at five sites, disabled pills on
real fields, General values in TEXT, truly-disabled footer, all as
recorded in built4 §Settings. Remaining item is the carried S-D5
proof set only ([debt], non-blocking).

---

## Ship verdict (whole app)

- **Messages — PASS 8.7, ship.** Centre-pill identity, composer
  popups and grouped tool steps are lock-faithful and framed/tested;
  tool-step live film (M-D9) and live relay time (M-D5) are honest
  [debt]s, neither a dishonesty nor a score blocker.
- **Sidebar — PASS 8.6, ship.** Sublabel footer is quieter than the
  banner it replaced, Retry semantics unchanged, x26/x64 alignment
  runtime-tested; SB-E1 is a lock-text fix, SB-D4 proof only.
- **Memory — PASS 8.6, ship** (lock unchanged; B-D4–B-D6 debts ride).
- **Settings — PASS 8.6 by lock** (git-empty since built4).

**Whole app: PASS in all four parts at ≥8.5, no category below 7 —
ship it.** The only [build-fix] items are lock-text level (M-D8 Mic
line, SB-E1 12px exception); everything else is [debt] proof and
follow-up work, with the boss's live tool-turn film (M-D9) the first
capture owed after ship.
