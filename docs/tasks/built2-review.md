# Built2 review — fixed winners re-scored (Messages / Memory / Settings / Sidebar)

Verdict: **FAIL all four parts against the bar (≥8.5, no category below 7)** —
Messages 8.3, Memory 8.0, Settings 8.4, Sidebar 8.1. Every prior P0/P1 fix
landed and is verified in code + frames below (bubble-free runs, body-colour
mentions, thinking elapsed, composer focus ring, banner + wired Retry,
delete confirm arm, facts-first Memory with truthful pending Undo, single
page titles, truly-disabled save bar, disjoint Settings rail). Scores stay
below the bar for evidence reasons, not redesign reasons: dark-only frames
cap Colour at 8 everywhere, no Reduce-Motion-on proof exists for any part
(cap counted under States), Memory sits exactly at its variant ceiling
(Identity 7 structural + clamp/hover debts), Settings is one point short
(non-text focus rings still absent), and a new user-reported top-chrome
flaw (traffic-light clearance + missing sidebar drag strip, §Sidebar SB-C1)
eats the Sidebar restore gains. No score was raised to reach the bar.

| Part | Variant | Built1 | Built2 | Δ vs built1 | Categories <7 | Verdict |
|---|---|---|---|---|---|---|
| Messages A | 8.7 PASS locked | 7.3 (51/70) | **8.3 (58/70)** | +1.0 | none | FAIL |
| Memory B | 8.0 | 6.6 (46/70) | **8.0 (56/70)** | +1.4 | none | FAIL (= variant ceiling) |
| Settings A | 8.1 | 8.0 (56/70) | **8.4 (59/70)** | +0.4 | none | FAIL (1 point short) |
| Sidebar | 8.6 PASS locked | 7.9 (55/70) | **8.1 (57/70)** | +0.2 | none | FAIL (chrome flaw SB-C1) |

Without SB-C1 the Sidebar fixes restore 59/70 (8.4); the chrome flaw deducts
Components −1 and Minute −1 as scored below. Cross-screen gate
(`docs/design.md` §7): zero standing global-accent violations remain — the
one built1 violation (blue plain mentions, M-B2) is gone (`MENTION = TEXT`,
`main.rs:66`, "@Social Bot" white in `launch.png`).

Scope read (only these): `docs/design.md`; `docs/tasks/built-review.md`;
`docs/tasks/round7-review.md`; `docs/research/identity-system.md`;
`docs/research/animation-audit.md`; screenshots
`docs/built2/{launch,thinking,settings,memory}.png`; live log
`docs/built2/live-test.log`; `main.rs` sections (assistant run grouping,
relay, composer slot + focus, thinking stamp, header overflow, sidebar
banner/reconnect/delete arm/empty chats, page-title suppression, top-chrome
drag/traffic configuration per the priority addition); `library.rs` Memory
(pending forget, facts-first order, search focus ring); `settings_page.rs`
(disabled clean state, `rail_groups` disjointness, focus-debt comment);
Shey `design/INDEX.md` then `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. No other files read. No edits made (this file only).

Evidence limits (bound every score, same as built1): all four screenshots are
dark-only at wide desktop size — no light-mode frame and no 200%-text frame
exists for any part, so Colour caps at 8. No focused-control frame exists;
focus judged on code (`focus_within_ring`/`focus_ring` calls, `TextEdit.focused`
borders). Motion evidence credited: boss thinking video 58/60 animating plus
builder tap films (slot MORPH cycle, segment matched slide, switch MORPH,
save pulse) per the brief; no Reduce-Motion-on crop/film in evidence for any
part. Live evidence: `live-test.log` shows connect to wotd 0.1.0 (line 2)
and memory/skills/mcp/jobs/runs/secrets replies (lines 12–23) with zero tap
errors on Library cells and the Settings row; no live chat turn, forget, or
delete press is in the log, so those paths are judged on code + unit tests +
demo frames. Gates as run by the boss (not re-run here, review-only): cargo
test desktop 56 passed, clippy `-D warnings` clean, fmt clean. Cover-the-logo:
passes on Messages (bubble-free runs carry face + name per run), passes on
Sidebar (roster blobs + hero), structural partial on Memory/Settings
(header blob / Default-wot only — the Identity 7 cap, unchanged). Re-colour
test (`design/brand.md`): only blobs, floating hero and the relay divider
resist a library recolour; the rest is library-shaped and scored as such.

## Boss eyeball notes — verified / refuted

- **Launch runs bubble-free, face + name once per run, Worked meta: verified.**
  `assistant_run_leader`/`assistant_run_last` (`main.rs:2173-2205`) render the
  20px face + neutral name once at the run leader (`main.rs:3111-3136`),
  body indented 28px, no `BUBBLE_BOT` fill; `launch.png` shows both runs
  separated by user pills with "Worked 14 s" / "Worked 9 s" at 13px muted.
  Caveat scored under Messages: the framed Worked values are demo-seeded
  (`main.rs:612,620`); the live stamp (`turn_completed`, `main.rs:1454-1467`)
  works for in-session completions, snapshot-loaded history carries
  `worked_s: None` (OQ3).
- **Mentions body colour: verified.** `MENTION = TEXT` (`main.rs:66`);
  `@Social Bot` renders white body text in `launch.png`.
- **Thinking "Working · 0s": verified.** Poll stamps `run_started_t` on the
  running transition (`main.rs:1682-1686`); `thinking_label` formats
  "Verb · Ns" (`main.rs:2161-2166`); fallback verb is honest "Working"
  (`main.rs:4746-4748`). Both frames show "Working · 0s" (first-frame stamp).
- **Banner one line with Retry; Chats/No chats yet: verified.** Offline copy
  "Daemon not reachable" + Retry pill fits at 13px in every frame;
  `section_label("Chats")` + "No chats yet" render unconditionally
  (`main.rs:4141-4150`), visible in all four screenshots.
- **Memory facts first, core notes below, Shared word-only: verified.**
  `memory_view` renders filter → fact rows → core notes
  (`library.rs:1875-1993`); `memory.png` shows three fact rows legible at
  800px tall, first row revealed (SURFACE fill, Make shared/Forget visible),
  others actions-hidden, USER.md card below with plain semibold "Shared"
  word (`library.rs:2030-2036`), no green anywhere on the page.
- **Settings single title, disjoint General, disabled footer: verified.**
  Shell header is empty on Settings/Memory (`main.rs:4508-4518`); pane title
  only in `settings.png`. `rail_groups` is disjoint with Basics owning the
  editables (`settings_page.rs:1163-1172`); General is a read-only defaults
  summary + Global prompt (`settings_page.rs:1799-1864`, framed). Clean
  Save/Revert render with no role/press/hover (`settings_page.rs:1889-1907,
  1955-1975`), framed grey with the fixed 104px Save slot.
- **Top chrome cramped near traffic lights, no drag area: verified in code,
  with one correction (see Sidebar SB-C1).** A drag region exists but only on
  the main header row; the sidebar top-left quadrant and the draft
  bot-switcher row (which renders *above* the header in Draft mode) have
  none, and traffic clearance is a 32px zone at 14px side padding. Scored
  under Sidebar Components + Minute as instructed.

## Open questions — answered one line each

- **OQ1 (Memory pending flush has no idle tick; flushes on next
  interaction/reply):** Acceptable as a [P1][build-fix], not a ship-clean
  pass — no false "Kept" can occur (Undo past deadline flushes,
  `library.rs:1381-1386`), but the row keeps showing "Forgotten + Undo"
  past its 5s window while idle, so add the trivial poll-time flush
  (`poll` already holds `&mut State` every frame, `main.rs:1636`) instead
  of carrying it as a debt. Rule: `design/psychology.md` honesty line;
  `design/states.md` Destructive (undo window must be real in the UI, not
  only at press time).
- **OQ2 (Settings General summary invents no account field):** Accept —
  the summary shows only real State values (model/effort/mode/default wot,
  `settings_page.rs:1189-1211`) read-only, with edits directed to Basics;
  no fabricated field, disjointness unit-tested. Rule: `design/taste.md`
  one subject per destination; `design/psychology.md` honesty line.
- **OQ3 (snapshot-loaded history lacks `worked_s`):** Accept as [debt] —
  the protocol carries no timing, so history must omit Worked rather than
  fake it; it caps Messages Components/Copy at 8 until the protocol sends
  durations. Rule: `design/psychology.md` honesty line; `docs/design.md`
  §3 finished meta ("from the real run event").

---

## Messages A — centred notice (built2)

Page structure (`launch.png` / `thinking.png`, `main.rs` message_view):
header 56px [blob 28] Launch Bot / Running · @launch-bot + `…` → centred
date words → wot reply run (20px face + name once, bubble-free body,
"Worked 14 s" meta) → user pill → second run ("Worked 9 s") → user pill →
approval card (launch only) → thinking row (orbit + "Working · 0s") →
composer pill (field + 36px slot; Stop while running). Relay path unchanged
in code: centred hairline — 18px face + name + "messaged you" — hairline,
body clamped below (`main.rs:3198-3259`).

Credited as built — all five built1 fixes verified: **M-B1** bubble-free run
grouping (`assistant_run_leader`/`assistant_run_last`, face+name once, body
indent 28 = face 20 + gap 8, Worked meta on the run's last item with tool
count tail); **M-B2** `MENTION = TEXT`, no blue span anywhere in chat paths;
**M-B3** poll-stamped elapsed (`run_started_t`, `thinking_label`), baked
"Exploring" gone; **M-B4** composer `focus_within_ring(1.5, 2.0, TEXT)` +
slot `focus_ring(1.5, 2.0, TEXT)` (`main.rs:4945,5004`), Send fill = chat
wot's light accent with near-black glyph in its chat, neutral TEXT outside
(`main.rs:4954-4961`; Stop framed in both screenshots, Send code-verified);
**M-B5** no sub-13px `body()` remains in `main.rs` (grep clean: queue/error/
tool/paused/chip paths all ≥13), heart reaction is now a drawn-shape icon
(`heart_icon`, `main.rs:2947-2973`). Relay fingerprint, slot derivation
(running → Stop ahead of draft → Send → Mic), `tx.animated()` poll rescue
and fps30 pacing from built1 all retained. Not credited beyond code: no
focused-state frame (ring is an API call, never photographed), Mic slot
still a labelled no-op with role=button and no press handler
(`main.rs:4969-4972`, M-B6 carried), relay time still absent (protocol),
snapshot history carries no Worked meta (OQ3).

| Category | Variant | Built1 | Built2 | Δ vs built1 |
|---|---|---|---|---|
| Identity | 9 | 7 | **9** | +2 |
| Colour discipline | 8 | 7 | **8** | +1 |
| Components | 9 | 7 | **8** | +1 |
| Minute detail | 8 | 7 | **8** | +1 |
| States | 9 | 8 | **8** | 0 |
| Motion proof | 9 | 8 | **9** | +1 |
| Copy | 9 | 7 | **8** | +1 |

**Overall 8.3 — FAIL** (58/70; bar 60/70, floor met). Identity restores to 9:
cover the header and the transcript now identifies the speaker every run
(face + name + bubble-free left body vs right user pill vs centred relay —
three authorships, three shapes). Colour restores to the variant 8 (mention
blue gone; dark-only evidence still caps). Components stops at 8 on the
OQ3 incompleteness: the Worked meta line — the component that closes a run —
exists only for turns completed while the app is open (and as demo seed in
the frames); reopened history silently loses it, so the run anatomy is not
yet identical at every arrival path. Minute restores to variant 8 (sub-13
sweep verified by grep) capped by the relay char-budget clamp stand-in.
States holds at 8: focus ring + elapsed + slot derivation are real, but the
focused state is never framed, Reduce-Motion-on static thinking is unproven,
and the Mic slot remains a dead button (rubric: no dead controls). Motion
rises to 9 on the boss's evidence standard for this round: thinking video
58/60 animating (orbit rotation + core pulse, both `.fps(30)`) plus the
slot MORPH tap film — the signature motions are filmed; the missing
RM-on/static proof is counted under States above. Copy stops at 8:
"Working · Ns" and in-session "Worked N s" are now true words, but relay
time is still absent and history Worked values are absent, so two locked
copy items remain protocol-bound.

**Motion inventory — Messages (built2):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation 1.4s + scale pulse, both `.fps(30)` (`main.rs:2878,2900`) | Filmed 58/60 (thinking) |
| Streaming caret | opacity loop `.fps(30)` (`main.rs:3159`) | Paced; code only |
| Composer slot morph | keyed by state, MORPH scale/opacity (`main.rs:4944-4951`) | Tap film credited |
| Message/relay enter | `enter_rise` + `enter_in_instant`, stagger (`main.rs:3107-3109`) + poll `tx.animated()` rescue (`main.rs:1704-1710`) | Live-mount fix retained |
| Empty hero float | ±4px sequence 2.4s + shadow scale `.fps(30)` | Code only; no frame |
| Reduce Motion | Rune classes in settings; no chat RM-on crop/film | [debt] unproven → States cap |

Motion proof **9/10**: signature motions filmed within budgets (thinking
video + slot morph film), every loop paced, elapsed text now live; the
RM-on static variant remains owed proof, counted under States.

### Remaining fixes — Messages

1. **M-C1 [P2][build-fix]** Mic slot: wire voice input or render the slot
   non-interactive/disabled while empty — today it carries role=button +
   "Voice input (soon)" with no handler, a dead control on the primary
   surface. Rule: `design/anti-slop.md` dead controls; `design/states.md`
   (every control responds or is disabled).
2. **M-C2 [P2][build-fix]** Proof frames for the landed states: focused
   composer ring, Send state in the chat wot's light accent, and RM-on
   static thinking crop in the shipped binary. Rule: `design/tokens.md`
   visible focus on every control; `design/motion.md` Reduced motion;
   `design/done.md` Craft (every state shown).
3. **M-C3 [P2][debt]** Protocol-bound copy/clamp items: event timestamps +
   run durations (relay time, snapshot Worked meta, OQ3) and measured
   3-line relay clamp replacing the char budget (`relay_clamp_budget`,
   `main.rs:2210-2212`). Rule: identity Signature C (time muted);
   `design/done.md` Craft (all widths); `docs/design.md` §3 finished meta.
4. **M-C4 [P1][build-fix]** Cross-reference, not double-counted here: draft
   bot-switcher pills render above the chat header at traffic level with no
   drag region — scored and specified under Sidebar SB-C1. Rule:
   `design/anti-slop.md` safe areas; `design/tokens.md` spacing floor.

---

## Memory B — compact hairline rows (built2)

Page structure (`memory.png`, `library.rs memory_view`): empty shell header
(drag bar, no title) → pane header [owner blob 28] "Memory" 24px /
"Launch Bot · private unless marked shared" + search pill + Dream now →
status + stats lines (13px) → segmented filter (All facts selected,
sliding matched pill) → fact rows (kind chip · stars · #id · Shared word ·
#tags; body clamped; footer recalled/source left, actions right) → "Core
notes" label → USER.md / MEMORY.md editor cards (radius 12, SURFACE fill,
word-only Shared) → history hits when queried.

Credited as built — **B-B1** truthful pending Undo verified end to end:
Forget only snapshots + marks pending (`library.rs:1455-1478`), no op sent;
row renders muted with Forgotten + pinned Undo; Undo before deadline cancels
the entry and can never flush, status reads "Kept #id." (never the old false
"Restored"), and Undo past deadline flushes the real op instead of lying
(`library.rs:1377-1392`); list replies never prune pending entries (daemon
still holds the fact, nothing to resurrect); flush requeues on send failure
rather than claiming forgotten (`library.rs:193-236`); unit tests cover
defer/cancel/offline-flush. **B-B2** core-note Shared is semibold TEXT2 word
only, `GREEN_OK`/`#12251a` deleted from this path (framed). **B-B3** facts
render before core notes; three fact rows are legible in the 800px-tall
frame. **B-B4** Memory-page text all ≥13px (status/stats/bytes framed at
13), editor fill `SURFACE2` (was `#101010`), card radius 12 (was 18).
**B-B5 (search half)** real focus ring: pill border switches to 1.5px TEXT
from `TextEdit.focused` (`library.rs:1728-1756`). **B-B7 (title half)**
shell title suppressed (OQ/B-B7 title duplication gone in frame). Not
credited: B12 true hover/focus-within reveal (press-toggle stand-in retained,
honestly commented), B17b measured clamp (291-char budget stand-in retained),
learned-age in footers (rows read "learned" / "learned in a chat" / "dreamed"
with no time — protocol carries no timestamp), idle-tick flush (OQ1).

| Category | Variant | Built1 | Built2 | Δ vs built1 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 |
| Colour discipline | 8 | 6 | **8** | +2 |
| Components | 9 | 7 | **9** | +2 |
| Minute detail | 8 | 6 | **8** | +2 |
| States | 8 | 7 | **8** | +1 |
| Motion proof | 8 | 7 | **8** | +1 |
| Copy | 8 | 6 | **8** | +2 |

**Overall 8.0 — FAIL** (56/70; bar 60/70, floor met; exactly the locked
variant's score). This is the honest ceiling of the current evidence:
Identity 7 is structural (header blob + Empty hero only, cover-the-logo
partial by design), Colour 8 is the dark-only cap, and Minute/States/Motion/
Copy each restore to variant level (8) but no higher, because their remaining
caps are real — char-budget clamp (Minute), press-toggle reveal + unframed
search ring + no RM proof (States), segment film only with reveal/enter/RM
motions unfilmed (Motion), age-less "learned" footers + premature "Forgotten"
row label while merely pending (Copy). The built1 P0 blockers (lying Undo,
green Shared) are genuinely gone — that honesty/floor repair is the +1.4 —
but 8.5 was never reachable for this part without the debts below closing,
exactly as round 7 predicted.

**Motion inventory — Memory (built2):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | `enter_snap` + delay idx*0.03, REFLOW (`library.rs:1515-1518`) | Code only; no built film |
| Filter selection | matched-pill segmented slides (`library.rs:1190-1236`) | Tap film credited (segment matched) |
| Reveal share/Forget | press toggle only; actions render conditionally (`library.rs:1406-1479`) | Not hover SNAP opacity [B12 debt] |
| Show all/less + Undo | REFLOW row height; Undo is a press that cancels pending | Code pass; motion unfilmed |
| Skeleton pulse | real-shape rows, opacity `.fps(30)` (`library.rs:1562`) | Code only |
| Empty bot float | centred hero group, ±4px sequence (`library.rs:1547-1551`) | Code only; no frame |
| Search focus | TEXT border from `TextEdit.focused` (`library.rs:1728-1732`) | Real ring; unframed |

Motion proof **8/10**: segment slide filmed and tokens correct throughout;
capped by the unfilmed signature interaction (reveal), row enters, and
RM-on proof.

### Remaining fixes — Memory

1. **B-C1 [P1][build-fix]** OQ1 poll-time flush: call the expiry flush from
   `poll` (has `&mut State` per frame) so pending rows resolve at their 5s
   deadline instead of lingering as "Forgotten + Undo" while idle. Rule:
   `design/psychology.md` honesty line; `design/states.md` Destructive.
2. **B-C2 [P1][debt]** B12 true group hover/focus-within reveal for
   share/Forget (150ms SNAP opacity; Show all/less + Undo pinned) — press
   toggle remains the stand-in until the kit exposes a hover signal. Rule:
   `docs/design.md` §3 Memory rows; `design/motion.md` (motion from motifs).
3. **B-C3 [P2][debt]** B17b measured 3-line clamp against real row width at
   all widths incl. <800px and 200% text; footer learned-age needs protocol
   timestamps. Rule: `design/done.md` Craft (all widths, 200% text);
   `docs/design.md` §3 Memory rows footer meta.
4. **B-C4 [P2][build-fix/debt]** Proof set: focused-search frame, revealed-row
   and RM-on films, one light-mode frame (Colour cap), skeleton/empty frames
   in the shipped binary. Rule: `design/tokens.md` visible focus;
   `design/motion.md` Reduced motion; `design/done.md` Craft.

---

## Settings A — rail + grouped segmented (built2)

Page structure (`settings.png`, `settings_page.rs view`): empty shell header
→ 200px rail (General selected raised pill; Basics/Learning/Guard/
Compaction/Embeddings, drawn 16px icons) → hairline → pane: 24px "Settings"
+ × + settings.json path → General group (read-only defaults summary card:
model/effort/approval/default-wot values) → Global prompt group (Edit) →
pinned footer (status left, Revert + Save right, 104px fixed slot). No
second shell title anywhere in the frame.

Credited as built — **S-B1** shell title suppressed on Settings (and Memory),
pane title retained; **S-B2** clean state truly disabled: `footer_enabled`
gate removes role, press scale/motion, hover and handler for both Save and
Revert when clean/saving (`settings_page.rs:1869-1975`), unit-tested, framed
grey in `settings.png` with the slot unshifted; **S-B5** `rail_groups`
disjoint (General → `["general"]`, Basics → `["basics"]`, unknown → General;
`settings_page.rs:1163-1172`, unit-tested `rail_groups_are_disjoint...`),
editable defaults live in Basics only, General shows a read-only summary of
the same values plus the Global prompt editor — the two-destinations-one-card
overlap is gone. Retained from built1: S23 real tokens field (comma-grouped
mirror, muted placeholder, blur/save-only shake), S26b promoted switch tokens
(`SWITCH_ON_TRACK #5a5a5a` / hover `#616161`, contrast carried at 6.4:1 ON /
15.6:1 OFF), pinned footer geometry, closed-by-default popovers.

| Category | Variant | Built1 | Built2 | Δ vs built1 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 8 | 7 | **9** | +2 |
| States | 8 | 8 | **8** | 0 |
| Motion proof | 9 | 8 | **9** | +1 |
| Copy | 8 | 9 | **9** | 0 |

**Overall 8.4 — FAIL by one point** (59/70; bar 60/70, floor met). Minute
rises to 9: every §5.1–5.3 item now passes in frame + code for this page —
single title (hierarchy), real disabled mechanics (no false affordance),
≥13px floor clean by grep in `settings_page.rs`, promoted switch token,
comma-grouped tokens field, label-above pills with truncating values. Motion
restores to 9 on this round's film evidence (switch MORPH mid-travel + save
pulse tap films, per the brief; round-7 precedent credited exactly this
proof class at 9). The single blocking point is States: **S-B3 is documented,
not fixed** — non-text controls (dropdown pills, segments, switches, rail
rows) still have no focus ring anywhere in `settings_page.rs` (grep:
no `focus_ring`/`focus_within_ring` in the file), and the comment justifying
it ("`main.rs` likewise exposes none beyond `TextEdit.focused`",
`settings_page.rs:1350-1355`) is contradicted by this same build:
`main.rs:4945,5004` calls the kit's `focus_ring`/`focus_within_ring` on the
composer slot and pill. Either those APIs work on button-role elements like
the rail/pill rows (as they do on the composer slot) or the builder must
prove the limitation with a test — as shipped, keyboard focus is invisible
on most Settings controls, which is a §5.4 fail and caps States at 8.
Identity 7 / Colour 8 caps are structural/dark-only as before.

**Motion inventory — Settings (built2):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Switch slide | MORPH track + absolute-x thumb on promoted token (`settings_page.rs:973-982`) | Tap film credited (switch MORPH) |
| Segment/rail selection | SNAP + press 0.97 | Code pass; segment film credited |
| Dropdown open | floating menu + chevron SNAP rotate | Code pass; closed framed, open unfilmed in built2 |
| Save cycle | Saving… opacity `.fps(30)` at fixed 104px slot (`settings_page.rs:1914-1916`) | Tap film credited (save pulse) |
| Tokens invalid | shake on blur/save only, RM crossfade claimed | Trigger correct (S23, built1) |
| Group enter / RM | `enter_snap` rows; no RM-on film in evidence | [debt] → counted under States/focus gap |

Motion proof **9/10**: signature motions (switch travel, save pulse) are
now filmed in the built app and every inventoried area is tokenned; group
enter and RM-on films remain owed proof.

### Remaining fixes — Settings

1. **S-C1 [P1][build-fix]** Finish S25 focus rings (the one-point blocker):
   apply `focus_ring(1.5, 2.0, TEXT)` — the exact call proven on the composer
   slot (`main.rs:4945`) — to dropdown pills, segmented options, switches and
   rail rows in `settings_page.rs`, or land a test proving those elements
   cannot take it; delete or correct the `settings_page.rs:1350-1355` comment
   either way. Rule: `design/tokens.md` visible focus on every interactive
   element; identity §5.4 (every control in shot: focused); `design/done.md`
   Craft.
2. **S-C2 [P2][build-fix]** Exercise the disabled dropdown-pill state on a
   real screen (component exists at `settings_page.rs:789-799`; both Basics
   pills pass `enabled: true`) and film group-enter + RM-on variants. Rule:
   `docs/design.md` §5 Settings states; `design/motion.md` Reduced motion.
3. **S-C3 [P2][build-fix]** General summary values render TEXT2 while the
   same values in Basics pills render TEXT (brightest) — one data item, two
   prominences across destinations. Rule: `design/taste.md` consistency doc
   (same word/data, same treatment everywhere).
4. **S-C4 [P2][debt]** Light-mode frame for Settings (lifts the Colour 8
   dark-only cap) at wide + ~800px widths. Rule: `design/done.md` Craft
   (all widths, both modes where the app has both).

---

## Sidebar — current-fixed shell + main chrome (built2)

Page structure (all frames, `main.rs` view): fixed top (traffic-space strip
→ "+ New chat" inverse pill | search circle) → scrolling middle (`min_h(0)`,
hard clip): "Wots" label + New wot, bot rows (28px faces, neutral selected
fill, own-accent running dots), "Chats" label + "No chats yet" (demo seed)
→ pinned footer (hairline · 5-cell Library icon row · daemon banner ·
Settings row · user row). Right pane header: [blob 28] name/status + `…`
only (Session mode).

Credited as built — **SB-B1** banner fits and recovers: short offline copy
"Daemon not reachable" + amber dot + wired Retry pill in one line at 13px
(framed in all screenshots); Retry sets `State.reconnect: Arc<AtomicBool>`
(`main.rs:286-288`) and `io_loop`'s backoff sleeps poll it in 50ms slices
and re-dial at once (`main.rs:754-767,792-894`, unit-tested
`retry_press_sets_the_reconnect_flag`); connected state renders a plain
muted line "Daemon connected · wotd {version}" from the Hello version
(`main.rs:4350-4390`, live log line 2 confirms 0.1.0 arrives) and the user
row no longer duplicates connection state (**SB-B4** dedupe also landed).
**SB-B2** delete arm verified: first press on the selected row's × arms the
slot to a red "Sure?" pill, only a second press while armed calls
`delete_chat`; selecting another row disarms (`main.rs:2048-2059,4186-4257`,
unit-tested). **SB-B3** "Chats" label + "No chats yet" always render
(framed). **SB-B4** selected chat row inner gap is 8px (delete slot absorbed
by right padding only, `main.rs:4196-4199`). Retained from built1: 13px
Library labels with live taps hitting on all five cells + Settings row
(`live-test.log` lines 12–25, zero tap errors), "MCP" one term everywhere,
three-zone pinning framed pinned at 800px tall in every screenshot, header
`…`-only with fully wired overflow menu (Memory first).

### Top chrome — traffic clearance + drag (user-reported priority flaw)

Code facts (grep-verified, `main.rs`): window chrome is
`full_size_content: true, traffic_lights: Some((18.0, 16.0)), drag_regions: true`
(`main.rs:5085-5089`). Exactly **one** element calls `.window_drag()`: the
main-pane header row (`main.rs:4604`). The sidebar `traffic-space` strip
(`main.rs:4018`), the `sidebar-top` row (New chat/search, `main.rs:4022-4071`)
and the draft bot-switcher chips row (`main.rs:4618-4701`) call nothing.
Sidebar metrics: `pt(12) + px(14)`, traffic-space `h(20)` → the New chat pill
(36px tall) starts at y=32, x=14 — below the 16px minimum edge padding in
`docs/design.md` §2, with the pill's top-left corner sitting directly under
the first traffic light at (18,16) and only ~10px of vertical air. In Draft
mode the chips row is appended to `main` *before* the header is appended
(`main.rs:4701` vs `4832`), so the bot-switcher pills render above the
header at traffic level with no drag surface at all. Correction to the
report as worded: a drag region does exist (header row + `drag_regions: true`,
covering the main segment in Session/Settings/Memory modes), so the window
is movable from the right pane — what is missing is (a) any drag surface in
the sidebar top-left quadrant where users naturally grab a full-size-content
window, and (b) a clean top band, because in Draft mode the topmost main row
is the undraggable chips row. Scored here: Components −1 (chrome anatomy:
undersized traffic zone, missing sidebar drag, chips-above-header order) and
Minute −1 (px14 < 16 edge floor, cramped 32px zone). With SB-C1 fixed this
part restores to 59/70 (8.4) on the other fixes alone.

**SB-C1 [P1][build-fix] — exact fix spec (no Chrome change needed):**

1. Sidebar segment: `pt(12)` → `pt(8)`, `px(14)` → `px(16)` (lock's 16px
   minimum edge), `traffic-space` `h(20)` → `h(32)` **and add
   `.window_drag()`** to it, `sidebar-top` row add `mt(8)`. Result: empty
   draggable traffic strip occupies y=8–40, New chat/search (h36) top at
   y=48 with ≥24px clear below the traffic cluster at (18,16) (keep the
   `(18.0, 16.0)` position; controls sit *below* the zone, aligned to the
   16px edge, never beside the lights). Total top block 84px (was 68px);
   the pinned footer absorbs it in the scrolling middle at 800px tall.
2. Main segment: keep the h56 header row with `.window_drag()` as the
   topmost main element; reorder assembly so `header` is appended to `main`
   **before** the draft-chips row (chips get `mt(8)`, px24 aligned under the
   header). Drag band is then continuous full-width: sidebar traffic strip
   (y8–48) + header row (y0–56); header buttons and chips keep their presses
  exactly as today (children already coexist with the header drag in
   Session mode).
3. Verify in the live window (not only `--snap`, which excludes native
   chrome): drag from the sidebar strip and from header gaps moves the
   window; screenshot at 800px tall in Session **and** Draft modes showing
   traffic-light clearance and chips below the header. Rule:
   `design/anti-slop.md` Visual ("Content under the notch or touching screen
   edges" → safe areas, 16–24px edge padding); `design/tokens.md` spacing
   (screen edge padding 16 minimum); identity §5.1 (edge padding ≥16,
   no element touches a screen edge closer than 16px). Priority P1, not P0:
   a working drag surface already exists in the main segment and controls
   are cramped, not occluded — but it must land before this part can pass.

| Category | Variant | Built1 | Built2 | Δ vs built1 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 |
| Components | 8 | 8 | **7** | −1 (SB-C1 chrome) |
| Minute detail | 9 | 8 | **8** | 0 (SB-B4 +1, SB-C1 −1) |
| States | 8 | 7 | **8** | +1 |
| Motion proof | 9 | 8 | **8** | 0 |
| Copy | 9 | 7 | **9** | +2 |

**Overall 8.1 — FAIL** (57/70; bar 60/70, floor met — Components at the
floor of 7). Identity/Colour hold at variant level (blobs, per-wot dots
confined to own rows, neutral selected fills, zero §1 violations in the
shell paths read). Copy restores to 9: the locked banner words now survive
the footer at production width, Retry is a real control, connected state
reads once with the wotd version. Minute nets 8: SB-B4's 8px inner gap and
banner fit restore the built1 point, SB-C1's sub-16px edge padding and
cramped traffic zone take it back. States restores to variant 8 (both
banner states exist with wired controls, delete confirm is real, empty-chats
guidance framed) but no higher: connected line and delete arm are code+test
proof only (no frame — the demo seed still contains zero chat rows, so the
boundary clip, chat-row anatomy and "Sure?" pill remain unphotographed in
the shipped UI evidence), proper Undo is still absent, and RM-on hero is
unproven. Motion holds at 8: avatar loops are filmed in the window-wide
thinking video (58/60) and every area is tokenned, but hero float,
selection/scroll/banner enters have no live film and RM-static hero is owed
(SB26b remainder). Components falls to 7 solely on SB-C1 chrome anatomy plus
the still-missing delete→Undo (lock: delete "always offers Undo"; confirm
step shipped is the built1 minimum, not the lock).

**Motion inventory — Sidebar (built2):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops every row, running widens eyes | Filmed window-wide 58/60 |
| Floating hero (empty states) | ±4px sequence + shadow scale `.fps(30)` | Code pass; RM static [debt] |
| Row hover/selection | SNAP + hover_fill + press 0.97 | Code pass; live film owed |
| Menu/search enters | `enter_snap` rows, POP menu | Wired; film owed |
| Icon-row cells | hover + press 0.97 SNAP, page switch on press | Live taps hit (log) |
| Banner enter | `enter_rise` + SNAP, both states (`main.rs:4304,4371`) | Offline framed; connected code-only |
| Top chrome drag | header `.window_drag()` only (`main.rs:4604`) | Sidebar/draft top undraggable [SB-C1] |
| Scroll edge | hard clip, `min_h(0)` scroller, no fade | Code correct; no chat rows in frames to prove it |

Motion proof **8/10**: loops filmed and pinning proven live; capped by
unfilmed hero/selection/banner motion and RM-on proof.

### Remaining fixes — Sidebar

1. **SB-C1 [P1][build-fix]** Top chrome per the exact spec above: 32px
   draggable traffic strip + 16px edges + controls at y=48 in the sidebar,
   header-first ordering in the main segment (draft chips below header),
   live-window drag + Draft-mode frame verification. Rule:
   `design/anti-slop.md` safe areas; `design/tokens.md` spacing floor;
   identity §5.1 edge padding.
2. **SB-C2 [P2][build-fix/debt]** Delete completion: deferred-delete Undo
   window after the shipped confirm arm [build-fix]; hover/focus reveal when
   the kit exposes it [debt]. Rule: `design/states.md` Destructive actions
   (prefer undo); `docs/design.md` §3 sidebar (always offers Undo).
3. **SB-C3 [P2][build-fix]** Evidence frames in the shipped binary: real
   chat rows (boundary clip, @tag dot, delete arm → "Sure?" → gone), connected
   banner line, overflow menu open. Rule: identity §5.4 states shown;
   `design/done.md` Craft.
4. **SB-C4 [P2][debt]** SB26b remainder: RM-on static-hero film, live
   scroll/selection/banner films, light-mode + 200%-text frames. Rule:
   `design/motion.md` Reduced motion; `design/done.md` Craft.

---

## Ship verdict per part

- **Messages — FAIL, do not ship at the bar.** The transcript is now the
  locked shape (M-B1–M-B5 verified) and this part is the closest to its
  variant lock; the remaining distance is proof (M-C2 focused/RM frames),
  the dead Mic slot (M-C1), and protocol-bound Worked/time items (M-C3/OQ3).
  No redesign needed — one proof + Mic round returns it to contention.
- **Memory — FAIL at the bar, P0 blockers cleared.** Truthful Undo (B-B1),
  word-only Shared (B-B2) and facts-first order (B-B3) genuinely landed;
  the score sits at the variant ceiling of 8.0 because Identity 7, the
  dark-only Colour cap, and the clamp/hover/RM debts (B-C2–B-C4) bound it.
  Ship-blocking honesty issues are gone; score-blocking debts are not.
- **Settings — FAIL by one point, closest part.** S-B1/S-B2/S-B5 landed and
  Minute/Motion restore with them; the single missing point is States —
  non-text focus rings (S-C1), where the builder's kit-limitation comment is
  contradicted by the composer `focus_ring` APIs in the same build. Apply
  those calls (or prove impossibility) and this part passes at 60/70
  without redesign.
- **Sidebar — FAIL, chrome-blocked.** Banner/Retry, delete arm, empty-chats
  guidance and gap fixes all landed (59/70 on those alone); the
  user-reported top-chrome flaw (SB-C1: cramped traffic zone at 14px edges,
  no sidebar drag strip, draft pills above the header) deducts Components
  and Minute to 57/70 and is a [P1][build-fix] with the exact spec above.
  Land SB-C1 plus one chat-row frame (SB-C3) and this part is back at its
  locked neighbourhood.

Cross-screen gate reminder (`docs/design.md` §7): no part ships with a
global saturated accent or wot colour outside its context; built2 has zero
such violations (the built1 blue-mention violation is fixed). Colour holds
at 8 in all four parts solely because no light-mode frame exists yet —
light + 200% proof remains owed per part before any Colour 9.
