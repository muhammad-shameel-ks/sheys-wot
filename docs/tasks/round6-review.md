# Round 6 review — identical rubric re-score

Verdict: **PASS Messages A (locked for build); FAIL Memory B, Settings A,
Sidebar.** Bar unchanged: overall ≥8.5 **and** no category below 7, per part
(`docs/research/identity-system.md` §6). Messages reaches 61/70 (8.7) with
every round-5 variant fix shipped (M22 separate main frame, M24 float/caret,
M25 copy) and only build-proof debts carried. Memory, Settings and Sidebar
close their round-5 P0 framing flaws but still ship one variant-frameable
gap each (Memory 800px-width frame, Settings switch track-step proof,
Sidebar Memory-icon crop + specimen-box hug). Remaining fixes continue
round-5 IDs (M13/M16, B12/B17/B20, S23–S25, SB24–SB27) with new IDs B22 /
S26 / SB28, split **[variant]** vs **[build]**, so round 7 can follow blind.

Scope read: `round5-review.md`; `identity-system.md`; `animation-audit.md`;
snaps `docs/review6/variant-{messages-a,memory-b,settings-a,sidebar-a}.png`
+ `-tall` (tall = extra height, not width); winner branches only
(`variant_messages.rs which==1`, `variant_memory.rs which==2`,
`variant_settings.rs which==1`, `variant_sidebar.rs which==1` incl.
`fixed_icon_row` / `fixed_specimen_box`); Shey `design/INDEX.md`,
`psychology.md`, `taste.md`, `brand.md`, `anti-slop.md`, `done.md`,
`tokens.md`, `linear-base.md`, `ideals.md`, `motion.md`, `states.md`.
No other files read.

Evidence limits (bound every score, unchanged from round 5): all snaps are
dark, desktop-wide. No light-mode frame for any part; no ~800px-wide frame
for Messages or Memory (Sidebar's short frame is 800px tall, wide content);
"tall" frames add height only. No hover/focus/pressed/disabled *frame*
exists for any part — judged on code tokens + designer tap films/logs per
brief; live build films owed are listed per part as carried ship gates, not
variant caps. Hard-coded hex in re-checked winner paths: none found.

Motion evidence as given (code tokens + logs): Messages 60/60 animating +
slot cycle wired; Memory 59/60 + tap film of exclusive reveal (#41 on /
#42 off); Settings plain 89/90 avatar-only (first-frame behaviour, audit
§7) + tap film popover open; Sidebar 119/120. Build must still film live
for every part: (1) `tx.animated()` rescue on every poll fold that can
mount animated elements (audit §6 P0-2), entrances on post-first-frame
mounts only; (2) Reduce Motion on/off crops; (3) real neutral `TEXT` focus
rings (§1.5.5) on field/slot/search/pills/switches/rows.

**Boss flaw checks (my own eyes):**
- Messages at 800: **verified clean/complete** — Today, both user pills,
  shey run with all 3 bullets, both relay dividers, clamped mara + Show
  relay, thinking row, composer; shelf below the fold. Bullet gap visible
  (16px slot, dot-edge-to-word 13px in code). Composer default Mic verified.
- Memory: **verified** — #42 carries the SURFACE focused fill with
  Make private / Forget / Show less revealed; #41 shows no actions (its
  body fits, so no pinned Show toggle either); no ghost overlap — #41's
  hairline closes the list and the specimen box sits below in normal flow.
- Sidebar at 800: **verified fixed** — 6 complete bot rows, Chats label +
  5 complete chat rows, clip on a row boundary, compact icon row with
  labels under icons, daemon banner, Settings gear, user row all pinned.
  Specimen box is out of the sidebar (chat pane bottom) but its interior
  is still airy: the right-aligned menu leaves a large empty centre-left
  field. Memory icon **refuted at production size**: in both snaps it
  reads ≡/hamburger-first; the x=6/w=8 offset is code-true but not
  legible at 100% in the shipped frames.
- Settings: **verified** — closed popover in both main frames, summary
  sentence fully readable; switches white-thumb in both states, track
  distinction subtle (rim + thumb position carry it); plain footer clean,
  unclipped; rail icons readable; tall footer mini-bars (Clean/Dirty/
  Saving/Saved, Revert omitted in minis) + open-popover replica specimen.

Cover-the-logo: Messages (relay divider + blobs) and Sidebar (roster blobs
+ centred floating hero) pass; Memory and Settings partially fail, capping
Identity at 7 for those two. Re-colour test: only the relay divider and
floating hero resist a library recolour; the rest is library-shaped and
scored as such. Icons: all drawn `el()` constructions in 16×16 slots,
re-checked (Messages mic/arrow/stop/×, Memory magnifier/kind/stars,
Settings gear/sliders/book/shield/stack/dots/check/×, Sidebar `fixed_icon`
family). No asset is claimed anywhere.

## Open questions — answered one line each

- OQ1 Memory: **Yes — exclusive press reveal locks the variant (honest toggle specimen, tap-filmed #41-on/#42-off, no dimmed fake; no group-hover API exists in the harness), true group hover/focus-within is build debt blocking ship, not lock, and §4 must not be amended to suit the harness.**
- OQ2 Settings: **Yes to both — footer mini-bars without Revert are acceptable variant evidence (Clean/Dirty/Saving/Saved Save-states framed at production size; Revert proven in the pinned main footer, its disabled-in-clean/saved form is build debt), and the dedicated tokens field is build-owned (`main.rs` State) and does not block variant sign-off, but placeholder-as-value + shake-on-mount must never ship.**
- OQ3 Sidebar: **Yes — accept the always-compact icon row for variant lock with build debt noted (no height query exists in State/Rune flex, the 800px P0 is fixed, labels stay under icons; full labelled rows at ≥1100px are a ship requirement once a height query lands).**
- OQ4 Messages: **Not blocked — focus ring and slot derivation (draft/running) are build-only per round-5 OQ1 (no harness helper; a static ring would lie), so Messages locks now and build must film ring + slot swap before ship.**

---

## Messages A — centred notice

Page structure (800 snap + `which==1` code): header 56px [shey blob 28]
"Weekly release notes" / "shey · bob is in this chat too" → hairline →
centred 720px stick-bottom column: Today → short user pill → shey run
(blob 20 + name, lead 15px, 3 bullets, "Worked 14 s · …" meta) → centred
divider `↩ bob messaged you · 09:41` → bob relay → centred divider
`↩ mara messaged you · 09:47` → mara relay clamped + Show relay pill →
long user pill (long token intact) → thinking row (orbit + "Checking the
three indexes · 12 s") → composer pill (field + Mic 36px slot). Specimens
below the fixed-height app frame in tall only: Empty floating bot / slot
frames / Streaming + RM mark / Approval / Paused / Queued / Error.

Credited: M22 **fixed** (app frame is a fixed 800px column child,
`VM_APP_FRAME_H_A`; shelf can no longer compress the transcript — verified
above); M17 proof now visible in the main frame (16px slot, 6px neutral
`TEXT2` dot); M24 **fixed** (Empty = Sidebar's ±4px translate sequence +
ground-shadow scale `.fps(30)`; caret loop `.fps(30)`); M25 variant part
fixed ("Worked 14 s", 13px `TEXT3`); M13/M15/M19/M20/M21 wiring retained
(slot press-cycle MORPH, Show relay in place, approval at transcript
width, specimen buttons toggle visibly).

| Category | Round 5 | Round 6 | Δ |
|---|---|---|---|
| Identity | 9 | 9 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 9 | +1 |
| Minute detail | 7 | 8 | +1 |
| States | 8 | 9 | +1 |
| Motion proof | 8 | 9 | +1 |
| Copy | 8 | 9 | +1 |

**Overall 8.7 — PASS** (61/7; bar 8.5, no category below 7). Delta vs
round 5 +0.7. Every §6 9-line anchor is met on variant evidence: relay
divider + per-wot blobs identify speaker/product (Identity 9); clean tray
of states framed in the shelf (States 9, focus build-only per OQ4);
tokens on every inventoried motion area + 60/60 film + wired slot cycle
(Motion 9, judged on code+logs per brief); copy anchors verbatim incl.
"Worked 14 s" (Copy 9). Minute capped at 8 by evidence limits (no separate
100% crop file, no 800px-width frame, no light frame — see build debts).

**Motion inventory — Messages A:**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit | rotation(1.4).fps(30) + core scale.fps(30) | Smooth, filmed 60/60; RM film [build] |
| Streaming caret | opacity loop .fps(30) (M24) | Paced, no longer display-rate |
| Message/relay enter | enter_rise() transitions | Code smooth; live mounts [build] |
| Approval/paused enter | enter_snap() | Code smooth; live film [build] |
| Composer slot swap | keyed-by-state .motion(MORPH) + scale/opacity MORPH press 0.97, cycles Mic→Send→Stop | Wired + tap-proven; derivation [build] |
| Empty floating bot | ±4px sequence 2.4s + shadow scale.fps(30) over breathe | Unified with Sidebar SB21 |
| Hover/press buttons | vm_a_button SNAP + press 0.97 | Smooth-code |

Motion proof **9/10** on code+logs: no inventoried area is dead, instant
or unpaced in the variant; the only gaps are live-mount/RM films, which
are build ship gates (below), not harness-provable.

**Locked for build — Messages A.** No variant fixes remain. Build debts
carried (ship blockers, not variant blockers):
- **M13 [build]** neutral `TEXT` focus ring offset 2px on field + 36px
  slot (SNAP step); slot state derived from draft/running (typed→Send,
  running→Stop), filmed empty→typed→running. Rule: `design/tokens.md`
  contrast floor + State colors; identity §1.5.5.
- **M16 [build]** live thinking verb + elapsed from the run-status event
  (never the baked specimen string); orbit RM on/off crops; `tx.animated()`
  live-mount enters (message/relay/row). Rule: `design/motion.md` Reduced
  motion; `design/psychology.md` honesty line.
- **M25b [build]** elapsed always formatted `Worked 14 s · …` from the run
  event. Rule: identity §5.2 numbers (one locale).

---

## Memory B — compact hairline rows

Page structure (plain + tall snaps, `which==2`): header [owner blob 28]
"Memory" 24px / "Launch Bot · private unless marked shared" + search pill
→ 4-segment filter track (All facts, sliding raised pill) → hairline rows:
kind chip · stars · #id · Shared · #tags → body 14px (#42 expanded +
revealed on SURFACE fill with Make private/Forget/Show less; #41 collapsed,
actions hidden; #43 Preference clamped with long URL whole + Show all
pinned; #7 Forgotten + Undo pinned; #9 collapsed) → below the list in
normal flow, bordered "State frames — specimen only" box: focused-search
pill + Empty (56px floating bot, centred group) / No results / Error /
Loading (real-shape skeleton) tiles replacing the list in the real page.

Credited: B19 **fixed** (no fade in B frame, hard clip on the hairline
after #41, box in flow below — verified, no ghost); B21 **fixed** (Empty
hero 56px, centred face+name+guide+action group — verified in both snaps);
B12 specimen part **fixed honestly** (exclusive press toggle on meta/body,
revealed row = one SURFACE step, Show all/less + Undo pinned, tap film
#41-on/#42-off; `row_b` doc states no group-hover API exists and nothing
is faked); B10/B11/B16/B18 retained (segment filter, tiles replace list,
real-shape skeleton, REFLOW expand). Open: B17 800px-width frame still
missing — both snaps are wide desktop.

| Category | Round 5 | Round 6 | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 9 | +1 |
| Minute detail | 6 | 7 | +1 |
| States | 7 | 8 | +1 |
| Motion proof | 8 | 8 | 0 |
| Copy | 8 | 8 | 0 |

**Overall 7.9 — FAIL** (55/7; bar 8.5). Delta vs round 5 +0.5. Identity
stays capped at 7 by design (header blob + hero float only; the list
itself is library-shaped neutral rows, cover-the-logo partial). Minute
rises on the overlap/Empty fixes but stays at 7 while the required
~800px-width proof (B17) is absent. Motion stays 8: tokens complete and
tap-filmed, but true hover/focus reveal, real search focus and RM/live
films are all still build-only.

**Motion inventory — Memory B:**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | enter_snap + enter_delay(idx*0.03), REFLOW container | Code smooth; post-first-frame film [build] |
| Filter selection | single-key sliding pill, REFLOW+SNAP | Slides, filmed |
| Show all/less expand | REFLOW row height change | No instant swap; film [build] |
| Forget → Undo | bottom enter_snap, Undo quiet_button press | Fades, no cut |
| Reveal (B12 specimen) | exclusive press toggle, row REFLOW + SURFACE fill step | Tap-filmed #41/#42; true hover [build] |
| Skeleton pulse | opacity loop .fps(30), real row shapes | Pulsing; RM static film [build] |
| Empty bot float | ±4px sequence 2.4s at 56px over breathe | Filmed 59/60 |
| Search focus | specimen pill step only (:577-585 class) | Real ring [build] |

Motion proof **8/10**: every inventoried area carries a named token and
the reveal is tap-proven as a specimen toggle; capped by hover/RM/live
proof that the harness cannot supply.

### Remaining fixes — Memory B

- **B17 [P1][variant]** ~800px-wide frame still missing (required rounds
  4–5): capture one frame proving header wrap + search shrink/full-width,
  segment labels fit, #43's long URL token intact or wrapped whole, no
  horizontal overflow. Code wrap exists (`flex_wrap`, `min_w(0)`) but
  §5.4 evidence is the captured frame. Rule: `design/done.md` Craft
  (all widths, 200% text); identity §5.4.
- **B12 [P1][build]** (OQ1) true group hover/focus-within reveal
  (share/Forget, 150ms SNAP opacity; Show all/less + Undo stay pinned)
  plus **B20 [build]** real search focus ring + RM/post-first-frame
  films. Ship blockers, not variant blockers per OQ1. Rule: identity §4
  Memory; `design/tokens.md` contrast floor; `design/motion.md` Reduced
  motion.

### Next Round instruction — Memory B

1. Ship the ~800px-wide frame (B17) as the only variant change; keep
   B12 press-reveal specimen, B19 flow separation, B21 centred Empty,
   skeleton and segment wiring exactly as-is.
2. Build-proof owed before ship (do not fake in variant): B12/B20 above.

---

## Settings A — reference modal shell

Page structure (plain + tall snaps, `which==1`): left rail 200px (General
selected raised pill, Basics/Learning/Guard/Compaction/Embeddings, drawn
16px icons) → hairline → right pane scroll: "Settings" + × → Basics card
(Default model + Default wot label-above pills, **closed** popover,
summary sentence fully readable; Effort High; Approval Auto) → Learning
(Passive ON, Embeddings OFF) → Guard (Stuck ON; Max run tokens field +
red inline error) → Compaction (Auto/Shake/Snap/Summary; long summary
model truncating) → specimen box in tall only (open-popover replica,
ON/OFF switches at 100%, footer mini-bars) → pinned footer (Unsaved
changes · Revert · Save white pill, unclipped in both snaps).

Credited: S22 **fixed as framed evidence** (closed-popover main frames +
four labelled footer mini-bars at production pill sizes in tall; OQ2
accepts minis without Revert); S24 code part fixed (rim = TEXT2 strip
x=6/w=34/y=1 on ON, specimen ON/OFF pair at 100% in tall — but see S26:
main-row track step still subtle); S20 retained (popover width from pill
column, flow immobile, open replica in tall tap-filmed); S13/S21 tokens
retained (MORPH absolute-x thumb, SNAP segments, enter_snap groups,
paced Saving pulse). Still open by design: S23 tokens placeholder +
mount shake (build), S25 focus/disabled-dropdown proof (build).

| Category | Round 5 | Round 6 | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 9 | +1 |
| Minute detail | 6 | 7 | +1 |
| States | 7 | 8 | +1 |
| Motion proof | 7 | 8 | +1 |
| Copy | 8 | 8 | 0 |

**Overall 7.9 — FAIL** (55/7; bar 8.5). Delta vs round 5 +0.6. Identity
is capped at 7 by identity design itself (global Settings carries no
signature colour; cover-the-logo can only partially pass on the reference
shell + Default-wot mini-blob), so 8.5 requires near-perfect elsewhere;
Minute (7) is held by the subtle ON/OFF track step in the main rows and
the in-frame placeholder-as-value tokens field (build-owned, S23).

**Motion inventory — Settings A:**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Group enter | enter_snap + delay idx*0.03 | Code smooth; first-frame instant in harness, live film [build] |
| Segment/rail selection | .motion(SNAP) + press | Tweens 150–200ms |
| Switch slide | MORPH track + absolute-x thumb 3↔23px | Tweens on transform; thumb crop [build] |
| Dropdown open/close | menu enter_snap, chevron SNAP rotate | Tap film popover open credited |
| Save cycle | Saving… opacity .fps(30) at fixed 104px, saved check enter_snap | Alive; framed in minis |
| Tokens invalid | error enter_snap; shake on mount | Trigger fix [build] (S23) |

Motion proof **8/10** on code+logs: every area tokenned and tap-filmed
at designer level; capped by live/RM films and boss-film absence.

### Remaining fixes — Settings A

- **S26 [P2][variant]** (S24 remainder) ON/OFF track distinction in the
  main rows is still subtle in both snaps — reads mainly by thumb
  position + rim lightening. Fix: strengthen the ON track one lightness
  step within the neutral §3.8 range (rim stays x=6/w=34), and ship a
  100% greyscale crop of one ON + one OFF main-row switch proving
  distinction beyond thumb position. Rule: identity §3.8 + §5.3
  (on/off distinguishable in greyscale); `design/ideals.md` Switch.
- **S23 [P1][build]** (OQ2) dedicated numeric tokens field in `main.rs`
  with a real comma-grouped value; shake on invalid submit/edit-exit
  only (RM: crossfade); placeholder never styled as a value. Rule:
  `design/states.md` Errors; `design/psychology.md` honesty line.
- **S25 [P2][build]** neutral focus rings on pills/segments/switches/
  rail, disabled dropdown specimen, live group-enter + RM films via
  `tx.animated()`. Rule: `design/tokens.md` contrast floor; `design/done.md`.

### Next Round instruction — Settings A

1. One-step ON-track strengthening + greyscale ON/OFF crop (S26); keep
   closed-popover default, mini-bars, rim geometry and all S21 tokens.
2. Build-proof owed: S23 tokens field, S25 focus films (do not fake).

---

## Sidebar — current-fixed (which==1)

Page structure (800 + tall snaps): fixed top (+ New chat white pill |
search circle) → scrolling middle (Wots label + New wot; 6 uniform bot
rows avatar 28, first selected; Chats label + h34 rows with @tag, first
selected with ×) clipping on a row boundary → pinned footer (hairline ·
compact 5-cell icon row Memory/Skills/MCP/Jobs/Secrets with labels under
icons · daemon banner · Settings gear row · user row). Right pane:
header [blob 28] Launch Bot / Running · @launch-bot + … → centred
floating hero (56px + shadow + name + guide) → composer (disabled slot)
→ specimen box at pane bottom (closed bar / search-open field / open bar
+ menu card). Tall proves 32 chats, same pinned footer.

Credited: SB24 **fixed at 800** (icon row replaces ~228px labelled block;
verified 6 bots + 5 chats complete, boundary clip — the roster wins at
short height; always-compact mechanism honestly documented, OQ3);
SB15 sidebar half fixed (specimen box out of the sidebar column — roster
gets full height; de-roled specimen overflow buttons, SB25); SB16/SB21/
SB22 retained (row anatomy, floating hero, wired selection/delete-Undo/
menu/Retry/search toggles); SB27 code part done (middle bar x=6/w=8) but
legibility refuted in frames (above). Open: full labelled rows at tall
(build height query, OQ3); connected-banner frame; specimen-box hug.

| Category | Round 5 | Round 6 | Δ |
|---|---|---|---|
| Identity | 9 | 9 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 7 | 8 | +1 |
| Minute detail | 5 | 7 | +2 |
| States | 6 | 7 | +1 |
| Motion proof | 8 | 8 | 0 |
| Copy | 7 | 7 | 0 |

**Overall 7.7 — FAIL** (54/7; bar 8.5). Delta vs round 5 +0.6. Minute
jumps on the boundary-clip fix but is capped at 7 by the ≡-like Memory
icon at production size and the airy specimen-box interior. States at 7:
menu-open + search-open now framed (specimen), but connected banner and
delete→Undo still live only in code. Motion stays 8 (119/120 film, float
verified; RM/live films build-only).

**Motion inventory — Sidebar (which==1):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | avatar() loops every row | Smooth; filmed 119/120 |
| Floating hero | ±4px repeating sequence + shadow scale.fps(30) | Strongest proof; RM static [build] |
| Row hover/selection | .motion(SNAP) + hover + press, fill moves | Code pass; selection film [build] |
| Menu open (main pane) | enter_snap+POP under header … | Code pass; specimen frames shipped |
| Search open | field enter_snap + SNAP | Framed in specimen box |
| Icon-row cells | hover_fill + press 0.97 SNAP, page switch on press | Wired; film [build] |
| Banner enter | enter_rise + SNAP both states | Code pass; connected frame owed |
| Scroll edge | hard clip at row boundary, no fade | Correct; boundary proven at 800 |

Motion proof **8/10**: float + loops filmed, every area tokenned;
capped by RM-on static hero and live selection/scroll films.

### Remaining fixes — Sidebar

- **SB27 [P2][variant]** (SB24 remainder) Memory icon still reads ≡ at
  100% in both shipped icon rows. Fix: ship a 100% crop of the icon row;
  if still ≡, widen the middle offset further (numbers only, e.g.
  x=7/w=6 — no restyle). Rule: `design/tokens.md` Icons (recognisable,
  one family); SB14 acceptance (mush at 100% fails).
- **SB28 [P2][variant]** (SB15 remainder) Specimen box interior is airy:
  full pane width with the menu card right-aligned leaves a large empty
  centre-left field in both snaps. Fix: hug the box to its content
  (max width ≈ menu/bar content) so the evidence frame has no void;
  keep bars de-roled and menu 8px under the open bar. Rule:
  `design/anti-slop.md` Visual (demo furniture must not misread as
  shipped layout); identity §5.4.
- **SB26 [P2][variant+build]** framed-evidence remainder: add a
  connected-banner specimen frame (Retry flip already coded, SB22) to
  the specimen box — one line, §5.4 success state. Build half: film
  scroll-pin, selection, menu/search/banner enters, hero float, RM
  static hero; full labelled Library/Workspace rows ≥1100px once a
  height query exists (SB24 build half, OQ3). Rule: `design/motion.md`
  Reduced motion; `design/done.md` Craft (every state, all heights).

### Next Round instruction — Sidebar

1. Icon-row 100% crop (+ middle-bar widening only if still ≡, SB27);
   hug specimen box width (SB28); add connected-banner specimen (SB26).
2. Keep SB24 always-compact icon row, SB21 hero, SB16 anatomy and all
   SB22 wiring exactly as-is. Build-proof owed: SB26 films + height
   query for full rows at tall (OQ3 — ship requirement, not lock blocker).

---

## Loop status

One part passes and locks: **Messages A (8.7)** — round-7 work there is
build proof only (M13 focus/slot-derivation film, M16 live verb + RM +
`tx.animated()` mounts), listed as ship gates in its section. The three
FAIL parts all closed their round-5 P0 flaws (Memory ghost overlap,
Settings unreadable summary + unframed footer states, Sidebar 800px
starvation) and fail on narrower, named remainders: Memory B17
800px-width frame (identity-capped at 7 by design, so 8.5 also needs the
build films to land), Settings S26 greyscale switch proof (Identity 7
structural cap likewise), Sidebar SB27/SB28/SB26 icon-crop, specimen hug
and connected-banner frame. OQ1–OQ4 are answered above: press-reveal,
footer minis, always-compact icon row and build-only focus/slot proofs
all lock their variants without faking harness-impossible states — but
none of them ships until build films the real hover/focus reveal, focus
rings, live verbs/tokens field, RM branches, `tx.animated()` mounts and
the height query. Colour discipline holds at 8 everywhere with zero §1
violations in winner paths; the loop from here is three small variant
frames plus build proof, in that order.
