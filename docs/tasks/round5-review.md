# Round 5 review — identical rubric re-score

Verdict: **FAIL all four parts.** Bar unchanged: overall ≥8.5 **and** no
category below 7, per part (`docs/research/identity-system.md` §6). All four
parts improve materially over round 4, and Messages now reaches the old
§6 total (56/70) with no category below 7; none reaches 8.5. The blockers
left are mostly evidence framing (specimens still docked in the same snap
steal production height and clip rows mid-line) plus three real debts:
Memory hover reveal (B12, still blocked), Settings tokens-field honesty
(placeholder-as-value, shake-on-mount), and Sidebar IA at 800px (pinned
Library block leaves a sliver). Remaining fixes continue round-4 IDs
(M12–M21, B11–B18, S13–S21, SB15–SB23) with new IDs from M22 / B19 / S22 /
SB24, split **[variant]** (fixable in the scene harness) vs **[build]**
(film / runtime proof), so round 6 can follow blind.

Scope read: `round4-review.md` (prior IDs + scores), `identity-system.md`,
`animation-audit.md`; snaps `docs/review5/variant-messages-a.png`,
`variant-memory-b.png`, `variant-settings-a.png`,
`variant-settings-a-tall.png`, `variant-sidebar-a.png`,
`variant-sidebar-a-tall.png` (tall = extra height, not width); winner
branches only (`variant_messages.rs which==1`, `variant_memory.rs
which==2`, `variant_settings.rs which==1`, `variant_sidebar.rs
which==1` incl. `sidebar_current_fixed` / `fixed_*`); Shey
`design/INDEX.md`, `psychology.md`, `taste.md`, `brand.md`,
`anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`, `ideals.md`,
`motion.md`, `states.md`. No other files read.

Evidence limits (bound every score, unchanged from round 4): all snaps are
dark, desktop-wide. No light-mode, hover, focus, pressed or disabled frame
exists for any part in the snaps; no ~800px-wide frame exists for Memory
or Messages; Settings/Sidebar "tall" frames add height only. Per
`design/done.md` "Craft" and identity §5.4, no part can reach 9–10 in
States, Minute detail or Motion proof on this evidence. Hard-coded hex in
winner branches: none found in the winner paths re-checked in round 4
credit stands; Settings S20's hard-coded 312px popover width is gone
(winner code has no 312 constant; width now derives from the pill
column layout).

Motion evidence as given (judged on code tokens + logs, per brief):
Messages 60/60 frames animating; Memory 60/60; Settings plain film 89/90
avatar-only **plus** `--script` tap films proving switch / segment /
dropdown / save motion (designer-verified frames in `/tmp` — weaker than
a boss film, credited as designer evidence); Sidebar 60/60 + hero-float
PSNR crop diff verified. Code-verified additions in every winner: slot /
segment / switch / menu / save / skeleton / hero-float tokens named in
each inventory below. **What build must still film live for every part**
(not variant-passable, listed once here and per part):
(1) the `tx.animated()` rescue — every poll fold that can mount animated
elements must return true / call it (audit §6 P0-2), because first-frame
and unprompted mounts land instant by Rune design (`apply.rs:274`);
entrances (message enter, relay enter, row stagger, group enter) must be
proven on post-first-frame scripted or live-daemon mounts, never on a
first-frame `--snap`/`--video` (audit §7);
(2) Reduce Motion on/off crops — orbit static under RM, skeleton static,
hero static with eyes open and no float, group/row enters degraded to
opacity crossfade only;
(3) real focus rings (neutral `TEXT`, §1.5.5) on field + slot / search /
pills / switches, filmed — harness specimens that toggle a "focus" state
by icon press are labelled specimens, not proof.

**Boss flaw checks (verified / refuted with my own eyes):**
- Messages transcript top clips mid-bullet: **verified in the snap**
  (first visible line under the header is a half-cut, faded bullet).
  **Refuted as a production defect**: `stick_bottom` + `scroll_edge_fade(16)`
  clip-by-design at the scroll edge, and the specimen shelf docked in the
  same root column (`root.child(vm_specimens_a(s))`) steals ~350px of
  transcript height, which is what moves the cut mid-line. It is an
  evidence-framing flaw (M22), not a shipped-UI flaw — but it blocks
  Minute-detail proof this round.
- Memory specimen box overlaps the list: **verified** — the clamped
  `#43` fact's second line shows as a ghost cut behind/above the box top
  edge, and `#43`'s bottom actions are below the fold. The box is
  correctly docked *outside* the scroller in code (`root.child(
  b_states_specimen_b(...))` after the scroll column); the ghost is the
  scroll viewport's fade edge touching the box with no row-boundary
  alignment. Framing flaw (B19), fix is separate snaps, not shrinking.
- Sidebar at 800px: **verified, and it is a production IA flaw, not only
  framing** — Wots scroll is a sliver, the first bot row ("Launch Bot")
  is half-cut above the Library pinned block, and Chats are invisible
  without scrolling. The in-scene specimen box steals height too, but
  even without it the pinned footer (Library + Workspace labels/rows +
  banner + Settings + user ≈ 330px) leaves the roster starved at 800px.
  Tall (2300px) proof does not cure a short-window failure (SB24, OQ4).
- Settings model popover covers the summary sentence: **verified
  visually** (the sentence behind the popover is hidden mid-sentence),
  **refuted as a production defect** — a floating popover anchored 4px
  under its pill occluding flow beneath it, with flow correctly immobile,
  is the lawful §3.3 behaviour credited since round 4, and its width is
  now layout-derived (S20 fixed). The flaw is only that no closed-popover
  frame ships to prove the sentence readable (S22).

Cover-the-logo: Messages (relay divider + blobs) and Sidebar (roster
blobs + centred floating hero) pass; Memory (header blob + empty-state
float only) and Settings (reference modal, no signature colour by
identity design) partially fail, capping Identity at 7 for those two.
Re-colour test (`design/brand.md`): recolouring tokens would not
reproduce the relay divider or the floating hero — those two carry
identity; everything else is library-shaped and scored as such.

Icons, all parts: every icon is a drawn `el()` construction in a 16×16
slot (round-5 constructions re-checked: Messages mic/arrow/stop/×,
Memory magnifier/kind shapes/stars, Settings gear/sliders/book/shield/
stack/dots/chevrons/check/×, Sidebar layers/badge/plug/clock/key/person/
magnifier/plus/overflow). That is the lawful vocabulary here; no asset
is claimed. SB23's Memory-layers offset (middle bar x=5/w=10) is in code;
its legibility at 100% is still only proven in tall/menu frames (SB26).

## Open questions — answered one line each

- OQ1 Messages: **Focus ring build-only is acceptable for variant lock (no harness helper exists; faking a static ring would lie — build must add the neutral `TEXT` ring offset 2px on field+slot with a SNAP step and film empty→typed→running + focus), but the transcript top clip must be fixed in the variant round 6 as a separate main-frame snap without the specimen shelf — do not accept the shelf cost, it caused the mid-bullet cut and hides the M17 bullet proof.**
- OQ2 Memory: **B12 hover reveal BLOCKS pass — pinned-visible actions are an acceptable interim specimen / touch fallback only, identity §4 requires group hover/focus reveal (Show all/less stays pinned when clamped), so either build proves the reveal or the boss amends §4 in writing; specimen-overlap fix method is separate snaps (main list snap ending on a row boundary after `#43`'s bottom line + states snap replacing the list), not shrinking the list (that hides the clamped-`#43` proof) and not keeping the docked box in the same snap.**
- OQ3 Settings: **Yes — group-enter tokens (`enter_snap` + `enter_delay(idx*0.03)`) landing instant on a first-frame harness is Rune design (`apply.rs:274`), so the `--script` tap films are sufficient variant proof provided build films live group enters via the `tx.animated()` rescue + RM crossfade before ship; and yes, agreed — the tokens input gets a dedicated field in build (`main.rs`), with a real value, invalid only after edit/submit, and shake on invalid submit only, not on mount.**
- OQ4 Sidebar: **No — the 800px sliver is not acceptable even with tall proof; exact layout rule for round 6: ship the menu-states snap separately out of the main scene, and at window heights ≤900px collapse Library+Workspace from labelled rows to one 32px icon-only row (Memory/Skills/MCP/Jobs/Secrets icons, labels on hover) pinned directly above the daemon banner (full labelled rows restore at ≥1100px), so the 800px frame shows Wots label + ≥3 complete bot rows + Chats label + ≥1 complete chat row with the scroller clipping only at row boundaries — at short heights the roster/chats win the space and Library yields, never buried below the chat list.**

---

## Messages A — centred notice

Page structure (from snap + `which==1` code): header 56px [blob 28]
"Weekly release notes" / "shey · bob is in this chat too" → hairline →
centred 720px column, stick-bottom scroll: "Today" (above fold in this
snap) → user pill right (short) → shey run (blob 20 + name, lead 15px,
3 bullets, "Worked 14s · …" meta) → centred divider `↩ bob-blob messaged
you · 09:41` → bob relay → centred divider `↩ mara-blob messaged you ·
09:47` → mara relay clamped 3 lines + "Show relay" pill → long user pill
right (3 lines, long token intact) → thinking row (orbit + "Checking the
three indexes · 12s") → composer pill (field + Mic 36px slot) → specimen
shelf below the app frame (Empty floating bot / slot frames / Streaming +
RM static mark / Approval card / Paused / Queued / Error, labelled
"not shipped UI").

Credited improvements: M20 fixed as drawn (Empty = centred floating bot
56px, name 15/600 mt12, guide 13px TEXT3 mt4 — token-matched to Sidebar
SB21 sizes); M21 fixed (every specimen button wired to a visible State
toggle — Retry→"Retrying…", Approve→"Approved", Send now→"Sent", ×→
"Removed", Resume); M15 variant part fixed (Show relay wired in place,
`:623-625`); M19 fixed (approval card at transcript width: tool + risk
chip, "Run this command: …", guardian line, Allow once primary / Deny,
`.transition(enter_snap())`); M13 variant part fixed (live slot cycles
Mic→Send→Stop on press with `.motion(MORPH)` + scale/opacity transition,
slot specimens labelled, disabled-on-empty shown); M16 half-fixed (core
scale loop now `.fps(30)` like the rotation loop; RM static 3-dot mark
specimen shipped in the Streaming box); M17 code half fixed (bullet slot
14→16px, dot-edge-to-word 13px); M12 half-fixed (production frame above
the composer is now clean — no strip inside the composer zone — but
specimens still ship in the same snap below it, stealing height).

| Category | Round 4 | Round 5 | Δ |
|---|---|---|---|
| Identity | 8 | 9 | +1 |
| Colour discipline | 8 | 8 | 0 |
| Components | 7 | 8 | +1 |
| Minute detail | 6 | 7 | +1 |
| States | 6 | 8 | +2 |
| Motion proof | 5 | 8 | +3 |
| Copy | 7 | 8 | +1 |

**Overall 8.0 — FAIL** (56/7; bar 8.5, no category below 7). Delta vs
round 4 +1.3. This is the old §6 pass total (56/70) but below the boss
8.5 bar. Motion is now proven in the harness (60/60 film + tokens on
every inventoried area); the remaining gate is minute evidence (top
clip hides the first bullet; no 100% bullet crop) and build proof
(focus ring, RM film, live verb).

**Motion inventory — Messages A:**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Thinking orbit | `LoopSpec::rotation(1.4).fps(30)` + core `LoopSpec::scale(...).fps(30)` (`vm_thinking_a:373,396`) | Smooth, filmed 60/60 | Pass; RM film owed [build] |
| Streaming caret | `LoopSpec::opacity(1.06,...)` strip (`:1283`) — **no `.fps(30)`** | Smooth in film; display-rate (audit G2 idle risk) | Partial — pace it like the orbit (M24) |
| Message / relay enter | `.transition(enter_rise())` wot/user/relays (`:234,429,533,964`) | Code smooth; first-frame mounts instant by design | Partial — proof needs post-first-frame mount [build] |
| Approval / paused entrance | `.transition(enter_snap())` (`:1387,1472`) | Code smooth (was missing round 4) | Pass in code; film on live mount [build] |
| Composer slot swap | Keyed-by-state slot `.motion(MORPH)` + scale/opacity `Transition` MORPH springs + press (`:1651-1658`); glyph `.motion(MORPH)` | Tweens fill+glyph instead of instant swap | Pass in code; live draft/running derivation + focus ring [build] |
| Hover / press buttons | `vm_a_button` `.motion(SNAP)` + press 0.97 SNAP (`:995-997`) | Smooth-code | Pass in code |
| Empty floating bot | Outer `LoopSpec::scale(2.8,0.98–1.04).fps(30)` over `avatar()` breathe (`:1207`) — scale pulse, **no translate float / shadow** (Sidebar hero has both) | Alive but reads as breathing, not floating | Partial — unify float mechanism (M24) |
| Transcript scroll edge | `scroll_edge_fade(16)` (`:1742`) | Present; top-edge ghost is the M22 clip | Pass in code; separate-snap proof (M22) |

Motion proof **8/10**: every round-4 dead/instant area now carries its
named token and the boss film animates 60/60; capped below 9 by the
unproven RM branch, the unpaced caret loop, and first-frame/live-mount
proof debt.

### Remaining fixes — Messages A

- **M22 [P1][variant]** (M12 remainder, boss top-clip flaw) Specimens
  ship in the same snap below the production frame, stealing transcript
  height and pushing the stick-bottom cut mid-bullet at the top edge;
  the first bullet (M17 proof) is clipped in the only frame. Fix: ship
  the main frame alone (no shelf child in the root column) at a height
  where the cut lands above "Today" or on a row boundary, and the shelf
  as a separate labelled snap; include a 100% crop of the bullet list
  (slot 16px, dot-edge-to-word 13px) in the main frame. Rule:
  `design/anti-slop.md` Visual (content clipped at edges, demo data
  shipped); `design/tokens.md` "Spacing" (exact alignment); identity
  §5.3 belly-check; identity §5.4.
- **M13 [P1][build]** (OQ1) Neutral focus ring is the one missing
  control state: no helper in the harness (comment `:1601-1602,1623-1624`
  defers it), field + slot show hover only. Fix [build]: 1px `TEXT`
  outline offset 2px on composer field and 36px slot, stepped via
  `.motion(SNAP)`; film draft-empty→typed→running slot swap (150ms
  MORPH crossfade on fill+glyph) + focus on/off crops. Accepted as
  build-only per OQ1 — variant must not fake a static ring. Rule:
  `design/tokens.md` "Contrast and accessibility floor" + "State
  colors" (focus always neutral); identity §1.5.5; `design/motion.md`
  "Timing budgets".
- **M16 [P1][build]** (OQ1 remainder) Thinking verb is still the
  designer string baked into the root (`:1725`); RM static mark is a
  drawn specimen, not a filmed RM branch. Fix [build]: verb + elapsed
  from the run-status event (honesty line — never a baked string in a
  live row); film orbit RM on/off crops (static 3-dot under RM) and
  the `tx.animated()` live-mount enters. Rule: `design/motion.md`
  "Reduced motion"; `design/psychology.md` "The honesty line";
  `design/states.md` "Loading by wait time".
- **M24 [P2][variant]** Two consistency gaps vs the Sidebar token:
  (a) the Empty bot floats by scale-pulse only, with no ±4px translate
  float and no ground shadow (Sidebar SB21 has both) — unify to the
  Sidebar float `.sequence(repeating, y ±4px, ~2.4s)` + shadow scale
  `.fps(30)` so the signature is one mechanism everywhere; (b) the
  streaming caret loop lacks `.fps(30)` (`:1283`) while orbit/core/empty
  loops all carry it — add `.fps(30.0)`. Rule: `design/taste.md`
  Consistency (one language per state); `design/motion.md` "Hard
  rules" (paced loops self-wake, audit G2).
- **M25 [P2][build]** Copy minute: meta reads "Worked 14s" — copy
  anchor is "Worked 14 s" with grouped number + unit (`design/tokens.md`
  "Type" — one number locale; identity §6 Copy). Fix [build]: elapsed
  formatted from the run event as `Worked 14 s · …` everywhere. Rule:
  identity §5.2 numbers; `design/taste.md` Consistency (verbs/numbers
  doc).

### Next Round instruction — Messages A

1. Ship the main frame as its own snap (shelf out of the root column), cut landing on a boundary/above "Today", with a 100% bullet crop (M22/M17).
2. Ship the specimen shelf as a separate labelled snap; keep M20/M21/M19 wiring exactly as-is.
3. Unify Empty float to Sidebar's ±4px sequence + shadow; add `.fps(30)` to the caret loop (M24).
4. Build-only debt to film before ship (do not fake in variant): neutral focus ring + slot swap film (M13), live verb + RM orbit crops + `tx.animated()` enters (M16), "Worked 14 s" formatting (M25).

---

## Memory B — compact hairline rows

Page structure: header [owner blob 28] "Memory" 24px / "Launch Bot ·
private unless marked shared" + search pill right (drawn magnifier) →
4-segment filter track (All facts selected, sliding pill) → hairline
rows: kind chip (● Fact / ◆ Preference) · stars · #id · Shared word ·
#tags → body 14px (expanded #42, clamped #43 with long URL intact) →
bottom line (recalled/learned left; Make shared/private + Forget +
Show all/less right, pinned visible) → below the scroll area, a bordered
"State frames — specimen only" box: focused-search pill frame (right) +
Empty (floating bot 44px) / No results / Error / Loading (real-shape
skeleton) tiles.

Boss notes verified with my own eyes: specimen overlap **verified** —
`#43`'s second line ghosts behind the box top edge and its bottom
actions are cut off below the fold (B19). Segmented track now floats a
raised pill on `BUBBLE_BOT` with the label layer above it (sliding-pill
construction in code); skeleton bars are real-row shaped (chip bar +
meta + 2 body + bottom); state buttons left-align to tile padding;
focused-search pill in the box header shows the neutral TEXT ring.

Credited improvements: B11 half-fixed (states strip gone from the page
top; each state is a tile that *replaces* the list in the real page,
buttons left-aligned, Empty centres the floating owner bot with float
sequence); B16 fixed (skeleton = real row shape, `SURFACE2`, pulsing);
B18 variant part fixed (row container `.motion(REFLOW)`, bottom line
`.transition(enter_snap())`, Undo via `quiet_button` POP-capable press,
skeleton `LoopSpec::opacity(...).fps(30)`, segment pill slides via
REFLOW+SNAP single-key pill, labelled focused-search pill frame);
B10 wiring kept (segments filter, Show all/less, Make shared/private,
Forget→Undo all toggle); film 60/60 animating.

| Category | Round 4 | Round 5 | Δ |
|---|---|---|---|
| Identity | 6 | 7 | +1 |
| Colour discipline | 8 | 8 | 0 |
| Components | 7 | 8 | +1 |
| Minute detail | 6 | 6 | 0 |
| States | 6 | 7 | +1 |
| Motion proof | 4 | 8 | +4 |
| Copy | 8 | 8 | 0 |

**Overall 7.4 — FAIL** (52/7; bar 8.5, Minute < 7, plus B12 block).
Delta vs round 4 +1.0. Motion jumps on the 60/60 film + REFLOW/pulse/
float tokens; Minute is held at 6 by the ghost-cut overlap (the clamped
`#43` proof row is exactly the row the box cuts), the still-missing
~800px frame (B17, required in round 4 OQ3), and Empty-tile alignment.

**Motion inventory — Memory B:**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Row enter stagger | `.motion(REFLOW)` + `.transition(enter_snap())` + `enter_in_instant` + `enter_delay(idx*0.03)` (`row_b:1376-1379`) | Code smooth; first-frame mounts instant by design | Partial — post-first-frame film [build] |
| Filter segment selection | Single-key pill, grow-spacer slots, track+row `.motion(REFLOW)`, pill `.motion(SNAP)` (`:714,728,759`) | Slides instead of discrete swap; filmed 60/60 | Pass |
| Show all/less expand | Row `.motion(REFLOW)` (`:1376`, comment B18) — round-4 instant swap removed | Layout change reflows | Pass in code; film expand [build] |
| Forget → Undo swap | Bottom line `.transition(enter_snap())` (`:1292`); Undo `quiet_button` SNAP press (`:189-194`) | Fades/slides instead of cutting | Pass in code |
| Skeleton pulse | Bars `LoopSpec::opacity(1.6,phase,0.55–1.0).fps(30)` (`:821`); Rune holds loops under RM → same frame is the static RM specimen | Pulsing, self-waking; was dead-static round 4 | Pass; RM film owed [build] |
| Search focus | Pill border/fill step on SNAP, icon-toggle specimen (`:568-605`); focused pill frame in box header (`:1052-1074`) | Step exists as specimen toggle, not a real focus callback | Partial — real neutral ring [build] |
| Row action hover/press | `quiet_button` `.motion(SNAP)` + `hover_fill` + press (`:189-194`); reveal-on-hover capability absent (`:1181-1182` admits it) | Press smooth; **reveal missing** | Fail — B12 block |
| Empty-bot float | `.sequence(FLOAT_BEATS_B).repeating()` y 0→−4→0 / 2.4s (`:811`) over `avatar()` breathe | Gentle float, filmed | Pass; size 44 vs 56 elsewhere (B21) |
| List scroll edge | `scroll_edge_fade(16)` (`:1488`) | Present — its ghost at the box edge is B19 | Pass in code |

Motion proof **8/10**: expand, Forget→Undo, skeleton and segment areas
all carry named tokens and the film animates 60/60; capped below 9 by
hover-reveal absence, real-focus absence, and RM/live-mount film debt.

### Remaining fixes — Memory B

- **B19 [P0][variant]** (B11 remainder, boss overlap flaw, OQ2) The
  specimen box docked in the same snap cuts `#43` mid-body: ghost second
  line above the box edge, bottom actions off-frame — the one row that
  proves clamping is the row that is clipped. Fix (exact, OQ2): ship
  separate snaps — (1) main list snap tall enough to end on the hairline
  after `#43`'s bottom line (Show less + actions visible, no fade ghost
  touching furniture), (2) states snap with the four tiles replacing the
  list. Do not shrink the list to fit (hides the clamped proof) and do
  not keep the box docked in the main snap. Rule: `design/anti-slop.md`
  Visual (clipped edges, demo data shipped); `design/states.md`
  "Empty states"/"Errors"/"Skeletons"; identity §5.4.
- **B12 [P0][build]** Hover reveal still unwired and **blocks pass**
  (OQ2, consistent with round-4 OQ2): Make shared/private + Forget are
  pinned-visible at TEXT3 on every row (`:1322-1340`, comment
  `:1181-1182` cites no group-hover callback). Pinned-muted is a fair
  touch/keyboard fallback, but §4's rule is reveal-on-hover/focus.
  Fix [build]: group hover/focus reveals share/Forget (opacity only,
  150ms SNAP), Show all/less pinned whenever clamped/expanded; film
  rest → hover → focus-within crops. No variant fake (no dimmed static
  specimen). Rule: identity §4 Memory ("actions right revealed on
  hover/focus"); `design/states.md` "Destructive actions"; baseline B7.
- **B17 [P1][variant]** ~800px frame still missing (required round 4
  OQ3; only a wide snap ships): header wrap + search shrink exist in
  code (`flex_wrap`, `min_w(0)`, `max_w(240)` `:609-657`) but §5.4
  evidence is the captured frame. Fix: capture one ~800px-wide frame —
  search full-width under title or shrunk without unmooring the header,
  segment labels fit/truncate, meta wraps inside rows (#43 long URL
  token intact or wrapped whole), no horizontal overflow, and the
  specimen box (if in frame) must not overlap the list (B19 separate
  snaps first). Rule: `design/done.md` "Craft" (works at all widths,
  200% text); identity §5.4.
- **B21 [P2][variant]** Empty-tile alignment + hero token: bot is
  centred (44px) but the guide text wraps left-aligned to the tile edge
  under it, and 44px disagrees with the 56px hero token used in Messages
  M20 / Sidebar SB21. Fix: hero 44→**56** (same float sequence), name
  15/600 mt12, guide centred under the bot (centred wrapped text block,
  max-width = tile text width), button left-aligned as-is (B11 credit
  stands) — wait, guide centred vs button left: centre the face+name+
  guide group, keep "Go to chat" on the group's centre line too, so the
  tile reads as one centred empty state. Rule: identity §2 Signature A
  (one hero token); `design/states.md` "Empty states"; `design/tokens.md`
  "Spacing" (exact alignment).
- **B20 [P1][build]** Real search focus + RM proof: the focused pill is
  toggled by pressing its own magnifier icon (`:577-585`) — a specimen
  step, not focus. Fix [build]: neutral TEXT ring on genuine focus
  (`.motion(SNAP)` step, §1.5.5), keyboard-visible; film search focus,
  row stagger on a post-first-frame mount, expand, Forget→Undo,
  skeleton→content, and RM-on static skeleton/expand crossfade. Rule:
  `design/tokens.md` "Contrast and accessibility floor" (visible focus
  on every interactive); identity §6 "Motion proof".

### Next Round instruction — Memory B

1. Separate snaps: main list ending on `#43`'s hairline with its actions visible; states snap replacing the list (B19) — no docked box in the main snap.
2. Capture the ~800px-wide frame proving header wrap + search shrink + no overflow (B17).
3. Empty tile: hero 56, centred face+name+guide+action group (B21). Keep B10/B18 wiring and skeleton shape exactly as-is.
4. Build-only debt (blocks lock until §4 amended or proven): group hover/focus reveal with Show-all pinned (B12/OQ2), real focus ring, RM + post-first-frame films (B20).

---

## Settings A — reference modal shell

Page structure: left rail 200px (General selected raised pill, Basics,
Learning, Guard, Compaction, Embeddings — drawn 16px icons) | hairline |
right pane, one scroll column: "Settings" title + drawn-× close →
Basics card (Default model + Default wot label-above pills, model
popover floating open under its pill at pill width, Effort segmented
High, Approval segmented Auto) → Learning card (Passive learning ON,
Embeddings OFF switches) → Guard card (Stuck detection ON full row,
Max run tokens field `120,000` + red inline error, no chevron) →
Compaction card (4-segment tier Auto/Shake/Snap/Summary, Summary model
long name truncating in its pill) → pinned footer (Unsaved changes ·
Revert · Save white pill). Tall snap proves everything below the fold;
plain snap clips at Stuck as before.

Boss notes: rail icons readable (gear/sliders/book/shield/stack/dots) —
held from round 4. ON/OFF switches now: ON track `BORDER3` + rim strip,
OFF `SURFACE2`, thumb near-white gradient both states, absolute-x thumb
on MORPH — in the tall snap ON vs OFF still reads mainly by thumb
position + one lightness step (rim strip is a short centre dash, not a
full-width top rim). Model popover occlusion: verified visually,
refuted as a defect (see flaw checks) — but both shipped frames show
the popover open, so the summary sentence is never readable in evidence.

Credited improvements: S16 fixed (tall frame proves Stuck full row,
tokens error, Compaction segmented, long-name truncation); S20 fixed
(popover width from pill-column layout, no 312 constant, flow immobile);
S13 variant part mostly fixed (`BORDER3` ON + rim, gradient thumb,
absolute-x MORPH thumb — no more `justify_end` flip; measured ratios
published in code comment: ON 10.1:1, OFF 15.6:1); S19 half-fixed
(tokens is a real `text_input` specimen with inline error + value kept,
Close × toggles a rendered "Settings closed" specimen); S21 variant
part fixed (groups `enter_snap`+stagger, segments `.motion(SNAP)`,
switch MORPH, chevron SNAP wrapper, menu `enter_snap`, check
`enter_snap`, Saving… opacity pulse `.fps(30)` at fixed 104px, error
`enter_snap` + shake `.sequence`); S18 cycle exists in code (dirty →
saving → saved, press-wired).

| Category | Round 4 | Round 5 | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 7 | 8 | +1 |
| Minute detail | 5 | 6 | +1 |
| States | 5 | 7 | +2 |
| Motion proof | 3 | 7 | +4 |
| Copy | 7 | 8 | +1 |

**Overall 7.3 — FAIL** (51/7; bar 8.5, Minute < 7). Delta vs round 4
+1.3. Identity is capped at 7 by identity design itself (global Settings
carries no signature colour — §2 checklist; cover-the-logo can only
partially pass on the reference shell + wot mini-blob), which alone
makes 8.5 unreachable this round; Minute is held by the
placeholder-as-value tokens field and footer states that exist only in
code/script films, not in shipped frames.

**Motion inventory — Settings A:**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Page / group enter | `.transition(enter_snap())` + `enter_delay(idx*0.03)` per group (`group_a:840-841`) | Code smooth; first-frame harness lands instant (`apply.rs:274`) — plain film 89/90 avatar-only is expected | Partial — OQ3: script/live film proof [build] |
| Rail selection | `.motion(SNAP)` + press token (`:438-440`) | Discrete fill swap, no sliding pill | Partial — film; sliding pill [build] only if discrete reads jumpy |
| Segmented selection | Every segment `.motion(SNAP)` (`:228,250`) | Fill tweens 150–200ms (was instant) | Pass in code; script-film credited |
| Switch slide | Track+thumb `.motion(MORPH)`, absolute-x thumb 3↔23px (`:506,519-524`) | Tweens on transform (was `justify_end` flip) | Pass in code; film thumb crop [build] |
| Dropdown open/close | Menu `.transition(enter_snap())` (`:724`); chevron `.motion(SNAP)` rotate (`:72`) | Menu + chevron tween (were instant) | Pass in code; script-film credited |
| Save dirty→saving→saved | Saving… `LoopSpec::opacity(...).fps(30)` pulse, fixed 104px (`:595`); saved check `enter_snap` | Saving state alive (was dead) | Pass in code; labelled frames owed in snaps (S22) |
| Invalid tokens | Error text `.transition(enter_snap())`; field shake `.sequence(TOKENS_SHAKE_A).release()` x±4px (`:783,790`) — **attached unconditionally, plays on mount** | Specimen shakes on open; live must shake on invalid submit only | Partial — trigger fix [build] (S23) |
| Hover / press controls | Pills/rail/options `.motion(SNAP)` + press 0.97 + `hover_fill` | Smooth-code | Partial pass pending live film |

Motion proof **7/10**: every round-4 instant area now carries its named
token and script taps prove switch/segment/dropdown/save; capped at 7
because the evidence is designer-verified `/tmp` films (not boss film),
group enters are harness-instant, and RM crossfades are unproven.

### Remaining fixes — Settings A

- **S22 [P1][variant]** Shipped frames still don't prove two credited
  behaviours: both snaps show the model popover open (summary sentence
  unreadable mid-sentence — lawful occlusion, unproven sentence) and
  both show only the dirty footer. Fix: ship (a) a closed-popover frame
  (model pill closed, LONG_SUMMARY fully readable), (b) three labelled
  footer frames — clean (Save disabled `SURFACE2`/`TEXT3`), saving
  (fixed 104px pulsing "Saving…"), saved (check + "Saved", disabled) —
  captured, not just cycled in code. Rule: identity §5.4 (every control
  rest/open/disabled in shot); `design/states.md` "Loading by wait
  time" + "Success"; `design/anti-slop.md` Visual (content hidden/clipped
  at edges in evidence).
- **S23 [P1][build]** (OQ3) Tokens field honesty: the specimen binds to
  the scene's unrelated `search` edit with `120,000` as **placeholder**
  in TEXT colour (`:770-784`) — placeholder-as-value is indistinguishable
  from a real value, and the shake sequence mounted on the field plays
  on every open. Fix [build] (agreed OQ3): dedicated numeric field in
  `main.rs` holding a real comma-grouped value, helper + inline error
  kept on invalid, shake firing only on invalid submit/edit-exit (RM:
  no shake, error crossfade only); film group enters live via
  `tx.animated()` rescue + RM crossfades. Rule: `design/states.md`
  "Errors" (inline, keep typed, after submit); `design/psychology.md`
  "The honesty line"; identity §6 Motion proof.
- **S24 [P2][variant]** Switch rim is a 26px centre dash at (10,1)
  (`:510-515`), not the full-width 1px top rim §3.8/S13 specify, and
  ON/OFF in the tall snap still reads mainly by thumb position. Fix:
  rim strip spans the track inset (x=6, w=34, y=1) in the rim colour at
  1px; ship a 100% crop of one ON + one OFF switch at production size
  proving greyscale distinguishability beyond thumb position. Measured
  ratios in the code comment (10.1:1 / 15.6:1) are credited as claimed
  — the crop is the evidence. Rule: identity §3.8 "Switch" + §5.3
  (on/off distinguishable in greyscale); `design/ideals.md` "Switch"
  Relationships.
- **S25 [P2][build]** Focus/hover/disabled proof for pills, segments,
  switches and rail rows exists only as hover fill + press in code; no
  focus ring state anywhere (§5.4). Fix [build]: neutral `TEXT` ring
  (offset 2px, SNAP step) on pill/segment/switch focus, disabled
  specimens for dropdown + Save; film with the S23 live pass. Rule:
  `design/tokens.md` "Contrast and accessibility floor"; `design/done.md`
  Craft (focus/hover/pressed/disabled on every control).

### Next Round instruction — Settings A

1. Ship a closed-popover tall frame (summary readable) + three labelled footer frames clean/saving/saved (S22).
2. Switch rim full-width + 100% ON/OFF crop (S24). Keep rail icons, S20 popover layout, and all S21 tokens exactly as-is.
3. Build-only debt (OQ3 agreed): dedicated tokens field with real value + invalid-only shake (S23), live group-enter/RM films via `tx.animated()`, focus rings (S25).

---

## Sidebar — current-fixed (which==1)

Page structure: fixed top (pt12 + 20px spacer → [+ New chat white pill |
drawn magnifier circle]) → scrolling middle (Wots label + "New wot";
uniform h44 bot rows avatar28, first selected neutral fill; Chats label
+ 32 chat rows h34) → pinned footer (hairline · Library label +
Memory/Skills/MCP rows · Workspace label + Jobs&Runs/Secrets rows ·
daemon banner box · Settings row · user row). Right pane: header [blob
28] Launch Bot / Running · @launch-bot + … button → **centred floating
empty bot** (blob 56 + ground shadow + name + "Message Launch Bot to
start", float sequence over breathe/blink, running eyes) → composer
with disabled 36px slot. Below the main frame in the same snap: "Menu
states" specimen box (closed bar, open bar + menu card) — still in-scene.

Boss notes verified: 800px sliver **verified as production IA flaw**
(above): first bot row half-cut at the Library hairline, Chats
invisible, footer block ≈330px. Floating hero **verified strengthened**
(56px, vertically centred, shadow, running eyes from header status).
Daemon banner raised box distinct; Settings gear drawn; tall frame
proves all 32 chats + Library/Workspace rows + pinned footer at 2300px,
and the selected chat title now shows ≥12 chars ("Launch email…")
before ellipsis (SB16 fixed in tall). Menu-states box: shrink-hug in
code, but in the 800 snap the box still sits in-scene below a compressed
main frame with the menu card far below its open bar across empty
middle — SB15's separate-snap requirement is still unmet.

Credited improvements: SB20 half-fixed (Library+Workspace pinned in the
footer directly above the daemon banner, hairline above Library,
scroll middle = Wots+Chats only — nav can no longer be scrolled under
an unbounded chat list; the cost is the 800px starvation in SB24);
SB21 fixed (avatar 56, centred via grow spacers, name mt16-equivalent
incl. shadow, running flag from header, float `.sequence` ±4px +
shadow scale `.fps(30)` over `avatar()` breathe/blink); SB16 fixed in
tall (spacer removed, × absolute at right edge, title truncates last);
SB22 fixed in code (bot/chat selection moves the neutral fill, delete →
Undo strip in place, header … toggles the menu 8px under the button in
the main pane, Retry flips banner to connected, Persona item toggles,
user chevron toggles, search button toggles the field); SB17 variant
part fixed (menu `enter_snap`+POP, banner `enter_rise`, search field
`enter_snap`+SNAP, hero float, selection SNAP — video 60/60 + float
PSNR crop diff verified); SB23 in code (middle bar x=5/w=10).

| Category | Round 4 | Round 5 | Δ |
|---|---|---|---|
| Identity | 8 | 9 | +1 |
| Colour discipline | 8 | 8 | 0 |
| Components | 6 | 7 | +1 |
| Minute detail | 5 | 5 | 0 |
| States | 5 | 6 | +1 |
| Motion proof | 3 | 8 | +5 |
| Copy | 7 | 7 | 0 |

**Overall 7.1 — FAIL** (50/7; bar 8.5, Minute/States < 7). Delta vs
round 4 +1.1. Motion proof jumps furthest (boss film + PSNR-verified
float), Identity reaches 9 on hero+roster; Minute is held at 5 because
the 800px frame — a required §5.4 proof — half-cuts a bot row, and
States at 6 because menu-open / search-open / connected-banner /
delete-Undo states live in code and the specimen box, not in shipped
main-frame evidence.

**Motion inventory — Sidebar (which==1):**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Bot avatar breathe/blink | `avatar()` loops on every row (`fixed_bot_row:1142`) | Smooth subtle; film 60/60 animating | Pass; pace/… display-rate loops per audit G2 [build film] |
| Centred floating bot | Float `.sequence(FIXED_FLOAT_BEATS).repeating()` y±4px (`:1981`) + shadow `LoopSpec::scale(...).fps(30)` (`:2041`) over breathe/blink | Floats; PSNR crop diff verified | Pass — strongest proof in this part; RM static owed [build] |
| Row hover/selection | Rows `.motion(SNAP)` + hover + press (`:1131-1132`); selection moves on press, fill tweens SNAP | Selection now moves (was static) | Pass in code; film selection [build] |
| Menu open/close | Main-pane menu `enter_snap`+POP (`fixed_overflow_menu:1069-1070`), header … wired (`:1943`); specimen box bars' buttons have **no `on_press`** (`fixed_specimen_bar:2164-2183`) | Main frame smooth-code; specimen bars dead | Partial — wire/de-role specimen bars (SB25) |
| Scroll edge | Hard clip at scroll box, no fade by design (`fixed_scroll_middle:534-545`) | Correct anti-bleed clip; at 800 it cuts mid-row (SB24 space, not fade) | Accept clip; fix space allocation (SB24) |
| New chat press | Press 0.97 SNAP, wired `new_chat` (`:1808`) | Smooth-code | Partial pass pending live film |
| Daemon banner enter | `.transition(enter_rise())` + `.motion(SNAP)` both states (`:1556,1590`) | SETTLE enter (was missing) | Pass in code |
| Search toggle | Field `.transition(enter_snap())` + `.motion(SNAP)` when open (`:1833-1834`) | Enters smoothly (was missing) | Pass in code; open frame owed (SB25) |
| Composer send slot (pane) | Press SNAP + hover, disabled specimen static (`:2113-2115`) | Partial (swap governed by Messages M13) | Partial |

Motion proof **8/10**: float + loops are filmed and crop-verified,
every other inventoried area carries its named token; capped below 9
by RM (static hero unfilmed), scroll/selection/menu live films, and
display-rate avatar loops (audit G2).

### Remaining fixes — Sidebar

- **SB24 [P0][variant]** (SB20 cost, boss 800px flaw, OQ4) Pinned
  Library+Workspace block starves the scroll middle at 800px: Wots is a
  sliver, first bot row half-cut, Chats invisible. Tall proof does not
  cure short-window IA. Fix exact (OQ4 rule): at window heights ≤900px,
  Library+Workspace collapse to **one 32px icon-only row** (5 drawn
  icons, labels on hover/focus tooltip) pinned directly above the daemon
  banner; full labelled rows + section labels restore at ≥1100px. Ship
  the 800px frame proving: Wots label + ≥3 complete bot rows + Chats
  label + ≥1 complete chat row visible, clip only at row boundaries
  (snap the scroll viewport height down to the last complete row), and
  the icon row + banner + Settings + user still pinned below. Rule:
  identity §4 (three zones; primary nav pinned — but the roster is the
  primary job at short heights); `design/done.md` "Craft" (works at all
  widths/heights); identity §5.4 (800px frame); `design/taste.md`
  (one question per screen — roster first).
- **SB15 [P0][variant]** (remainder) Separate snaps still not shipped:
  the menu-states box remains in-scene below a compressed main frame in
  both snaps, and in the 800 snap its menu card still sits across empty
  middle from its open bar (box shrink-hug in code `:2195-2246`
  does not match the captured geometry — the parent column's leftover
  height still stretches it, or the snap predates the hug; either way
  the shipped evidence fails). Fix: main frame alone at 800px + tall;
  menu-states as a separate labelled snap (closed bar, open bar, menu
  card 8px under the button, box hug verified in the image); also wire
  or de-role the specimen bars' overflow buttons (currently
  role+press with no `on_press`, `:2164-2183`) so no dead press ships
  even as furniture. Rule: `design/anti-slop.md` Visual (clipped edges,
  demo data shipped, broken flows); identity §5.4; baseline SB10.
- **SB26 [P1][variant+build]** State/RM proof still code-only for most
  shell states: search-open field, connected banner, delete→Undo strip,
  menu-open in the main pane, and hover/focus on rows/nav are wired /
  tokenned but appear in no shipped frame; RM hero (static, eyes open,
  no float) is unfilmed. Fix [variant]: capture main-pane menu-open +
  search-open frames (or fold into SB15's separate menu snap). Fix
  [build]: film scroll against the pinned footer (hard clip, no fade
  re-added), selection moves, menu/search/banner enters, hero
  breathe+float, and RM-on static avatar crops. Rule:
  `design/motion.md` "Reduced motion"; identity §6 "Motion proof";
  `design/done.md` Craft (every state on every control).
- **SB27 [P2][variant]** Memory icon (SB23) legibility proof: offset
  middle bar is in code (`:586-595`+) but at snap scale the icon still
  reads as a generic list glyph in the pinned rows. Fix: ship a 100%
  crop of the Library block (800 icon-row form under SB24) proving
  layers-not-≡ at production size; if it still reads as ≡, widen the
  middle offset (x=6/w=8) — numbers only, no restyle. Rule:
  `design/tokens.md` "Icons" (one family, recognisable); SB14
  acceptance (mush at 100% fails the item).

### Next Round instruction — Sidebar

1. Apply the OQ4 height rule: ≤900px → Library+Workspace as one 32px icon-only pinned row; ≥1100px → full labelled rows (SB24).
2. Ship main frame alone (800px proving ≥3 bot rows + Chats label + ≥1 chat row, boundary clip only) and menu-states as a separate snap; wire/de-role specimen-bar buttons (SB15).
3. Keep SB21 hero, SB16 row anatomy, SB22 wiring exactly as-is; add search-open/menu-open frames + Memory-icon 100% crop (SB26/SB27).
4. Animation additions are done in code — build film owed: scroll-pin, selection, menu/search/banner enters, hero float, RM static hero (SB26).

---

## Loop status

No part passes (bar: overall ≥8.5, no category <7). Round 5 closes
nearly every *token* debt from round 4 — motion inventories now show a
named SNAP/SETTLE/MORPH/REFLOW/POP token or paced loop on every major
area in every part, and three parts carry boss/designer films at
60/60. What still gates 8.5 is evidence framing and build proof, in
order: (1) separate snaps so production frames stop clipping rows
mid-line (M22, B19, SB15 — the boss's three eyeball flaws with my
refutation recorded for Settings popover occlusion); (2) the three
identity-level decisions already answered in OQ1–OQ4 (focus ring
build-only accepted, Messages clip must-fix variant; Memory B12
**blocks** until hover reveal is built or §4 amended, overlap fixed by
separation not shrinking; Settings group-enter script proof accepted
for variant lock with dedicated tokens field agreed for build;
Sidebar Library pin yields to an icon row at ≤900px heights, never
buried under chats); (3) build films that no harness frame can fake:
`tx.animated()` live mounts, RM on/off crops, real focus rings, live
thinking verb, hover reveal, scroll-pin. Colour discipline holds at
≥8 everywhere with zero §1 violations found; the loop from here is
frames, pins, and proof — every item above names its rule and its
exact fix.
