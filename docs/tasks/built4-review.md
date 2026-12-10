# Built4 review — final scoring (Messages / Memory / Settings / Sidebar)

Verdict: **Messages, Memory and Settings PASS the bar (≥8.5, no category
below 7); Sidebar FAILS by one point on the user-reported bottom profile-row
alignment flaw only.** Messages **8.7 (61/70)**, Memory **8.6 (60/70)**,
Settings **8.6 (60/70)**, Sidebar **8.4 (59/70)**. Every built3 blocker that
was a shipped-behaviour gap landed this round and is verified in code below:
protocol `Message.ts_ms` with timed snapshot assembly (snapshot "Worked N s"
and relay time now real, omitted when unknown), measured-width relay and
Memory clamps, kit `hover_group`+`group_opacity` Memory reveal, and the
retained SB-C1 chrome / Send-Stop slot / poll ticks. Memory reaches the bar
exactly: its three built3 shipped caps (char-budget clamp, press-toggle
reveal, unshipped reveal motion) all closed as behaviour, leaving only the
structural Identity 7 and the dark-only Colour 8. Sidebar **holds its
built3 pass in every category except Minute detail**: wot rows are correct
(see correction below), but the bottom profile row's block sits right of
the reference edge the rows above it share — Minute 9→8, total 59/70.
No score was raised to reach the bar; Memory's pass is exactly the point
built3 said was unreachable "without B12/B17b/protocol closing" — they did.

| Part | Variant | Built3 | Built4 | Δ vs built3 | Categories <7 | Verdict |
|---|---|---|---|---|---|---|
| Messages A | 8.7 PASS locked | 8.4 (59/70) | **8.7 (61/70)** | +0.3 | none | **PASS** |
| Memory B | 8.0 | 8.1 (57/70) | **8.6 (60/70)** | +0.5 | none | **PASS** |
| Settings A | 8.1 | 8.6 (60/70) | **8.6 (60/70)** | 0 | none | **PASS** |
| Sidebar | 8.6 PASS locked | 8.6 (60/70) | **8.4 (59/70)** | −0.1 | none | FAIL (profile row, SB-D3) |

Cross-screen gate (`docs/design.md` §7): zero standing global-accent
violations in the paths read — no teal/global chrome, no wot colour outside
its context, no coloured name/label text in any changed path. Colour holds
at 8 in all four parts solely because every frame supplied is dark-only;
no light-mode frame exists yet for any part.

Scope read (only these): `docs/design.md`; `docs/tasks/built3-review.md`;
`docs/tasks/built2-review.md` (fix IDs); `docs/research/identity-system.md`;
`docs/research/animation-audit.md`; screenshots
`docs/built4/{launch,thinking,settings,memory}.png`; live log
`docs/built4/live-test.log`; `crates/protocol/src/event.rs` (`Message.ts_ms`);
`crates/core/src/store.rs` + `state.rs` (`events_since_timed`,
`fold_numbered_timed`); `main.rs` (snapshot Worked assembly, live relay,
relay time/measured clamp, top strip + header `window_drag`, composer
`slot_state`/Send-Stop, poll ticks, sidebar layout per the priority
addition and its correction); `library.rs` (`hover_group` reveal,
`row_widths` measured clamp, `fact_updated_label`, `tick_memory`);
`settings_page.rs` (all `focus_ring` sites, `dropdown_pill_enabled`);
Shey `design/INDEX.md` then `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. No other files read. No edits made (this file
only). Sidebar pixel edges were measured on `launch.png` (2560×1600, 2×:
52 image px = 26 logical px) with an ffmpeg crop scan — same file, no new
evidence source.

Evidence limits (bound every score, same as built2/built3): all four
screenshots are dark-only at wide desktop size — Colour caps at 8
everywhere. No relay divider with a time word, no hover-revealed Memory
row (the framed row is the press-revealed fallback state), no focused
control, no RM-on, no disabled-pill, and no short-height frame is in
evidence; those are judged on code + unit tests + prior tap films (paths
unchanged except as listed). Live evidence: `live-test.log` shows connect
to wotd 0.1.0 (line 2), library-cell and Settings-row taps all hitting with
memory/skills/mcp/jobs/runs/secrets replies (lines 12–23), script
completing 16 steps clean (lines 24–25); no live chat turn, relay arrival,
forget expiry or window drag is in the log. Gates as run by the boss (not
re-run here, review-only): desktop tests 64 passed, protocol 48 + core 198
passed, clippy `-D warnings` clean, fmt clean. Cover-the-logo: passes on
Messages and Sidebar; structural partial on Memory/Settings (Identity 7
cap, unchanged). Re-colour test (`design/brand.md`): only blobs, floating
hero and the relay divider resist a library recolour; the rest is
library-shaped and scored as such.

Scoring boundary applied (unchanged from built3, restated once): a
documented §7 debt that is proof-only (RM films, focused/disabled frames,
live-drag film — behaviour present in code, evidence missing) does not by
itself cap a category. A debt that is a shipped, user-visible absence
still caps its category at 8 — this round that leaves exactly one such
cap standing in Messages Copy (live relay time, OQ3). Kit/protocol debts
with honest shipped stand-ins (UTC relay time, width-derived clamp
heuristics, invisible-but-hit-testable reveal actions) are tagged [debt]
below and do not alone fail a part where the shipped behaviour is
truthful: no fake controls, no fake times anywhere in the paths read.

## Boss eyeball notes — verified / refuted

- **Launch top strip, bubble-free runs, Worked meta, banner + Retry,
  seeded chat row: verified.** `launch.png`/`thinking.png`: empty strip
  above the pill, controls below it, header first, runs bubble-free with
  "Worked 14 s"/"Worked 9 s", Stop square in the composer slot while
  running, one-line banner with wired Retry, seeded chat row present.
- **Memory footer ages, facts first, focused row actions: verified.**
  `memory.png` footers read "updated 2 d ago" / "5 h ago" / "1 w ago";
  first fact row carries the revealed actions (Make shared / Forget) over
  the raised fill; Shared is a semibold word, no green.
- **Settings single title, General TEXT values, clean disabled footer:
  verified** in `settings.png` and code (below).
- **User-reported sidebar flaw (priority addition, as corrected by the
  user): wot rows REFUTED as misaligned — they are the correct reference.
  The bottom profile row is the misaligned element.** Full chains, pixel
  verification, scoring and the exact fix are under Sidebar (SB-D3). The
  previous follow-up's wot-row claim is withdrawn in full: no wot-row,
  chat-row or Library-row change is scored or specified.

## Open questions — answered one line each

- **OQ1 (relay time UTC vs local; jobs `fmt_ms` precedent):** Accept as
  [debt], do not block ship — UTC `HH:MM` honestly derived from the real
  ts and consistent with the jobs page is truthful, but convert relay +
  jobs to the local offset together in one follow-up so the two never
  diverge. Rule: `design/taste.md` consistency doc; `design/psychology.md`
  honesty line (never fake — current code omits on ts ≤ 0).
- **OQ2 (`group_opacity(0)` actions hit-testable while invisible):**
  Accept shipped behaviour as [debt], do not block ship — pointer hover
  and keyboard focus light the group before any press, touch keeps the
  press-toggle fallback, and Forget is protected by the real Undo window;
  gate hit-testing on opacity when the kit allows it (B-D4). Rule:
  `design/states.md` Destructive (prefer undo); `design/tokens.md` states
  on every control.
- **OQ3 (live relay omits time until snapshot reload; Delta has no ts):**
  Accept as [debt], do not block ship — omitting is honest (never stamp
  arrival time as event time) and reload stamps the real ts, but this
  shipped absence is why Messages Copy stays capped at 8 (M-D5). Rule:
  `design/psychology.md` honesty line; identity Signature C (time word).

---

## Messages A — centred notice (built4)

Page structure (`launch.png`/`thinking.png`, `main.rs` message_view):
draggable header 56px [blob 28] Launch Bot / Running · @launch-bot + `…`
→ centred date words → wot reply run (20px face + name once, bubble-free
body, "Worked 14 s" meta) → user pill → second run ("Worked 9 s",
body-colour @Social Bot mention) → user pill → inline approval card
(launch only) → thinking row (orbit + "Working · 0s", live elapsed) →
composer pill (field + 36px slot; Stop square while running, framed).
Relay path in code: centred hairline — 18px face + name + "messaged you"
+ muted time when ts known — hairline, measured-clamped body below with
Show relay. Draft chips render below the header (SB-C1, retained).

Credited as built — **M-D1 verified end to end (the built3 one-point
blocker):** protocol `Message.ts_ms` (`event.rs:340-348`, `#[serde(default)]`
0 so old snapshots parse, round-trip tested `:591-604`); store snapshot
assembly reads timed events (`store.rs:498-520`, `snapshot()` `:543-550`);
`fold_numbered_timed` (`state.rs:64-222`) stamps a user message with its
event ts, a completed turn's last assistant message with the
turn-completed ts (`:141-152`), merges same-turn deltas carrying the last
delta ts meanwhile, and clears unfinished turns back to 0 (`:213-220`) so
no finished meta can render for unfinished work. Client snapshot assembly
derives Worked from turn-start ts to assistant ts, floored at 1s, omitted
when either ts is missing/unordered (`main.rs:1151-1169, 2304-2309`), and
parses relay senders from snapshot user messages carrying their ts
(`user_item` `:2269-2286`; test `main.rs:5528-5579`: relay ts carried,
Worked 14 s derived, no-start turn omits). Relay time word is `HH:MM`
from that ts, muted on the divider, absent when ts ≤ 0
(`relay_time_label` `:2291-2297`, rendered `:3393-3403`) — OQ1/OQ3 above.
**M-D2 verified:** relay clamp budgets against the body's measured
laid-out width via `on_layout_tx` into `relay_widths` (`:3353-3359,
3447-3456`), 600px token fallback before the first report
(`RELAY_BODY_W` `:79`), adaptive below it (test `:5621-5642`); it remains
a width-derived char heuristic (8.8px/char), honestly improved, with
Show relay always reachable. Retained from built3: Send/Stop-only slot
(`slot_state` `:1957-1964`; armed only when running/draft non-empty,
empty draft = disabled Send with no role/press/handler `:5166-5225`),
`design.md` §3 lock updated to Send/Stop-only (`docs/design.md:43`),
composer/slot `focus_ring(1.5, 2.0, TEXT)`, live Worked from
`turn_completed`, `tx.animated()` poll rescue, fps30 pacing, poll ticks
`tick_memory` + chat-delete flush (`main.rs:1745-1748`). Not credited
beyond code: no relay divider is framed in built4 (time/clamp are
code+test evidence), live-arriving relays omit the time word until
reload (OQ3, caps Copy), UTC not local (OQ1), `design.md` §5 still says
"Mic, Send, and Stop" (`docs/design.md:67`) — stale lock text, behaviour
correct (M-D8).

| Category | Variant | Built3 | Built4 | Δ vs built3 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 8 | **9** | +1 (M-D1 snapshot Worked landed) |
| Minute detail | 8 | 8 | **9** | +1 (M-D2 measured relay clamp) |
| States | 9 | 9 | **9** | 0 |
| Motion proof | 9 | 9 | **9** | 0 (60/60 log retained) |
| Copy | 9 | 8 | **8** | 0 (OQ3 live relay time caps) |

**Overall 8.7 — PASS** (61/70; bar met, floor met). Components restores
to variant: the run-closing Worked meta now exists at every arrival path
(live completion and timed snapshot), omitted honestly only where the
data does not exist, and the relay divider carries its time word whenever
the ts is known. Minute restores: the relay clamp is measured-width
derived at real widths instead of a fixed char budget. Copy stays at 8
for one shipped reason only — a relay arriving live shows no time word
until a snapshot reload (OQ3); it is omitted, never faked, and the
snapshot path (the durable history path) is complete. States/Motion hold
at variant on code + prior films; their remaining gaps are proof-only
(M-D7).

**Motion inventory — Messages (built4):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation 1.4s + scale pulse, both `.fps(30)` | Filmed 60/60 (log retained) |
| Streaming caret | opacity loop `.fps(30)` | Paced; code only |
| Composer slot morph | keyed Send/Stop, MORPH (`main.rs:5185-5198`); empty Send static-disabled by design | Code + unit test; empty state unframed [debt] |
| Message/relay enter | `enter_rise` + `enter_in_instant`, stagger + poll `tx.animated()` rescue | Live-mount fix retained |
| Relay expand/clamp | REFLOW on the body column (`main.rs:3409`) | Code pass; unfilmed [debt] |
| Empty hero float | ±4px sequence 2.4s + shadow scale `.fps(30)` | Code only; no frame |
| Reduce Motion | Rune classes; no RM-on crop/film | [debt] proof-only → not capped under §7 boundary |

Motion proof **9/10** retained: signature motions filmed within budgets,
every loop paced, elapsed/Worked text live and now durable in history.

### Remaining fixes — Messages

1. **M-D5 [P2][debt]** OQ3: carry the event ts on the live delta (or
   stamp it at fold from the store) so a live-arriving relay shows its
   time word immediately, not only after reload. Caps Copy at 8 until
   then. Rule: identity Signature C (time muted); `design/psychology.md`
   honesty line (omit now — correct, incomplete).
2. **M-D6 [P2][debt]** OQ1: convert relay time (and the jobs page
   `fmt_ms` it mirrors) from UTC to the local offset in one change;
   until then the word is consistent-but-UTC. Rule: `design/taste.md`
   consistency doc; identity §5.2 one locale/format per screen family.
3. **M-D7 [P2][debt]** Proof set in the shipped binary: relay divider
   with time word framed from a snapshot, relay clamp at narrow width
   and 200% text (under/over-clamp check on the 8.8px heuristic),
   empty-draft disabled Send, focused composer ring, RM-on static
   thinking. Rule: `design/tokens.md` visible focus; `design/motion.md`
   Reduced motion; `design/done.md` Craft (every state shown, all widths).
4. **M-D8 [P2][build-fix]** Lock text only: `docs/design.md` §5 composer
   line still lists a Mic state and §3 still calls slot derivation
   "M13 build debt" — update both to the shipped Send/Stop-only reading
   so the next builder does not resurrect the dead Mic. Rule:
   `design/taste.md` consistency doc (the lock is the doc).

---

## Memory B — compact hairline rows (built4)

Page structure (`memory.png`, `library.rs memory_view`): empty shell
header (drag strip, no title) → pane header [owner blob 28] "Memory" /
"Launch Bot · private unless marked shared" + search pill + Dream now →
status/stats meta → segmented filter (All facts selected, neutral matched
pill) → fact rows (kind chip · labelled stars · #id · Shared word ·
#tags; body clamped; footer left "recalled ×N · dreamed/learned · updated
2 d ago", actions right on the revealed first row) → "Core notes" →
USER.md editor card (word-only Shared) below the facts.

Credited as built — **B-D1/B12 verified in code:** the fact row is a kit
hover group (`hover_group()` on `fact/{id}`, `library.rs:1623`); share/
Forget render inside `mem_reveal_fade` as `group_opacity(0.0, 1.0)` +
`group_motion` on a 150ms tween (`:1173-1184`), lit by pointer-over or
focus landing inside the row (`:has(:focus-visible)` per the kit
contract in the code comment `:1157-1164`); the press-toggle tap fallback
is retained (press-revealed row renders actions at full opacity, framed
in `memory.png`); Show all/less (`:1585-1598`) and Undo (pending branch)
are never faded — pinned in both states. **B-D2/B17b verified:**
`on_layout_tx` reports each row's laid-out width into `row_widths`
(`:1627-1636`, unchanged widths live-only); the clamp budgets against the
measured width, falling back before the first report to the tier
`min(980−48, 800−48) = 752px` (`memory_clamp_width` `:917-924`,
budget `:907-909`, caller `:1346-1347`); long tokens chunk into 28-char
spans so they hard-break inside the row (`mem_wrap_text` `:939-943`).
Still a measured-width char heuristic (0.55 × 14px, `font_px` fixed at
14.0 at the call site) — ship-truthful (Show all always offered when
clamped) and tagged B-D6. **Footer age verified:** `fact_updated_label`
(`:851-868`) renders just-now/Nm/Nh/Nd/Nw from `updated_at_ms`, omitted
when ≤ 0 (never faked; thresholds unit-tested `:3206-3256`), appended in
the footer meta order (`:1495-1497`) and framed ("updated 2 d/5 h/1 w
ago"). Retained from built3: `tick_memory` poll flush (`:252-257`, called
`main.rs:1745`), truthful pending Undo (no op in the window, past-deadline
press flushes for real), word-only Shared, facts-first order, real search
focus ring from `TextEdit.focused`, ≥13px floor, single page title. Not
credited beyond code: hover reveal itself is unframed/unfilmed (framed
row is the press state), OQ2 hit-testing (B-D4), focused-search/RM/light
frames absent.

| Category | Variant | Built3 | Built4 | Δ vs built3 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 (structural variant ceiling) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 8 | 8 | **9** | +1 (B17b measured clamp + footer age) |
| States | 8 | 8 | **9** | +1 (B12 hover/focus reveal landed) |
| Motion proof | 8 | 8 | **9** | +1 (150ms group fade shipped) |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.6 — PASS** (60/70; bar met exactly, floor met). This is the
round built3 predicted could not reach the bar "without B12/B17b/protocol
closing" — all three closed as shipped behaviour this round: the clamp
budgets against each row's real measured width at every width after
first layout (752px tier fallback before it), the reveal is the locked
hover/focus group fade at 150ms with Show/Undo pinned and the tap
fallback retained, and the footer age is real `updated_at_ms` or absent.
Minute, States and Motion each restore one point on that shipped
behaviour (not on new proof framing, per the §7 boundary); Identity 7
and Colour 8 are the structural/dark-only caps and bound the total at
exactly 60. OQ2 (invisible-but-hit-testable actions) is accepted as a
[debt] under States — mitigated on every input path that can press
deliberately, and Forget remains Undo-protected — it does not hold the
point, but B-D4 must land before this interaction is called clean.

**Motion inventory — Memory (built4):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | `enter_snap` + idx*0.03, REFLOW (`library.rs:1637-1640`) | Code only; 59/60 log retained |
| Filter selection | matched-pill segmented slides | Tap film credited (retained) |
| Reveal share/Forget | `hover_group` + `group_opacity` 150ms tween; press-toggle fallback at full opacity | Shipped in code; hover film owed [debt] |
| Show all/less + Undo | REFLOW height; Undo cancels pending; 5s expiry poll-driven | Shipped; motion unfilmed |
| Skeleton pulse | real-shape rows, opacity `.fps(30)` | Code only |
| Empty bot float | centred hero, ±4px sequence | Code only; no frame |
| Search focus | TEXT border from `TextEdit.focused` | Real ring; unframed [debt] |

Motion proof **9/10**: signature reveal motion now ships at budget in
code on top of the filmed segment slide; its film and RM proof remain
owed (B-D5) and are proof-only under the boundary.

### Remaining fixes — Memory

1. **B-D4 [P2][debt]** OQ2: gate share/Forget hit-testing on the group
   being lit (opacity > 0 / revealed), so a touch tap can never press an
   invisible action; until the kit exposes it, keep the mitigations
   (hover/focus pre-lights, press-toggle fallback, Undo window). Rule:
   `design/tokens.md` states on every control; `design/states.md`
   Destructive (make harder to press); `docs/design.md` §6 dead/lying
   controls.
2. **B-D5 [P2][debt]** Proof set: hover-reveal film (pointer, not the
   press-toggle frame), focused-search frame, narrow-width clamp frame
   + 200% text, RM-on film, one light-mode frame (lifts the Colour 8
   cap), skeleton/empty frames in the shipped binary. Rule:
   `design/tokens.md` visible focus + contrast checked with a tool;
   `design/motion.md` Reduced motion; `design/done.md` Craft.
3. **B-D6 [P2][debt]** Clamp precision: the budget is still a
   char heuristic (0.55 × fixed 14px) against the measured width, and
   the 752px fallback can over/under-clamp before the first layout
   report — replace with rendered-line measurement (and thread the real
   text size) when the kit allows. Rule: `docs/design.md` §7 B17b
   ("measured against the real row width at all widths incl. 200%
   text"); `design/done.md` Craft (all widths).

---

## Settings A — rail + grouped segmented (built4)

Page structure (`settings.png`, `settings_page.rs view`): empty shell
header (drag strip, no title) → 200px rail (General selected neutral
raised pill; Basics/Learning/Guard/Compaction/Embeddings, drawn 16px
icons) → hairline → pane: 24px "Settings" + × + settings.json path →
General group (read-only defaults summary: model/effort/approval/default
wot values in brightest TEXT) → Global prompt group (Edit) → pinned
footer (status left, Revert + Save right in the fixed slot, truly
disabled while clean). No second shell title anywhere.

Credited as built — **built3 S-C1/S-C2/S-C3 all re-verified in code at
the same sites, no regression:** `focus_ring(1.5, 2.0, c(TEXT))` on the
enabled dropdown pill (`settings_page.rs:805-815`), menu options (`:840`),
segmented options (`:950`), switches (`:991`) and rail rows (`:1234`) —
neutral TEXT ring offset 2px everywhere, disabled pills plain (TEXT3
value, BORDER3 chevron, no role/press/ring, `:789-815`); S-C2 gating
`dropdown_pill_enabled(option_count, saving)` (`:752-754`) exercised on
the Default wot pill (`:1556`) and Default model pill (`:1510`),
unit-tested (`:2406-2409`); S-C3 General values in TEXT, framed bright
in `settings.png`. Retained: single title, truly-disabled clean footer,
disjoint `rail_groups`, S23 real comma-grouped tokens field, promoted
switch tokens, closed-by-default popovers, matched-pill segmented
selection (`:962-971`). Not credited beyond code: no focused-control,
disabled-pill, group-enter, RM-on or light-mode frame (Basics transient
states unphotographed) — proof debts only, unchanged from built3.

| Category | Variant | Built3 | Built4 | Δ vs built3 |
|---|---|---|---|---|
| Identity | 7 | 7 | **7** | 0 (structural) |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 |
| Minute detail | 9 | 9 | **9** | 0 |
| States | 9 | 9 | **9** | 0 |
| Motion proof | 9 | 9 | **9** | 0 (107/107 tap film retained) |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.6 — PASS** (60/70; bar met exactly, floor met — unchanged
from built3). Nothing in this part's scope regressed and nothing new
was required: focus rings, disabled pills and unified General values
remain shipped in code at every site. Identity 7 / Colour 8 caps are
structural/dark-only as before.

**Motion inventory — Settings (built4):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Switch slide | MORPH track + absolute-x thumb on promoted token, with focus ring | Tap film 107/107 credited (retained) |
| Segment/rail selection | SNAP + press 0.97, matched pill slides; rings present | Code pass; segment film credited |
| Dropdown open | floating menu + chevron SNAP rotate; disabled pills inert | Code pass; open/disabled unframed [debt] |
| Save cycle | Saving… opacity `.fps(30)` at fixed 104px slot | Tap film credited (retained) |
| Tokens invalid | shake on blur/save only, RM crossfade claimed | Trigger correct (S23, retained) |
| Group enter / RM | `enter_snap` rows; no RM-on film in evidence | [debt] proof-only |

Motion proof **9/10** retained: signature motions filmed, tokens
correct, focus in the state set in code.

### Remaining fixes — Settings

1. **S-D5 [P2][debt]** Proof set (carried from S-D1, unchanged): focused
   pill/segment/switch/rail frame, disabled-pill frame (capture the
   no-wots / mid-save transient states on their real fields),
   group-enter and RM-on films, one light-mode frame at wide + ~800px.
   Rule: `docs/design.md` §5 Settings states; `design/tokens.md`
   visible focus on every control; `design/motion.md` Reduced motion.

---

## Sidebar — current-fixed shell + main chrome (built4)

Page structure (all frames, `main.rs` view): fixed top (32px draggable
traffic strip → "+ New chat" inverse pill at y48 | search circle) →
scrolling middle (`min_h(0)`, hard clip): "Wots" + New wot, bot rows
(28px faces, neutral selected fill, own-accent running dots), "Chats" +
seeded chat row (wot dot · one-line ellipsis title · `@wot` tag) →
pinned footer (hairline · 5-cell Library icon row · daemon banner one
line + Retry · Settings row · user/profile row, connection state stated
once). Right pane: draggable h56 header first, draft chips below it.

Credited as built — **SB-C1 retained exact:** sidebar `pt(8)` +
`px(16)` (`main.rs:4186-4187`), `traffic-space` h32 + `window_drag()`
(`:4194`), `sidebar-top` `mt(8)` (`:4202`) → controls top at y48, pill
fill at the 16px edge; header h56 with `window_drag()` (`:4829-4838`)
appended before the draft chips (`:4848-4849` comment + assembly from
built3). Seeded chat row framed in every built4 shot (dot in that chat's
wot colour, ellipsis title, `@launch-bot` tag). Live log: all five
Library cells + Settings row tapped clean (lines 12–23). Retained from
built3: banner + wired Retry, connected line with user-row dedupe,
deferred chat delete with Undo window, 13px Library labels, header
`…`-only overflow. Constants below are the Sidebar winner's — verified,
not rescored.

### Alignment correction — wot rows are the reference; profile row is scored

The priority addition first named wot rows; the user's correction
supersedes it: **wot rows are correct and are the reference content
edge. No wot-row, chat-row or Library-row claim is made.** Exact left
insets from code (x from the sidebar's left window edge; the sidebar
column is `px(16)` at `main.rs:4187`, so its content box starts at 16):

| Element | Padding chain in code | Content x |
|---|---|---|
| Section labels "Wots" / "Chats" | container 16 + label `ml(10)` (`:4288`, `section_label` `:3985`) | **26** |
| Wot row avatar (reference) | container 16 + row `px(10)` (`bot_row` `:3906`), avatar first child (`:3926`) | **26** (name/preview after 28px avatar + `ml(10)` `:3932` → 64) |
| Chat row dot | container 16 + row `px(10)` (`:4400`), dot first child (`:4431-4438`) | 26 (title after dot + `ml(8)` `:4441` → 42) |
| Settings row gear | container 16 + row `px(10)` (`settings_row` `:4059`), gear first child (`:4073`) | 26 box (label after 16px gear + `ml(8)` `:4076` → 50) |
| Library row | container 16 + row `px(2)` (`library_icon_row` `:4004`), centred equal cells | first cell fill 18; icon/label centred by anatomy (out of scope here) |
| Daemon banner dot | container 16 + banner `px(10)` (`:4530`), dot first (`:4539`) | 26 |
| **Profile (user) row avatar** | container 16 + footer col (no px, `:4511-4516`) + `user_row px(10)` (`:4654`), avatar first child, no ml (`:4656-4664`) | **26 box, but 32px avatar** (centre 42; name col `ml(10)` `:4666` → **68**) |

Pixel verification on `launch.png` (image px ÷ 2 = logical): wot avatar
ink left 52 (26), "Wots" label 52 (26), chat dot 52 (26), Settings gear
ink ≈54 (27 — 1px ink inset inside its 16px box), profile avatar fill
edge 52 (26) with initials ink at 66–70 (33–35, centred in the 32px
circle) and name ink from ≈138 (69). So in code and in the demo frame
the profile avatar's *box* sits on the reference 26 edge — there is no
box-edge discrepancy to fix on wot rows, and none is claimed. The scored
defect is the profile *block* the user flagged from the live window: a
32px avatar (centre 42 vs the wot avatar's centre 40, initials ink
~7px right of the reference edge) carrying its name at x68 vs the wot
name at x64, under a Settings gear and Library labels whose columns it
does not share — read live, the whole profile block sits noticeably
right of the elements above it. That is a §5.1 alignment failure in
Minute detail (exact alignment; 2px off is visible), scored −1. The fix
below puts the profile block on the wot reference geometry exactly,
changing only the profile row.

| Category | Variant | Built3 | Built4 | Δ vs built3 |
|---|---|---|---|---|
| Identity | 9 | 9 | **9** | 0 |
| Colour discipline | 8 | 8 | **8** | 0 (dark-only cap) |
| Components | 9 | 9 | **9** | 0 (SB-C1 chrome retained) |
| Minute detail | 9 | 9 | **8** | −1 (SB-D3 profile block right of reference) |
| States | 8 | 8 | **8** | 0 (frames for arm/Undo/connected still owed) |
| Motion proof | 8 | 8 | **8** | 0 (149/150 log; hero/selection/RM films owed) |
| Copy | 9 | 9 | **9** | 0 |

**Overall 8.4 — FAIL by one point** (59/70; bar 60/70, floor met),
solely on SB-D3. Identity/Colour/Copy hold at variant, Components holds
at 9 (the chrome anatomy from built3 is unchanged and correct — this is
one row's block geometry, not the shell system), and States/Motion hold
their built3 proof caps. Without SB-D3 this part is the built3 pass
(60/70) byte-for-byte; with it, Minute loses the point its §5.1 line
requires.

**Motion inventory — Sidebar (built4):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops every row; running widens eyes | Filmed window-wide (retained logs) |
| Floating hero (empty states) | ±4px sequence + shadow scale `.fps(30)` | Code pass; RM static [debt] |
| Row hover/selection | SNAP + hover_fill + press 0.97 | Code pass; live film owed |
| Menu/search enters | `enter_snap` rows, POP menu | Wired; film owed |
| Icon-row cells | hover + press 0.97 SNAP, page switch on press | Live taps hit (log lines 12–23) |
| Banner enter | `enter_rise` + SNAP, both states | Offline framed; connected code-only |
| Top chrome drag | strip + header `.window_drag()` (`main.rs:4194,4836`) | Placement verified; live drag film [debt] |
| Scroll edge | hard clip, `min_h(0)` scroller, no fade | Row framed; short-height clip unframed [debt] |
| Delete → Undo strip | `enter_snap` strip, SNAP pill | Shipped + tested; unframed [debt] |
| Profile row | static row (no enter/motion call), avatar breathe via `avatar`-independent fill | Static by design; alignment SB-D3 |

Motion proof **8/10** retained: loops filmed and pinning proven live;
capped by unfilmed hero/selection/banner/Undo motion and RM proof.

### Remaining fixes — Sidebar

1. **SB-D3 [P1][build-fix] — profile row onto the wot reference edge
   (exact spec, builder follows blind; changes ONLY the profile row):**
   in `user_row` (`main.rs:4650-4672`): (a) keep `.px(10.0)` and
   `.mt(6.0)` exactly as-is — avatar left edge stays container 16 +
   10 = **x26, the wot avatar edge** (`bot_row` `:3906,3926`); do not add
   any ml to the row or avatar. (b) Avatar: `.size(32.0, 32.0)` →
   `.size(28.0, 28.0)`, `.radius(16.0)` → `.radius(14.0)` — the same
   28px box as the wot avatar, so centre coincides (26+14 = 40 both
   rows; was 42) and centred initials ink moves onto the reference
   geometry. Keep `.fill(c(SURFACE2)).center().shrink()` and the
   initials text (13px/700/TEXT2) unchanged. (c) Name column: keep
   `.ml(10.0)` (the standard gap, same as `bot_row` `:3932`) — name now
   lands at 16+10+28+10 = **x64, the wot name x** (was 68). (d) Touch
   nothing else: no changes to `bot_row`, chat rows, section labels,
   `library_icon_row`, `settings_row`, banner, sidebar container
   `px(16)`, or top strip. (e) Verify in the live window (not only
   `--snap`): screenshot with the profile row visible in connected and
   offline modes; profile avatar left ink, centre and name x must
   coincide with the first wot row's (26 / 40 / 64) and the Settings
   gear column above it. Rule: identity §5.1 (alignment exact; trailing
   controls align to one column); `design/tokens.md` "Alignment must be
   exact. 2px off is visible even when nobody can say why";
   `docs/design.md` §2 spacing rhythm. Priority P1: trivial one-row
   geometry fix, but it is the only point between this part and its
   built3 pass.
2. **SB-D4 [P2][debt]** Proof set (carried from SB-D1/SB-D2, unchanged):
   live-window drag film (sidebar strip + header gaps, Draft mode with
   chips below header), Sure? pill + Undo strip frames, connected banner
   frame, short-height (~800px) boundary-clip frame with the seeded row,
   overflow-menu-open frame, RM-on static-hero film, live
   scroll/selection/banner films, light-mode + 200%-text frames. Rule:
   identity §5.4 states shown; `design/done.md` Craft;
   `design/motion.md` Reduced motion.

---

## Ship verdict per part

- **Messages — PASS, ship at 8.7.** The built3 blocker is closed for
  real: timed snapshots carry Worked meta and relay time from stored
  event timestamps, unfinished/unknown cases omit honestly, and the
  relay clamp is measured-width derived. Remaining items are debts:
  live relay time (M-D5, caps Copy), UTC→local conversion with the jobs
  page (M-D6), the proof set (M-D7) and a lock-text tidy (M-D8). No
  redesign needed; ship-blocking dishonesty: none.
- **Memory — PASS at exactly 8.6.** Hover/focus reveal, measured clamp
  and truthful footer ages all shipped as behaviour, lifting Minute,
  States and Motion to 9 over the structural Identity 7 ceiling built3
  named. Ship with the debts logged: hit-test gating (B-D4), proof set
  (B-D5), clamp heuristic precision (B-D6). Redesigning for Identity
  above 7 remains a variant decision, not a built5 requirement.
- **Settings — PASS, ship at 8.6 (unchanged).** All built3 fixes
  re-verified in code at the same sites; remaining item is the S-D5
  proof set only. No code change required to hold the pass.
- **Sidebar — FAIL by one point, held on one row.** The shell, chrome
  (SB-C1), banner, delete→Undo and seeded chat row all hold their
  built3 pass; wot rows are verified correct as the reference edge and
  must not be touched. The bottom profile block (32px avatar, name at
  x68) sits right of that reference (centre 40, name x64) — SB-D3
  [P1][build-fix] is a two-number change in `user_row` plus a live
  re-shot, and on that evidence alone this part returns to 60/70 PASS.

Cross-screen gate reminder (`docs/design.md` §7): no part ships with a
global saturated accent or wot colour outside its context; built4 has
zero such violations in the paths read. Colour holds at 8 in all four
parts solely because no light-mode frame exists yet — light + 200%
proof remains owed per part (M-D7/B-D5/S-D5/SB-D4) before any Colour 9.
As a whole app the bar is **not yet met** (Sidebar 59/70); per part,
Messages (61/70), Memory (60/70) and Settings (60/70) are cleared to
ship, and Sidebar clears on SB-D3 landing with a live-window re-shot.
