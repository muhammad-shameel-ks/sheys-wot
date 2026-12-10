# Round 7 review — final re-score (Memory, Settings, Sidebar)

Verdict: **FAIL Memory B, FAIL Settings A, FAIL Sidebar** — all three ship
exactly the variant frames round 6 ordered (B17 800px-wide frame, S26 switch
track-step + greyscale crop, SB27 icon crop + SB28 specimen hug + SB26
connected-banner specimen), and every boss-eyeball claim verifies in the
frames, but the honest totals (56 / 57 / 56 of 70) stay below the 8.5 bar
(60/70, no category below 7): Memory and Settings are identity-capped at 7
by design, Colour holds at 8 everywhere, and the categories round 6 scored
8 (States, Motion, Copy) earn no new points without new evidence — the
remaining gaps are build-proof films and two minute copy/type items on
Sidebar, listed per part. No score was raised to reach the bar.
**Messages A lock stands** (see below); it was not re-scored.

Scope read (only these): `round6-review.md`; `identity-system.md`;
`animation-audit.md`; snaps `docs/review7/variant-memory-b.png`,
`variant-memory-b-800w.png`, `variant-memory-b-tall.png`,
`variant-settings-a.png`, `variant-settings-a-tall.png`, `switch-crop.png`,
`variant-sidebar-a.png`, `variant-sidebar-a-tall.png`, `icon-row-crop.png`;
winner branches only (`variant_memory.rs which==2`,
`variant_settings.rs which==1`, `variant_sidebar.rs which==1` incl.
`fixed_icon_row` / `fixed_icon` / `fixed_specimen_box`); Shey
`design/INDEX.md`, `psychology.md`, `taste.md`, `brand.md`, `anti-slop.md`,
`done.md`, `tokens.md`, `linear-base.md`, `ideals.md`, `motion.md`,
`states.md`. No other files read. Messages unchanged verified by commit
file names only: round-7 commit `ebdfdd2` ("Round 7 clamp switch icon
evidence") touches `variant_memory.rs`, `variant_settings.rs`,
`variant_sidebar.rs` — no `variant_messages.rs`. **Messages A (8.7, locked
round 6) stands; its build debts (M13 focus/slot film, M16 live verb + RM +
`tx.animated()`) remain ship gates, not re-opened here.**

Evidence limits (unchanged, bound every score): all snaps dark, desktop
wide (plus Memory 800px-wide and two 100% crops). No light-mode frame for
any part; no ~200%-text frame. No hover/focus/pressed/disabled *frame*
exists for most controls — judged on code tokens + tap films/logs per
brief, as round 6. Hard-coded colour in winner paths: one documented
exception on Settings (below); none on Memory/Sidebar.

Motion evidence as given (logs, credited as round 6): Memory video 59/60
animating; Settings tap film 107/107 frames with thumb caught mid-slide;
Sidebar video 149/150. Switch contrasts measured by builder (WCAG):
thumb `TEXT #f7f7f7` vs ON `#5a5a5a` 6.4:1, vs OFF `SURFACE2 #1e1e1e`
15.6:1 — both ≥ the §3.8 ≈5:1 floor, recomputed arithmetic agrees.

**Boss flaw checks (my own eyes, all three verified):**
- Memory 800w: **verified** — header + search fit, segment labels fit, no
  horizontal overflow; #43 is exactly 3 lines, the long URL hard-breaks
  inside the row (line 1 ends `…/01234567`, line 2 opens
  `89abcdef01234567/scratch-debugxy …`), token characters intact, Show
  all pinned. Code: budget `min(980,800)−48 = 752`, `752/(0.55×14) = 97`
  chars/line ×3 = 291 (`clamp_budget_chars`, `variant_memory.rs:149-154`).
- Switch greyscale crop: **verified** — ON track mid-grey (`#5a5a5a`) vs
  OFF track near-black (`SURFACE2`), distinction clear beyond thumb
  position; lighter top rim visible on ON. Same step readable in the
  main rows (Passive/Stuck ON grey, Embeddings OFF dark).
- Icon-row crop: **verified** — all five icons instantly readable at
  100%: Memory = layered diamond sheets (top diamond over two wider V
  sheets, `variant_sidebar.rs:657-745`), Skills star badge, MCP plug,
  Jobs clock, Secrets key. No ≡ remains. At production sidebar size the
  labels under the icons carry the rest, as designed.

Cover-the-logo: Sidebar passes (roster blobs + centred floating hero);
Memory and Settings partially fail (header/hero blob and Default-wot
mini-blob only), capping Identity at 7 for those two — by design (§2
checklist: Memory header A+B, rows neutral; global Settings no signature
colour at all). Re-colour test: only the blobs/floating hero resist a
library recolour; the rest is library-shaped and scored as such. Icons:
all drawn `el()` constructions in 16×16 slots (Memory magnifier/kind/
stars, Settings gear/sliders/book/shield/stack/dots/check, Sidebar
`fixed_icon` family incl. redrawn Memory). No asset is claimed anywhere.

## Open questions — answered one line each

- Switch token law (Settings): **Exception granted for the variant — no
  main token sits between `BORDER3 #3d3d3d` and `TEXT2 #a3a3a3`, `TEXT2`
  as a track would break the ≥5:1 thumb floor, and `#5a5a5a`/`#616161` are
  documented neutral §3.8 steps (`variant_settings.rs:478-494`); build
  must promote them to a named token, and Colour stays capped at 8 until
  then. Rule: `design/tokens.md` (tokens, never hard-coded).**
- Build debts (all parts): **Carried, not variant blockers — no fake
  hover/focus/measured-clamp specimens are wanted — but they are score
  blockers: States/Motion/Minute stay at 8 until build films them,
  because the 8.5 bar is scored on evidence, and two parts have no
  Identity headroom to absorb 8s (Messages locked at 8.7 in round 6
  because Identity 9 let build-only items ride at 9 on code+film proof).**

---

## Memory B — compact hairline rows

Page structure (plain + 800w + tall snaps, `which==2`): header [owner blob
28] "Memory" 24px / "Launch Bot · private unless marked shared" + search
pill → 4-segment filter track (All facts, sliding raised pill) → hairline
rows: kind chip · stars · #id · Shared · #tags → body 14px (#42 expanded +
revealed on SURFACE fill with Make private / Forget / Show less; #41
collapsed, actions hidden; #43 Preference clamped to 3 lines with long
URL + Show all pinned; #7 Forgotten + Undo pinned; #9 collapsed) → in the
plain 800px-height frame the list hard-clips on the hairline after #41
and the bordered "State frames — specimen only" box sits below in normal
flow (focused-search pill + Empty / No results / Error / Loading tiles
replacing the list in the real page); tall and 800w frames show all five
rows before the box.

Credited: B17 **fixed** (800w frame shipped; header/segments fit, #43
exactly 3 lines at both widths, URL whole on line 1 wide / hard-broken
inside the row at 800w, no overflow — verified above; clamp budget now
the narrower tier `min(980,800)−48`, code comment honest that a measured
clamp is build debt); B19/B21/B12-specimen retained (no ghost overlap,
Empty hero 56px centred group, exclusive press reveal tap-filmed round 6,
Show all/less + Undo pinned).

| Category | Round 6 | Round 7 | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 9 | 9 | 0 |
| Minute detail | 7 | 8 | +1 |
| States | 8 | 8 | 0 |
| Motion proof | 8 | 8 | 0 |
| Copy | 8 | 8 | 0 |

**Overall 8.0 — FAIL** (56/7; bar 8.5 = 60/70, no category below 7 — floor
met). Delta vs round 6 +0.1 (one category point). Minute rises on B17
alone and stops at 8: the clamp is still a width-budget stand-in holding
3 lines only at the two framed tiers (unproven below 800px and at 200%
text, `design/done.md` Craft), and no light frame exists — the same caps
that held Messages Minute at 8 in its passing round. States/Motion/Copy
earn nothing new: round 7 shipped no new state, motion or copy evidence
(the 59/60 loop video is the same proof round 6 credited), and the true
hover/focus reveal, real search ring and RM/live films are build-only
(OQ1). Identity 7 is structural (header blob + Empty hero only; the list
is library-shaped neutral rows by §2 design), so 8.5 was never reachable
on variant evidence alone — it needs the build films below to land at 9
in States/Motion, plus a measured clamp to free Minute.

**Motion inventory — Memory B:**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | enter_snap + enter_delay(idx*0.03), REFLOW container | Code smooth; post-first-frame film [build] |
| Filter selection | single-key sliding pill, REFLOW+SNAP | Slides, filmed |
| Show all/less expand | REFLOW row height change | No instant swap; film [build] |
| Forget → Undo | bottom enter_snap, Undo quiet_button press | Fades, no cut |
| Reveal (B12 specimen) | exclusive press toggle, row REFLOW + SURFACE fill step | Tap-filmed #41/#42; true hover [build] |
| Skeleton pulse | opacity loop .fps(30), real row shapes | Pulsing in 59/60 video; RM static film [build] |
| Empty bot float | ±4px sequence 2.4s at 56px over breathe | Filmed 59/60 |
| Search focus | specimen pill step only | Real ring [build] |

Motion proof **8/10**: unchanged — every area tokenned, loops filmed,
reveal tap-proven as a specimen toggle; capped by hover/RM/live proof
the harness cannot supply.

### Remaining fixes — Memory B

- **B17b [P1][build]** measured 3-line clamp against the real row width
  (all widths incl. <800px and 200% text; long-token wrap whole-or-break
  decided by the measured layout, not the 291-char budget). Rule:
  `design/done.md` Craft (all widths, 200% text); identity §5.4.
- **B12 [P1][build]** true group hover/focus-within reveal (share/Forget,
  150ms SNAP opacity; Show all/less + Undo stay pinned) + **B20 [build]**
  real search focus ring, RM on/off crops, post-first-frame enter films
  via `tx.animated()`, and one light-mode frame. Ship blockers, not
  variant blockers (OQ1). Rule: identity §4 Memory; `design/tokens.md`
  contrast floor; `design/motion.md` Reduced motion.

### Next Round instruction — Memory B

1. **Build-proof round only — no variant redesign.** Land B17b (measured
   clamp), B12/B20 (hover/focus reveal, search ring, RM + live-enter
   films, light frame); keep B19 flow separation, B21 centred Empty,
   skeleton, segment wiring and the B17 budget behaviour at the framed
   widths exactly as-is.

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
changes · Revert · Save white pill, unclipped in both snaps). Greyscale
switch crop ships separately.

Credited: S26 **fixed** (ON track strengthened one lightness step to
A-only `#5a5a5a`, rim geometry x=6/w=34 unchanged, main-row ON/OFF now
readable in both snaps and in the greyscale crop beyond thumb position;
measured thumb contrast 6.4:1 ON / 15.6:1 OFF — exception judged above);
switch slide now tap-filmed (107/107, thumb mid-slide — the round-6
"thumb crop [build]" gap); S22/S20/S13/S21 retained (closed-popover main
frames, footer mini-bars Clean/Dirty/Saving/Saved, popover width from
pill column, MORPH absolute-x thumb 3↔23px, SNAP segments, paced Saving
pulse). Still open by design: S23 tokens placeholder + shake-on-mount
(build), S25 focus/disabled-dropdown proof (build).

| Category | Round 6 | Round 7 | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 9 | 9 | 0 |
| Minute detail | 7 | 8 | +1 |
| States | 8 | 8 | 0 |
| Motion proof | 8 | 9 | +1 |
| Copy | 8 | 8 | 0 |

**Overall 8.1 — FAIL** (57/7; bar 60/70, floor met). Delta vs round 6
+0.3. Minute rises on S26 and stops at 8: the in-frame tokens field still
shows placeholder-as-value (`120,000` in `TEXT`,
`variant_settings.rs:789`) beside a "must be a whole number" error for a
value that reads as valid — the round-6 minute cap remainder, build-owned
(S23) but visible in the shipped frame. Motion rises to 9 on the new
tap film: every inventoried area is now filmed or tokenned (switch slide
proven mid-flight, dropdown open tap-filmed round 6, save pulse framed),
with live group-enter/RM films build gates per the Messages precedent.
Colour stays 8 under the token exception (hard-coded A-only hex,
promote-to-token owed). Identity 7 is structural for global Settings
(reference shell + Default-wot mini-blob only), so 8.5 needs the build
items below to free Minute/Copy/States at once.

**Motion inventory — Settings A:**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Group enter | enter_snap + delay idx*0.03 | Code smooth; live film [build] |
| Segment/rail selection | .motion(SNAP) + press | Tweens 150–200ms |
| Switch slide | MORPH track + absolute-x thumb 3↔23px, press 0.97 | **Tap film 107/107, thumb mid-slide** |
| Dropdown open/close | menu enter_snap, chevron SNAP rotate | Tap film popover open credited |
| Save cycle | Saving… opacity .fps(30) at fixed 104px, saved check enter_snap | Alive; framed in minis |
| Tokens invalid | error enter_snap; shake on mount | Trigger fix [build] (S23) |

Motion proof **9/10** on code+logs: no inventoried area is dead, instant
or unpaced in the variant, and the one area round 6 could not prove
(thumb travel) is now filmed; RM/live films remain build ship gates.

### Remaining fixes — Settings A

- **S23 [P1][build]** dedicated numeric tokens field in `main.rs` State
  with a real comma-grouped value; shake on invalid submit/edit-exit only
  (RM: crossfade); placeholder never styled as a value. This also clears
  the Copy cap (error text contradicting a valid-looking value). Rule:
  `design/states.md` Errors; `design/psychology.md` honesty line.
- **S26b [P2][build]** promote `SWITCH_ON_TRACK_A #5a5a5a` /
  `SWITCH_ON_TRACK_HOVER_A #616161` to named main tokens (same values,
  contrast re-measured ≥5:1 both states). Rule: `design/tokens.md`
  (no hard-coded values in components); identity §3.8.
- **S25 [P2][build]** neutral focus rings on pills/segments/switches/
  rail, disabled-dropdown specimen, live group-enter + RM films via
  `tx.animated()`. Rule: `design/tokens.md` contrast floor;
  `design/done.md` Craft.

### Next Round instruction — Settings A

1. **Build-proof round only — no variant redesign.** Land S23 (real
   tokens field), S26b (promote switch tokens), S25 (rings, disabled
   specimen, RM/live films); keep closed-popover default, mini-bars, rim
   geometry, `#5a5a5a` values and all S21 tokens exactly as-is.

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
→ specimen box docked at pane bottom-left, hugging its content (closed
bar / search-open field / open bar + menu card 8px beneath it / green-dot
"Daemon connected" line). Tall proves 32 chats, same pinned footer.

Credited: SB27 **fixed** (Memory icon redrawn as layered diamond sheets;
100% crop verified — all five icons clear, no ≡; production frames carry
labels under icons); SB28 **fixed** (specimen box `w(360)`, left-docked
under the composer — the full-pane-width void beside the right-aligned
menu is gone in both snaps); SB26 variant part **fixed** (connected
banner framed in the specimen box beside the offline "Daemon not
reachable · Retry" banner in the pinned footer — §5.4 success state now
has a frame); SB24/SB21/SB16/SB22 retained (800px boundary clip, floating
hero, row anatomy, wired selection/menu/search/Retry toggles).

| Category | Round 6 | Round 7 | Δ |
|---|---|---|---|
| Identity | 9 | 9 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 8 | 0 |
| Minute detail | 7 | 8 | +1 |
| States | 7 | 8 | +1 |
| Motion proof | 8 | 8 | 0 |
| Copy | 7 | 7 | 0 |

**Overall 8.0 — FAIL** (56/7; bar 60/70, floor met — Copy 7 is the
floor). Delta vs round 6 +0.3. Minute rises on SB27+SB28 (both round-6
caps shipped) and stops at 8: the icon-row labels under the icons are
11px reading text (`fixed_icon_row`, `body(11.0, 500.0)`) — a §5.2 FAIL
line (no reading text below 13px; 11px is the chart-axis exception only),
so §5.1–5.3 cannot all PASS as the 9-anchor requires. States rises on
SB26 (both banner states framed) and stops at 8: delete→Undo and
hover/focus still live only in code. Components stays 8 — SB27 was
assigned to Minute in round 6 and is not double-counted here; the active
icon-cell state and Undo remain unframed. Motion stays 8 (149/150 proves
the loops, same proof class as round 6's 119/120; selection/scroll/RM
films are build). Copy stays 7, unchanged: the same destination is
"MCP" in the icon row and "MCP servers" in the overflow menu — one verb
per destination, everywhere (`design/taste.md` consistency doc).

**Motion inventory — Sidebar (which==1):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | avatar() loops every row | Smooth; filmed 149/150 |
| Floating hero | ±4px repeating sequence + shadow scale.fps(30) | Strongest proof; RM static [build] |
| Row hover/selection | .motion(SNAP) + hover + press, fill moves | Code pass; selection film [build] |
| Menu open (main pane) | enter_snap+POP under header … | Code pass; specimen frames shipped |
| Search open | field enter_snap + SNAP | Framed in specimen box |
| Icon-row cells | hover_fill + press 0.97 SNAP, page switch on press | Wired; film [build] |
| Banner enter | enter_rise + SNAP both states | Both states now framed |
| Scroll edge | hard clip at row boundary, no fade | Correct; boundary proven at 800 |

Motion proof **8/10**: float + loops filmed, every area tokenned, both
banner states framed; capped by RM-on static hero and live
selection/scroll films.

### Remaining fixes — Sidebar

- **SB29 [P2][variant]** icon-row labels at 11px break the reading-text
  floor. Fix: 13px labels (widen sidebar cells / trim row gaps so
  "Secrets" still fits at 13px in a 5-cell row) — numbers only, keep
  SB27 icon geometry and the h44 boundary tune. Rule: identity §5.2
  (no reading text below 13px); `design/tokens.md` Type.
- **SB30 [P2][variant]** one name per destination: icon row "MCP" vs
  menu "MCP servers". Fix: pick one term and use it in both places.
  Rule: `design/taste.md` consistency doc (same action, same word);
  identity §6 Copy anchor.
- **SB26b [P2][build]** live films: scroll-pin at 800, selection, menu/
  search/banner enters, delete→Undo, hero float, RM static hero; full
  labelled Library/Workspace rows ≥1100px once a height query exists
  (SB24 build half, round-6 OQ3 — ship requirement). Rule:
  `design/motion.md` Reduced motion; `design/done.md` Craft (every
  state, all heights).

### Next Round instruction — Sidebar

1. Two minute variant fixes only: SB29 (13px icon labels, fit proven in
   frame) and SB30 (one MCP term); keep SB27 diamond-sheet icons, SB28
   hugged specimen box, SB24 icon row, SB21 hero and all SB22 wiring
   exactly as-is.
2. Build-proof owed: SB26b films + height query (do not fake either).

---

## Loop status

**Messages A remains locked at 8.7** (round-6 PASS; round-7 commit file
names confirm `variant_messages.rs` untouched, not re-scored). The three
re-scored parts all closed their round-6 variant remainders — Memory
800w frame + clamp tier, Settings switch step + greyscale crop + tap
film, Sidebar icon redraw + specimen hug + connected specimen — and
rise only +1/+2/+2 points, to 8.0 / 8.1 / 8.0, because the honest caps
that remain are structural or build-bound: Identity 7 by design on
Memory/Settings (no headroom to absorb 8s, unlike Messages), Colour 8
everywhere (dark-only evidence; Settings additionally under the granted
A-only token exception), and States/Motion/Copy at 8/9/8, 8/8/8, 8/7
with no new evidence to lift them. The next round is therefore not a
redesign round: Memory and Settings need build proof only (measured
clamp, real tokens field, promoted switch tokens, focus rings, RM/live
films, light frames), Sidebar needs those films plus two minute variant
fixes (13px icon labels, one MCP term). Colour discipline holds with
zero §1 violations in winner paths — the single hard-coded hex pair is
the documented, contrast-measured Settings exception above, judged
acceptable for the variant and owed as a token at build.
