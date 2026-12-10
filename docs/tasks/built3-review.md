# Built3 review — final scoring (Messages / Memory / Settings / Sidebar)

Verdict: **Settings and Sidebar PASS the bar (≥8.5, no category below 7);
Messages and Memory FAIL.** Messages **8.4 (59/70)**, Memory **8.1 (57/70)**,
Settings **8.6 (60/70)**, Sidebar **8.6 (60/70)**. Every built3 fix landed and
is verified in code below: SB-C1 top chrome to the exact millimetre spec,
M-C1 Mic slot removed (no fake control remains on the composer), B-C1
`tick_memory` poll flush, S-C1 focus rings at all five Settings sites, S-C2
disabled pills on real fields, S-C3 General values in TEXT, SB-C2 deferred
chat delete with a real Undo window, SB-C3 seeded chat row now framed.
Settings gains the one States point built2 named as its sole blocker
(59→60). Sidebar gains three (chrome Components/Minute per SB-C1, delete→Undo
Components per SB-C2; 57→60). Messages gains one (States, Mic dishonesty
removed; 58→59) and stays one point short on shipped protocol gaps
(Components/Copy), not proof gaps. Memory gains one (Copy, pending-forget
past-deadline lingering fixed; 56→57) and remains at its structural ceiling
(Identity 7, dark-only Colour 8, clamp/hover debts) — 8.5 was never reachable
for this variant without those debts closing, and they did not close this
round. No score was raised to reach the bar; the two passes are exactly the
parts whose built2 blockers were shipped-behaviour items that this round
shipped.

| Part | Variant | Built2 | Built3 | Δ vs built2 | Categories <7 | Verdict |
|---|---|---|---|---|---|---|
| Messages A | 8.7 PASS locked | 8.3 (58/70) | **8.4 (59/70)** | +0.1 | none | FAIL (1 point short) |
| Memory B | 8.0 | 8.0 (56/70) | **8.1 (57/70)** | +0.1 | none | FAIL (variant ceiling) |
| Settings A | 8.1 | 8.4 (59/70) | **8.6 (60/70)** | +0.2 | none | **PASS** |
| Sidebar | 8.6 PASS locked | 8.1 (57/70) | **8.6 (60/70)** | +0.5 | none | **PASS** |

Cross-screen gate (`docs/design.md` §7): zero standing global-accent
violations in the paths read — no teal/global chrome, no wot colour outside
its context, no coloured name/label text in any changed path. Colour holds
at 8 in all four parts solely because every frame supplied is dark-only; no
light-mode frame exists yet for any part.

Scope read (only these): `docs/design.md`; `docs/tasks/built2-review.md`;
`docs/research/identity-system.md`; `docs/research/animation-audit.md`;
screenshots `docs/built3/{launch,settings,memory}.png`; live log
`docs/built3/live-test.log`; `main.rs` sections (top strip/`window_drag`
config, header/draft assembly order, composer `slot_state`, poll ticks,
deferred chat delete + Undo strip, title suppression); `library.rs`
(`tick_memory`, `pending_forget` flush); `settings_page.rs` (all
`focus_ring` sites, `dropdown_pill_enabled`, General values); Shey
`design/INDEX.md` then `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. No other files read. No edits made (this file only).

Evidence limits (bound every score, same as built2): all three screenshots
are dark-only at wide desktop size — Colour caps at 8 everywhere. No
focused-control, RM-on, Draft-mode, Basics-page, Undo-strip or
short-height frame is in evidence; those states are judged on code + unit
tests + the builder motion logs supplied (settings tap film 107/107,
sidebar video 149/150, memory 59/60, messages 60/60; prior rounds, paths
unchanged except as listed). Live evidence: `live-test.log` shows connect
to wotd 0.1.0 (line 2), library-cell and Settings-row taps all hitting with
memory/skills/mcp/jobs/runs/secrets replies (lines 12–23), script completing
16 steps clean (lines 26–27); no live chat turn, forget expiry, delete
press or window drag is in the log, so those paths are judged on code +
unit tests + frames. Gates as run by the boss (not re-run here,
review-only): cargo test desktop 60 passed, clippy `-D warnings` clean,
fmt clean. Cover-the-logo: passes on Messages (face + name per run) and
Sidebar (roster blobs, seeded chat row, hero); structural partial on
Memory/Settings (header blob / Default-wot only — the Identity 7 cap,
unchanged). Re-colour test (`design/brand.md`): only blobs, floating hero
and the relay divider resist a library recolour; the rest is
library-shaped and scored as such.

Scoring boundary applied this round (boss instruction, stated once so all
four deltas read consistently): a documented §7 debt that is proof-only
(RM films, focused/disabled frames, live-drag film — behaviour present in
code, evidence missing) does not by itself cap a category, per built2's
own Settings precedent (“apply the `focus_ring` calls and this part passes
at 60/70”). A debt that is a shipped, user-visible absence (no Worked meta
on reopened history, no relay time, age-less memory footers, char-budget
clamp at narrow widths, press-toggle instead of hover reveal) still caps
its category at 8. That distinction — not taste — is what separates the
two passes from the two fails below.

## Boss eyeball notes — verified / refuted

- **SB-C1 top chrome — verified exact in code and frame (see Sidebar).**
  `launch.png`: empty strip above the New chat pill, pill below it at the
  16px edge, header first in the main segment, seeded chat row and
  one-line banner + Retry all visible; user row carries no duplicated
  connection sublabel (daemon state lives only in the banner).
- **Memory facts first, focused row fill + actions: verified.**
  `memory.png` first fact row carries the raised fill with Make shared /
  Forget revealed, Shared is a semibold word (no green), core notes below.
- **Settings single title: verified.** Pane title only in `settings.png`;
  General values now render bright TEXT (model/effort/mode/default wot),
  confirming S-C3 in frame.

## Open questions — answered one line each

- **Built2 OQ1 (Memory pending flush idle tick):** CLOSED — `tick_memory`
  now flushes at deadline on the poll tick (`library.rs:244-249`, called
  `main.rs:1714`), unit-tested without interaction (`library.rs:3040ff`).
  Rule: `design/psychology.md` honesty line; `design/states.md` Destructive.
- **Built2 OQ3 (snapshot history lacks `worked_s`):** still open as a
  [debt] — protocol carries no timing, so history correctly omits Worked
  rather than faking it; caps Messages Components/Copy at 8. Rule:
  `design/psychology.md` honesty line; `docs/design.md` §3 finished meta.
- **User flaw SB-C1 (traffic clearance + sidebar drag):** CLOSED as
  specified — arithmetic and assembly order verified line-by-line under
  Sidebar below; remaining live-window drag film is proof debt, not a
  shipped-behaviour gap (same `.window_drag()` API already proven on the
  header). Rule: `design/anti-slop.md` safe areas; `design/tokens.md`
  spacing floor.

---

## Messages A — centred notice (built3)

Page structure (`launch.png`, `main.rs` message_view): draggable header
56px [blob 28] Launch Bot / Running · @launch-bot + `…` → centred date
words → wot reply run (20px face + name once, bubble-free body,
“Worked 14 s” meta) → user pill → second run (“Worked 9 s”, body-colour
@Social Bot mention) → user pill → inline approval card → thinking row
(orbit + “Working · 0s”, live elapsed) → composer pill (field + 36px slot;
Stop square while running, framed). Relay path unchanged in code: centred
hairline — 18px face + name + “messaged you” — hairline, clamped body
below. Draft chips now render below this header, never above it
(`main.rs:4978-4980`).

Credited as built — **M-C1 verified end to end:** `SlotKind` has only
Send/Stop, no Mic state (`slot_state`, `main.rs:1921-1933`, unit-tested
`main.rs:5438-5441`); the slot is armed (role, label, press, focus ring)
only when running or draft non-empty (`main.rs:5077,5099-5106`); an empty
draft renders the same Send arrow dimmed (TEXT3 glyph, `main.rs:5085`)
with raised fill + hairline and nothing else — no role, no press scale,
no hover, no handler (`main.rs:5124-5127`). The dead “Voice input (soon)”
button is gone, not relabelled. Retained from built2: bubble-free runs,
`MENTION = TEXT`, poll-stamped elapsed with honest “Working” fallback,
composer `focus_within_ring(1.5, 2.0, TEXT)` (`main.rs:5159`) + armed-slot
`focus_ring(1.5, 2.0, TEXT)` (`main.rs:5104`), Send in the chat wot’s light
accent with near-black glyph only inside its chat, `tx.animated()` poll
rescue and fps30 pacing. Not credited beyond code: no empty-draft/Send or
focused-composer frame, no RM-on crop, relay time still absent (protocol),
snapshot history still carries no Worked meta (OQ3), relay clamp still a
char budget.

| Category | Variant | Built2 | Built3 | Δ vs built2 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 8 | **8** | 0 (OQ3 Worked cap stands) |
| Minute detail | 8 | 8 | **8** | 0 (relay clamp debt) |
| States | 9 | 8 | **9** | +1 (M-C1 dead control removed) |
| Motion proof | 9 | 9 | **9** | 0 (60/60 log; films retained) |
| Copy | 9 | 8 | **8** | 0 (relay time / Worked absent) |

**Overall 8.4 — FAIL by one point** (59/70; bar 60/70, floor met). States
rises to variant 9 on shipped behaviour: every composer state now either
responds or is honestly disabled with no role — the dead-control cap is
removed, and the remaining States gaps (focused/Send/RM frames) are
proof-only §7 debts under the boundary stated above. Components and Copy
stay at 8 for shipped reasons, not proof reasons: the run-closing “Worked”
meta exists only for turns completed while the app is open (demo-seeded in
frames), so reopened history silently loses a locked anatomy element, and
the relay divider still has no time word. Minute stays at 8 on the
char-budget relay clamp stand-in. Colour stays at the dark-only 8.

**Motion inventory — Messages (built3):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation 1.4s + scale pulse, both `.fps(30)` | Filmed 60/60 (log supplied) |
| Streaming caret | opacity loop `.fps(30)` | Paced; code only |
| Composer slot morph | keyed Send/Stop, MORPH scale/opacity (`main.rs:5093-5098`); empty Send static-disabled by design | Code + unit test; empty state unframed [debt] |
| Message/relay enter | `enter_rise` + `enter_in_instant`, stagger + poll `tx.animated()` rescue | Live-mount fix retained |
| Empty hero float | ±4px sequence 2.4s + shadow scale `.fps(30)` | Code only; no frame |
| Reduce Motion | Rune classes; no RM-on crop/film | [debt] proof-only → not capped under §7 boundary |

Motion proof **9/10** retained: signature motions filmed within budgets,
every loop paced, elapsed text live, slot morph now honest in all three
reachable states (empty-disabled / armed Send / Stop).

### Remaining fixes — Messages

1. **M-D1 [P1][debt]** OQ3 protocol items: run durations + event timestamps
   so snapshot history carries “Worked N s” and the relay divider carries
   its time word. This is the one point Messages is short. Rule: identity
   Signature C (time muted); `docs/design.md` §3 finished meta (“from the
   real run event”); `design/psychology.md` honesty line (omit, never fake
   — current behaviour correct, anatomy incomplete).
2. **M-D2 [P2][debt]** Measured 3-line relay clamp against real width,
   replacing the char budget, at all widths incl. 200% text. Rule:
   `design/done.md` Craft (all widths); `docs/design.md` §3 relay notice.
3. **M-D3 [P2][debt]** Proof set in the shipped binary: empty-draft
   disabled Send, armed Send in the chat wot’s accent, focused composer
   ring, RM-on static thinking. Rule: `design/tokens.md` visible focus;
   `design/motion.md` Reduced motion; `docs/design.md` §7 cross-screen
   proof.
4. **M-D4 [P2][build-fix]** Lock text: `docs/design.md` §3 composer line
   still specifies a Mic→Send→Stop cycle; the shipped Send/Stop-only slot
   (M-C1) is the correct reading — update the lock so the next builder
   does not resurrect the dead Mic. Rule: `design/taste.md` consistency
   doc (the lock is the doc).

---

## Memory B — compact hairline rows (built3)

Page structure (`memory.png`, `library.rs memory_view`): empty shell
header (drag strip, no title) → pane header [owner blob 28] “Memory” /
“Launch Bot · private unless marked shared” + search pill + Dream now →
status/stats meta → segmented filter (All facts selected, neutral matched
pill) → fact rows (kind chip · labelled stars · #id · Shared word · #tags;
body clamped; footer left, actions right on the revealed first row) →
“Core notes” → USER.md editor card (word-only Shared) below the facts.

Credited as built — **B-C1 verified end to end:** `pub fn tick_memory`
(`library.rs:244-249`) returns before any clock read when nothing is
pending and otherwise delegates to the expiry flush (real `forget_memory`
op per expired entry, row removed locally, requeue on send failure,
`library.rs:190-233`); `main.rs` calls it on every poll drain cycle before
the view (`main.rs:1709-1714`), so a pending forget now resolves at its 5s
deadline while the user sits idle instead of lingering as “Forgotten +
Undo” past the window (OQ1 closed). Unit-tested without interaction
(`library.rs:3040-3072`: unexpired stays pending, expired flushes, empty
is a no-op). Retained from built2: truthful pending Undo (no op sent
during the window, Undo-before-deadline can never flush, past-deadline
Undo flushes for real, list replies never resurrect pending rows),
word-only Shared, facts-first order, real search focus ring from
`TextEdit.focused`, ≥13px floor, single page title. Not credited: B12
true hover/focus-within reveal (press-toggle stand-in retained, honestly
commented — the framed first row is the press-revealed state), B17b
measured clamp (char-budget stand-in retained), age-less footers
(“dreamed” / “learned in a chat”, no time — protocol carries no
timestamp), focused-search/RM/light frames absent.

| Category | Variant | Built2 | Built3 | Δ vs built2 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 (structural variant ceiling) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 8 | 8 | **8** | 0 (clamp debt stands) |
| States | 8 | 8 | **8** | 0 (hover stand-in is a shipped gap) |
| Motion proof | 8 | 8 | **8** | 0 (59/60 log; reveal/enter/RM unfilmed) |
| Copy | 8 | 8 | **9** | +1 (B-C1 past-deadline lingering fixed) |

**Overall 8.1 — FAIL** (57/70; bar 60/70, floor met). Copy rises one point
on shipped behaviour: the row no longer displays “Forgotten + Undo” past
its real deadline while idle — the undo window is now true in the UI at
all times, per OQ1’s rule. It does not rise further because footers still
carry no learned-age (protocol) and the during-window “Forgotten” label
is anticipatory by locked design. States stays at variant 8 because its
cap is partly shipped, not proof-only: share/Forget reveal on press-toggle
instead of the locked hover/focus-within reveal, so the interaction itself
differs from spec (honest stand-in, kit-bound). Identity 7 and Colour 8
are structural/evidence ceilings unchanged this round; even with every
other category at variant level this part totals 56–57, so the bar was
unreachable without B12/B17b/protocol closing — exactly as built2
predicted. This round’s tick flush is nonetheless a genuine P1 honesty
repair, now closed.

**Motion inventory — Memory (built3):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | `enter_snap` + idx*0.03, REFLOW | Code only; 59/60 log supplied, enter uncredited beyond segment film |
| Filter selection | matched-pill segmented slides | Tap film credited (retained) |
| Reveal share/Forget | press toggle (conditional render), not hover SNAP opacity | [debt] B12 kit limit |
| Show all/less + Undo | REFLOW height; Undo cancels pending; 5s expiry now poll-driven | Shipped; motion unfilmed |
| Skeleton pulse | real-shape rows, opacity `.fps(30)` | Code only |
| Empty bot float | centred hero, ±4px sequence | Code only; no frame |
| Search focus | TEXT border from `TextEdit.focused` | Real ring; unframed [debt] |

Motion proof **8/10** retained: segment slide filmed and tokens correct;
capped by the unshipped hover-reveal motion, unfilmed enters, RM proof.

### Remaining fixes — Memory

1. **B-D1 [P1][debt]** B12 true group hover/focus-within reveal for
   share/Forget (150ms SNAP opacity; Show all/less + Undo pinned) when the
   kit exposes a hover signal; press-toggle remains the honest stand-in
   until then. Rule: `docs/design.md` §3 Memory rows; `design/motion.md`
   (motion from motifs, not stand-ins).
2. **B-D2 [P2][debt]** B17b measured 3-line clamp against real row width
   at all widths incl. <800px and 200% text; footer learned-age needs
   protocol timestamps. Rule: `design/done.md` Craft (all widths, 200%
   text); `docs/design.md` §3 footer meta (“learned 2 d ago”).
3. **B-D3 [P2][debt]** Proof set: focused-search frame, RM-on film, one
   light-mode frame (lifts the Colour 8 cap), skeleton/empty frames in the
   shipped binary. Rule: `design/tokens.md` visible focus + contrast
   checked with a tool; `design/motion.md` Reduced motion.

---

## Settings A — rail + grouped segmented (built3)

Page structure (`settings.png`, `settings_page.rs view`): empty shell
header (drag strip, no title) → 200px rail (General selected neutral
raised pill; Basics/Learning/Guard/Compaction/Embeddings, drawn 16px
icons) → hairline → pane: 24px “Settings” + × + settings.json path →
General group (read-only defaults summary: model/effort/approval/default
wot values now in brightest TEXT) → Global prompt group (Edit) → pinned
footer (status left, Revert + Save right in the fixed slot, truly disabled
while clean). No second shell title anywhere.

Credited as built — **S-C1 verified at all five sites:**
`focus_ring(1.5, 2.0, c(TEXT))` on the dropdown pill (enabled only,
`settings_page.rs:805-815`), menu options (`:840`), segmented options
(`:950`), switches (`:991`) and rail rows (`:1234`) — the exact call proven
on the composer slot; the contradicted kit-limitation comment is replaced
by the correct account (`settings_page.rs:1364-1369`). Keyboard focus is
now visible on every non-text Settings control. **S-C2 verified:**
`dropdown_pill_enabled(option_count, saving)` (`:752-754`,
unit-tested `:2406-2409`) gates the Default wot pill on loaded wots
(`:1556`) and the Default model pill on in-flight saves (`:1510`); disabled
pills render plain — TEXT3 value, BORDER3 chevron, no role/press/focus
ring (`:789-815`). **S-C3 verified:** General summary values render in TEXT
(`:1851`), matching the same values in Basics pills, framed bright in
`settings.png`. Retained from built2: single title, truly-disabled clean
footer (no role/press/hover/handler, fixed 104px slot), disjoint
`rail_groups` (General read-only summary, Basics alone editable), S23 real
comma-grouped tokens field, promoted switch tokens, closed-by-default
popovers. Not credited beyond code: no focused-control or disabled-pill
frame (Basics transient states unphotographed), no group-enter/RM film,
no light-mode frame.

| Category | Variant | Built2 | Built3 | Δ vs built2 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 (structural) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 9 | 9 | **9** | 0 (S-C3 solidifies; no new point) |
| States | 8 | 8 | **9** | +1 (S-C1 focus rings landed; S-C2 exercised) |
| Motion proof | 9 | 9 | **9** | 0 (107/107 tap film retained) |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.6 — PASS** (60/70; bar met exactly, floor met). This is the
one-point blocker built2 named, removed in code at every site: States
rises 8→9 because the shipped behaviour changed (focus is now visible on
pills, segments, switches, rail and menu options — not merely photographed
better), and S-C2’s previously unexercised component now runs on two real
fields with tested gating. S-C3 closes the last consistency defect (same
data, same prominence across destinations) without moving a category
already at 9. Identity 7 / Colour 8 caps are structural/dark-only as
before and do not block the bar. No redesign needed; remaining items are
proof debts only.

**Motion inventory — Settings (built3):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Switch slide | MORPH track + absolute-x thumb on promoted token, now with focus ring | Tap film 107/107 credited (retained) |
| Segment/rail selection | SNAP + press 0.97, now with focus rings | Code pass; segment film credited |
| Dropdown open | floating menu + chevron SNAP rotate; disabled pills inert | Code pass; open/disabled unframed [debt] |
| Save cycle | Saving… opacity `.fps(30)` at fixed 104px slot | Tap film credited (retained) |
| Tokens invalid | shake on blur/save only, RM crossfade claimed | Trigger correct (S23, retained) |
| Group enter / RM | `enter_snap` rows; no RM-on film in evidence | [debt] proof-only |

Motion proof **9/10** retained: signature motions filmed, tokens correct,
focus now joins the state set in code.

### Remaining fixes — Settings

1. **S-D1 [P2][debt]** Proof set: focused pill/segment/switch/rail frame,
   disabled-pill frame (capture the transient no-wots / mid-save states),
   group-enter and RM-on films, one light-mode frame at wide + ~800px.
   Rule: `docs/design.md` §5 Settings states; `design/tokens.md` visible
   focus on every control; `design/motion.md` Reduced motion;
   `design/done.md` Craft.

---

## Sidebar — current-fixed shell + main chrome (built3)

Page structure (all frames, `main.rs` view): fixed top (32px draggable
traffic strip → “+ New chat” inverse pill at y48 | search circle) →
scrolling middle (`min_h(0)`, hard clip): “Wots” + New wot, bot rows (28px
faces, neutral selected fill, own-accent running dots), “Chats” + seeded
chat row (wot dot · one-line ellipsis title · `@wot` tag) → pinned footer
(hairline · 5-cell Library icon row · daemon banner one line + Retry ·
Settings row · user row, connection state stated once). Right pane:
draggable h56 header first (face/name/status + `…`), draft chips below it
in Draft mode — never above it.

Credited as built — **SB-C1 verified to the millimetre.** Sidebar segment:
`pt(8)` + `px(16)` (`main.rs:4094-4095`), `traffic-space` `h(32)` +
`w_full()` + `.window_drag()` (`main.rs:4102`), `sidebar-top` (`mt(8)`,
`main.rs:4110`) → empty draggable strip y8–40, New chat/search (h36) top
at **y48**, 16px edges, ≥24px clear below the traffic cluster at the
retained `(18.0, 16.0)` (`main.rs:5242`, `drag_regions: true` `:5243`).
Main segment: h56 header with `.window_drag()` (`main.rs:4737-4744`)
appended **before** draft chips (`main.rs:4978-4980`), chips `mt(8)` /
`px(24)` aligned under the header (`main.rs:4762-4767`) — the exact
header-first ordering the spec required, replacing the built2
chips-above-header assembly. `launch.png` confirms visually: clear strip,
pill below it, header first. Exactly two `.window_drag()` call sites now
exist (strip + header), giving a continuous full-width drag band.
**SB-C2 verified end to end:** arm → “Sure?” → second press parks a
pending delete with a 5s deadline and sends **no daemon op**
(`main.rs:2116-2139`); selection moves off the hidden row (`:2136-2138`);
the row is replaced in place by a “Chat deleted” Undo strip
(`main.rs:4242-4290`, `enter_snap`, labelled Undo pill); Undo drops the
pending entry locally, row reappears, no op sent (`main.rs:2145-2147`);
the poll tick flushes expired entries to the real `delete_chat` op +
local removal (`main.rs:1715-1717,2154-2179`); unit-tested
(`main.rs:5534-5590`). This is the locked “always offers Undo” completing
the built1 confirm arm. **SB-C3 verified in part:** the seeded demo chat
row now renders in every frame (dot in that chat’s wot colour, title
ellipsis, `@launch-bot` tag) — chat-row anatomy is finally photographed in
the shipped UI. Retained from built2: banner + wired Retry (one line,
13px, framed), connected line from the Hello version with user-row dedupe
(framed: banner only), 13px Library labels with live taps hitting all five
cells + Settings row (`live-test.log` lines 12–23), three-zone pinning at
800px tall, header `…`-only with wired overflow menu. Not credited beyond
code: no live-window drag film, no Sure?/Undo-strip frame, no connected
banner frame, no short-height boundary-clip frame, no RM-on hero film —
all proof debts (§7), behaviour present in code.

| Category | Variant | Built2 | Built3 | Δ vs built2 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 8 | 7 | **9** | +2 (SB-C1 chrome + SB-C2 Undo) |
| Minute detail | 9 | 8 | **9** | +1 (SB-C1 16px edges / y48) |
| States | 8 | 8 | **8** | 0 (frames for arm/Undo/connected still owed) |
| Motion proof | 9 | 8 | **8** | 0 (149/150 log; hero/selection/RM films owed) |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.6 — PASS** (60/70; bar met exactly, floor met). The
user-reported chrome flaw is closed to spec — Components restores past
built2’s deduction on both grounds built2 named (chrome anatomy and
missing delete→Undo), Minute restores on the 16px edge / y48 clearance,
and the seeded chat row closes the evidence hole that kept chat-row
anatomy unphotographed in built2. States holds at 8 (not raised): the
Undo window and both banner states are shipped and tested, but the
Sure? pill, Undo strip, connected line and boundary clip still have no
frame, so the category’s proof cap stands even as its shipped gaps
close. Motion holds at 8 for the same reason (hero float, selection,
banner enters and RM-static hero filmed nowhere yet). Identity/Colour/
Copy at variant level, zero §1 violations in the shell paths read.

**Motion inventory — Sidebar (built3):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops every row; running widens eyes | Filmed window-wide (58/60 built2; 149/150 sidebar log supplied) |
| Floating hero (empty states) | ±4px sequence + shadow scale `.fps(30)` | Code pass; RM static [debt] |
| Row hover/selection | SNAP + hover_fill + press 0.97 | Code pass; live film owed |
| Menu/search enters | `enter_snap` rows, POP menu | Wired; film owed |
| Icon-row cells | hover + press 0.97 SNAP, page switch on press | Live taps hit (log lines 12–23) |
| Banner enter | `enter_rise` + SNAP, both states | Offline framed; connected code-only |
| Top chrome drag | strip + header `.window_drag()` (`main.rs:4102,4744`), `drag_regions: true` | Placement verified in code + frame; live drag film [debt] |
| Scroll edge | hard clip, `min_h(0)` scroller, no fade; seeded chat row now framed | Row framed; short-height clip unframed [debt] |
| Delete → Undo strip | `enter_snap` strip (`main.rs:4253`), SNAP pill | Shipped + tested; unframed [debt] |

Motion proof **8/10** retained: loops filmed and pinning proven live;
capped by unfilmed hero/selection/banner/Undo motion and RM proof.

### Remaining fixes — Sidebar

1. **SB-D1 [P2][debt]** Proof set: live-window drag film/frame (sidebar
   strip + header gaps, Draft mode with chips below header), Sure? pill +
   Undo strip frames, connected banner frame, short-height (~800px)
   boundary-clip frame with the seeded row, overflow-menu-open frame.
   Rule: identity §5.4 states shown; `design/done.md` Craft;
   `docs/design.md` §7 SB26b/SB29/SB30 live proof.
2. **SB-D2 [P2][debt]** Kit limits: true hover/focus reveal for the chat
   delete ×, RM-on static-hero film, live scroll/selection/banner films,
   height query so full labelled Library rows return at ≥1100px, light-mode
   + 200%-text frames. Rule: `design/motion.md` Reduced motion;
   `design/done.md` Craft (all widths/modes); `design/states.md`
   Destructive (reveal without weakening the Undo just shipped).

---

## Ship verdict per part

- **Messages — FAIL at the bar, one point short, no redesign needed.**
  The transcript is the locked shape and the last shipped dishonesty (the
  dead Mic slot, M-C1) is genuinely gone — States restores to 9. The
  remaining point is protocol-bound shipped completeness: reopened
  history lacks the Worked closing meta and relays lack their time word
  (M-D1), plus the relay clamp stand-in (M-D2). Ship-blocking dishonesty:
  none. Score-blocking protocol debts: two categories at 8. A protocol
  round carrying timestamps/durations returns this part to its locked
  8.7 neighbourhood; proof frames (M-D3) should ride along.
- **Memory — FAIL at the bar, P0/P1 honesty repairs closed.**
  Truthful pending Undo with a now-real 5s window at idle (B-C1/OQ1),
  word-only Shared, facts-first order, revealed-row anatomy framed.
  The score sits two points above its 8.0 variant floor and three below
  the bar because Identity 7 is structural to the B variant and the
  hover/clamp/age debts (B-D1/B-D2) are shipped stand-ins, not proof gaps.
  Accept B as the ceiling or redesign the variant — no amount of proof
  framing lifts this part over 8.5.
- **Settings — PASS, ship at the bar.** S-C1/S-C2/S-C3 all landed in code
  (focus rings at five sites, disabled pills on real fields, General
  values unified), giving exactly the 60/70 built2 predicted when the
  calls landed. Remaining items are proof debts only (S-D1 frames/films,
  light mode). No code change required to hold the pass.
- **Sidebar — PASS, ship at the bar.** SB-C1 closed to the exact spec
  (32px draggable strip, 16px edges, controls y48, header-first),
  SB-C2 shipped the locked delete→Undo window, SB-C3 framed the chat row.
  Remaining items are proof/kit debts only (SB-D1/SB-D2). The
  user-reported top-chrome flaw does not recur in code or frame.

Cross-screen gate reminder (`docs/design.md` §7): no part ships with a
global saturated accent or wot colour outside its context; built3 has
zero such violations in the paths read. Colour holds at 8 in all four
parts solely because no light-mode frame exists yet — light + 200%
proof remains owed per part before any Colour 9, and is the common
thread in M-D3/B-D3/S-D1/SB-D2. As a whole app the bar is **not** met
(Messages 59/70, Memory 57/70); per part, Settings and Sidebar are
cleared to ship, Messages awaits one protocol round, Memory awaits a
variant decision.
