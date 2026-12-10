# Round 3 review — identical rubric re-score vs round3 baseline

Verdict: **FAIL all four parts.** Pass bar (unchanged): overall ≥8.5 **and** no
category below 7, per part (`docs/research/identity-system.md` §6). Every part
improves over baseline and every part still fails the bar, most categories
included. Remaining fixes below continue baseline IDs (M1–M10, B1–B9, S1–S10,
SB1–SB10 in `round3-baseline-review.md`) so the next designer round can follow
blind.

Scope read: `round3-baseline-review.md` (rubric + prior IDs), `identity-system.md`
(§1 law, §2 signatures, §3 components, §5 checklist, §6 rubric; refs 1–3),
`round2-review.md` (skimmed), `animation-audit.md`, `grok-chat.md`,
`linear-app.md`; snaps `docs/review3/variant-{messages-a,memory-b,settings-a,sidebar-a}.png`;
frames `docs/review3/frames/{msg-01,msg-02,msg-03,think-01,think-03}.png`; winner
branches only (`variant_messages.rs which==1`, `variant_memory.rs which==2`,
`variant_settings.rs which==1`, `variant_sidebar.rs which==1` incl.
`sidebar_current_fixed`/`fixed_*`); Shey `design/INDEX.md`, `psychology.md`,
`taste.md`, `brand.md`, `anti-slop.md`, `done.md`, `tokens.md` (color/states),
`linear-base.md`, `ideals.md`, `motion.md`, `states.md`. No other files read.

Evidence limits (bound every score): all snaps are dark, desktop-wide. No light
mode, 375/768px, 200%-text, hover, focus, pressed or disabled frame exists for
any part; only Messages has video. Per `design/done.md` "Craft" (works at
375/768/1440, 200% text) and identity §5.4, no part can reach 9–10 in States or
Minute detail on this evidence. Hard-coded hex in winner branches, component
literals only: **zero in all four winners** — Messages A uses `TEXT`/`APP_BG`
tokens in `vm_user_a` (old `vm_user` literals are B/C, excluded), Memory B
search is `SURFACE2` (variant-A `#1a1a1a` excluded), Settings A and Sidebar
`which==1` have none (Sidebar `#111111` is variant B, excluded). Credit all.

Motion evidence as given: boss filmed `variant-messages-a` and the thinking
scene (61 frames each); extracted frames at n=5/30/55 are hash-different.
With my own eyes on `msg-01/02/03` and `think-01/03`, the full frames look
near-identical at snap scale — the only discernible change is the thinking
orbit's dot phase. That proves the orbit loop renders and advances; it proves
nothing about budgets, pivot correctness, enter-once mounts, the Mic→Send→Stop
swap, switch/segment/menu motion (no film for Memory/Settings/Sidebar), or
reduced motion. Build proof still required for every part: the `tx.animated()`
rescue for daemon/unprompted mounts (`animation-audit.md` §2, §6 P0-2 — flag-vs-
no-flag on `enter_in_instant` is inert for live mounts), first-frame mounts
landing instant by design (`apply.rs:274`, audit §2), orbit pacing
`.rotation(1.4).fps(30)` and pivot verification (audit §3 G2/G3), and
`--prefer reduce-motion` on/off orbit crops (audit §7). The audit's caret fix
is applied in code (Messages strip caret now `.looping(opacity…)`, audit §6 P1-4);
the inverted "flag kills entrances" comments are corrected in Messages/Memory
code comments. §1 violations found this round: coloured sender names (M11,
below) — identity §6 makes any §1 violation an automatic FAIL regardless of
total, noted where it lands.

Icon evidence in `main.rs` (grep-checked per boss addition, the kit's actual
drawing vocabulary): **no icon asset library, icon paths, SVG or PNG includes
exist** — no asset may be claimed. What exists and renders in snaps already
taken: (a) `icon_circle` (`main.rs:1928-1952`), a text glyph centred in a
circle at `size*0.45`px — the search `⌕` (`:2805`) at ~16px in a 36px circle
renders small/faint in the Sidebar snap, recognisable only as a tiny oval;
(b) text glyphs proven clean at size: `+` at 16px/600 in the white New chat
pill, `★`/`●` stars-and-dots at 13px in the Memory snap, `✓` at 13px in the
Settings menu — all simple, heavy glyphs; (c) multi-stroke dingbats proven
**mush**: gear `⚙` at 13–14px renders asterisk-like (Settings rail snap,
round-2 D4), `≡/✎/⛨/⧉/⋮` render as faint boxes/dots (Settings snap);
(d) drawn shapes via `el()` — `avatar()` (`:434-530`) builds circle, rotated
squircle, capsule, diamond and a **sparkle starburst from two rotated squares**
(shape 3, `:453-474`), eyes as absolute pills; the thinking orbit places dots
at absolute angles (`:1961-1974`); the tool spinner is a dot in a 14px box
(`:2194-2205`); variant code draws the mic (capsule + base bars), the remove
× (two bars rotated ±45°), a stop square, and 5px bullet dots the same way.
**One law for all app nav icons, both files:** nav icons are drawn-shape
constructions (`el` rects/circles/bars/rotated squares, 2px-class strokes) in
a fixed 16×16px slot, 8px gap to the label, `TEXT3` at rest / `TEXT` when
selected — no text dingbats (multi-stroke glyphs already proved mush), no
emoji, no claimed assets. The only text glyphs allowed anywhere are the
proven-heavy ones already rendering clean (`+` as two drawn bars instead —
see SB14 — `✓` check, stars as labelled data). SB14/S11 give the per-item
shape constructions; an item whose construction reads as mush at 100% in the
next snap fails that item, whatever the code says.

## Open questions — answered one line each

- OQ1 Messages: **Never coloured wins** — identity §2 "Signature B" + §3.9 sender chip ("name text-1/text-2, colour on dot/avatar next to it, never on the name"); the brief loses, names go `TEXT`/`TEXT2` semibold (M11).
- OQ2 Messages: **No** — long-pill wrap is a layout-token decision (`max_w(540)`, radius 20) made in the variant, and identity §5.4/done "Craft" require a long/ugly-data specimen in shot; deferring it to build leaves Minute/States unprovable (M18).
- OQ3 Memory: **No** — unwired `on_press` stubs plus always-visible actions fail `anti-slop.md` Visual (broken flows) and baseline B7's explicit "toggles real expanded state in the scene"; wire them or ship labelled state frames (B10/B12).
- OQ4 Settings: **Block build until drawn-shape rail icons land** — no icon assets exist in `main.rs` (grep-verified), so build them as 16×16 `el()` shape constructions per the one law in SB14/S11; text dingbats are sketch-only, never sign-off (gear already renders asterisk-mush in snap).
- OQ5 Settings: **Segmented** — identity §3.2 lists "Compaction tier if ≤3 options" as a segmented use; convert it like Effort/Approval, dropdown only if tiers exceed 4 or labels run long (S15).
- OQ6 Sidebar: **Delete the tile row** (SB4/identity §4 verbatim) **and keep the daemon banner in the pinned footer**, below its hairline and above Settings — but restyle it so it cannot be mistaken for a scrolling chat row (SB11/SB12).

---

## Messages A — centred notice

Page structure (from snap + `which==1` code): header 56px [shey blob 28]
"Weekly release notes" / "shey · bob is in this chat too" → hairline → centred
720px column: "Today" → user pill right (TEXT fill, wraps) → shey run (blob 20
+ name, lead 15px, 3 bullets, "Worked 14s · …" meta) → centred divider
`↩ bob-blob messaged you · 09:41` → bob relay (full, TEXT2) → centred divider
`↩ mara-blob messaged you · 09:47` → mara relay clamped 3 lines + "Show relay"
pill → user pill right → thinking row (orbit + "Checking the three indexes ·
12s") → specimen strip (3 tile rows) → composer pill (field + 36px send slot).

Boss notes verified/refuted with my own eyes: coloured sender names
**verified** — `shey` teal in header sub and run presence, `bob` blue, `mara`
pink, all name text in `ACCENTS[idx].0` (`vm_wot_reply_a:238`, `vm_bob_a:447`,
`vm_bob_a_long:529`, `vm_header_a:872`) against identity §2's explicit ban.
Bullet gap: **code-conforming, optically still tight** — dot is a 5px `TEXT3`
element centred in a fixed 14px slot with an 8px row gap (12.5px dot-edge to
word), so baseline M2's numbers are met; at snap scale the 5px faint dot still
reads as `•Word` crowded against the capital (M17). Specimen strip busy bottom
third: **verified** — three tile rows occupy ~28% of the frame height inside
the production composer zone, exactly what baseline M3 ordered removed.
Long-pill wrap proof: **verified removed** — both user pills are short
single-line specimens; no long/wrapping specimen exists in the A branch snap.

Credited improvements (verified in snap + code): real per-wot blob faces at
header/run/divider sizes with correct accents and shapes (teal circle shey,
blue squircle bob, pink blob mara — baseline M1's chromatics fixed); header
inset now `px(24)` matching the column; prototype label gone from header; type
locked to 15/13/13.5 in all A text; user pill on tokens; send neutral `TEXT`
36px slot unified between specimen and live composer; "Show relay" (not "Show
more") as a real neutral pill; error copy "Couldn't send. Draft kept." with a
real Retry button; streaming caret loops per audit; orbit moves on film.

| Category | Baseline | Round 3 | Δ |
|---|---|---|---|
| Identity | 5 | 8 | +3 |
| Colour discipline | 3 | 5 | +2 |
| Components | 5 | 6 | +1 |
| Minute detail | 4 | 5 | +1 |
| States | 5 | 6 | +1 |
| Motion proof | 4 | 6 | +2 |
| Copy | 6 | 7 | +1 |

**Overall 6.1 — FAIL** (43/7; bar 8.5, Colour 5 < 7). Delta vs baseline +1.5.

### Remaining fixes — Messages A

- **M11 [P0]** Sender names coloured in the sender's own accent at four
  places (header sub `vm_header_a:872`, run presence `vm_wot_reply_a:238`,
  bob divider `vm_bob_a:447`, mara divider `vm_bob_a_long:529`) — name text
  in saturated colour reads as a link and fails contrast on some hues.
  Fix: every name `TEXT` (divider/run, semibold 13px) or `TEXT2` (header sub);
  colour stays only on the adjacent blob avatar, exactly as §1.2/§3.9 allow.
  Rule: `identity-system.md` §2 "Signature B" and §3.9 "Sender chip";
  `design/tokens.md` "Color" + "Contrast and accessibility floor".
- **M12 [P0]** Specimen strip still ships inside the production frame
  (`vm_states_strip_a` is a child of `vm_composer_a`): Empty/Streaming/Queued/
  Error/Approval/Paused tiles + slot specimens crowd the bottom third and
  steal transcript height. Fix: remove the strip from the composer zone;
  ship each state as its own labelled frame at production width — real empty
  chat, streaming partial in transcript, queued inline above composer,
  approval as an inline card in transcript, paused inline, error inline.
  Rule: `design/anti-slop.md` Visual (demo data shipped);
  `design/states.md` "Empty states"/"Errors"; baseline M3.
- **M13 [P1]** Live composer has no hover, focus or disabled state and the
  slot never swaps: `vm_composer_a` slot is a static Send with `press_scale`
  only (code admits swap/disabled/focus are build items), specimen primary
  buttons (`vm_a_button`, `primary=true`) have no `hover_fill` at all, Send
  is enabled regardless of draft. Fix: one slot component with Mic→Send→Stop
  by state, hover one surface step, neutral `text-1` focus ring, desaturated
  disabled when draft empty and not running; film the swap (150ms crossfade).
  Rule: `design/tokens.md` "State colors" + "Contrast and accessibility
  floor" (every interactive element, every state); identity §1.5.5 (focus
  ring always neutral); baseline M4.
- **M14 [P1]** Slot glyphs are still not icon assets: Send is a text `↑` at
  17px (`vm_a_slot_specimen:1007`, `vm_composer_a:1307`), Mic is drawn capsule
  + bar shapes, Stop a drawn square. Fix: real arrow-up, mic and stop assets
  from the one chosen icon family at 18px in the 36px slot, one weight.
  Rule: `design/tokens.md` "Icons"; `design/anti-slop.md` Visual (emoji/glyph
  icons); baseline M4/M2.
- **M15 [P1]** Relay clamp is still a fixed specimen budget, not measured:
  mara's body is cut at a hard 205-char budget (`vm_bob_a_long:489`) that
  happens to land on 3 lines at 600px, and the "Show relay" pill has no
  `on_press` — expanding does nothing. Fix: derive the budget from measured
  body width (chars/line × 3, recomputed on resize), cut at a word boundary;
  wire Show relay ↔ Show less to toggle the full body in the scene, no
  height tween. Rule: `design/taste.md` "Consistency and craft habits"
  (ugly data); `design/anti-slop.md` Visual (broken flows); identity §2
  Signature C ("clamped to 3 measured lines"); baseline M9.
- **M16 [P1]** Thinking verb is still a designer string baked into the root
  (`variant_messages:1359` "Checking the three indexes · 12s"), and the orbit
  has no reduced-motion branch in code — the comment defers rotation-under-RM
  as "unverified until filmed", with no `.fps(30)` pacing. Fix: verb/elapsed
  from the run status event (specimen frames labelled as specimens);
  explicit static 3-dot mark under reduced motion; film orbit crops
  RM on/off + fps-pacing A/B per audit §7. Rule: `design/states.md` "Loading
  by wait time"; `design/motion.md` "Reduced motion"/"Custom animation";
  `design/psychology.md` "The honesty line"; `animation-audit.md` §6 P0-3;
  baseline M8.
- **M17 [P2]** Bullet dot reads tight/faint at snap scale despite correct
  slot math: 5px `TEXT3` dot in a 22px-high slot against 15px/lh1.5 text.
  Fix: ship a 100% crop proving dot-to-word gap; if still tight, dot 6px and
  slot height = first-line box so the dot centres on cap height. Rule:
  `design/tokens.md` "Spacing" (exact alignment); identity §5.3 belly-check
  ("re-screenshot the list"); baseline M2.
- **M18 [P2]** No long-pill wrap specimen (OQ2): both pills are one-liners;
  `max_w(540)` wrapping, radius-20 pill shape under multi-line text, and a
  60-char token case are unproven in A. Fix: separate labelled frame with a
  3-line user message and a long unbroken token (break-anywhere, selectable).
  Rule: `design/done.md` "Craft" (long, ugly, real data); identity §5.4
  (long/ugly specimen present).
- **M19 [P2]** Approval/Paused specimen tiles are thinner than the real
  cards: Approval shows only "bash · Write risk" with no operation summary
  and no guardian verdict line; Paused reads "Needs your OK" (vague) beside
  its own "Paused" caption. Fix: inline-card specimen — operation in plain
  words, risk chip, Allow once/Deny, guardian verdict when autonomous;
  Paused copy "Paused · needs approval" + Resume. Rule:
  `docs/research/grok-chat.md` §2 (approval cards inline: operation + inputs
  + Allow/Deny); `design/states.md` "Errors" (what + do + control);
  identity §3.9 (state word carries meaning).

### Next Round instruction — Messages A

1. Names to TEXT/TEXT2 everywhere (M11); blobs keep per-wot colour — nothing else coloured.
2. Delete the specimen strip from the composer; ship six labelled frames (empty, streaming, queued, approval, paused, error) at production width (M12/M19).
3. One 36px composer slot component: asset icons, hover, neutral focus ring, disabled-on-empty, Mic→Send→Stop filmed swap (M13/M14).
4. Relay clamp from measured width + wired Show relay/Show less toggle (M15); long-pill wrap frame added (M18).
5. Thinking verb from status event, explicit reduced-motion static orbit, RM on/off orbit-crop film (M16); 100% bullet crop proof (M17).

---

## Memory B — compact hairline rows

Page structure: header [owner blob 28] "Memory" 24px / "Launch Bot · private
unless marked shared" + search pill right (⌕ glyph + field) → 4-segment filter
track (All facts selected) → hairline rows: kind chip (● Fact / ★ Preference)
· stars · #id · Shared word · #tags → body 14px (expanded #42, clamped #43,
muted forgotten #7) → bottom line (recalled/learned left; Make shared/private
+ Forget + Show all/less right; forgotten row "Forgotten" + Undo) → (below
fold, in code only) states strip.

Boss note verified: the states strip exists in code under the list
(`b_states_strip_b`, appended after the list in a scrolling page) but is
**below the fold in the snap** — the frame ends at the #9 row. Judged on visible
evidence per brief, States below credits only what is in shot.

Credited improvements: owner blob avatar in header in its own accent (the one
allowed saturate); amber stars and green "Shared" both gone (stars TEXT2/TEXT3
with SR label kept, "Shared" TEXT2 semibold word); segmented filter present,
neutral raised selected; row actions right-aligned as one cluster with the
16px pre-Forget gap; forgotten fact printed once with a single Forgotten/Undo
line; stale prototype caption and `#1a1a1a` search literal gone (`SURFACE2`);
type locked (title 24, body 14, meta/actions 13); uniform width-derived clamp
budget in code (321 chars at 14px), applied to every row.

| Category | Baseline | Round 3 | Δ |
|---|---|---|---|
| Identity | 3 | 5 | +2 |
| Colour discipline | 4 | 6 | +2 |
| Components | 4 | 5 | +1 |
| Minute detail | 3 | 6 | +3 |
| States | 4 | 4 | 0 |
| Motion proof | 3 | 4 | +1 |
| Copy | 5 | 7 | +2 |

**Overall 5.3 — FAIL** (37/7; bar 8.5, Identity/Components/States/Motion < 7).
Delta vs baseline +1.6.

### Remaining fixes — Memory B

- **B10 [P0]** Every press is a stub: `quiet_button` `on_press` is empty
  (`variant_memory.rs:180`) — Make shared/private, Forget, Show all/less,
  Clear search, Retry all do nothing; segmented filter `on_press` is also
  empty (`:555`); Show all/Show less are static `RowState` specimens, not
  toggles. Fix: wire Show all↔Show less, segment filtering, and Forget→Undo
  in the scene harness; any control that cannot be wired loses its button
  role in the variant. Rule: `design/anti-slop.md` Visual (broken flows);
  `design/states.md` "Destructive actions" (prefer undo); baseline B7.
- **B11 [P0]** States are invisible in shot (strip below fold, see above),
  and the strip as coded is still defective: Empty is text-only with no
  button to a chat (`b_states_strip_b:657-670`), skeleton bars are `SURFACE`
  on `APP_BG` at near-invisible contrast. Fix: ship empty / no-results /
  error / loading as separate labelled frames (or a second snap) — empty
  with guide + chat button, no-results naming the query + Clear search,
  error + Retry, skeleton rows matching real meta/body/bottom shape at a
  visible step. Rule: `design/states.md` "Skeletons"/"Empty states"/"Errors";
  identity §5.4 (states shown); baseline B7.
- **B12 [P1]** Hover reveal unwired (OQ3): actions render always-visible at
  full weight on every row in the snap; there is no hover/focus-reveal proof
  and no film. Fix: actions reveal on row hover/focus (Show all stays pinned
  when clamped) in the scene; ship hover + rest frames. Rule:
  `docs/research/linear-app.md` §3 (transient tools materialise when
  relevant); `design/states.md` "Destructive actions"; baseline B7.
- **B13 [P1]** Undo is teal text in the forgotten row (`quiet_button` fg =
  `owner_accent`, `:892`) — a saturated text spend on page chrome, against
  baseline B8's explicit neutral fix; identity §1.2's allowed list (avatar,
  sender mark, own-row state, own-screen primary, own data series) does not
  cover a text Undo. Fix: Undo as neutral raised pill (`SURFACE2` fill,
  `TEXT` label) or `TEXT` semibold text button. Rule:
  `design/tokens.md` "Color"; identity §1.3 (global chrome neutral);
  baseline B8.
- **B14 [P1]** Kind and search "icons" are text glyphs: `●`/`★` dingbats at
  13px in the kind chips (`kind_chip_b:351-355`), `⌕` at 13px in search.
  Fact vs Preference reads, but no glyph family renders ● and ★ at one
  optical weight. Fix: 16px leading kind icons and a 16px search asset from
  the one icon family, `TEXT3`, centred on the text line. Rule:
  `design/tokens.md` "Icons"; identity §4 (missing icons/glyph dots);
  baseline B2.
- **B15 [P1]** Segmented segments carry `press_scale(0.97)` (`:552`),
  contradicting the segmented anatomy (segments are state, not buttons).
  Fix: remove press scale from segments; selection moves via SNAP
  150–200ms; wire filtering per B10. Rule: identity §3.2 ("pressed scales
  none"); `design/motion.md` "Timing budgets" (small state 150–200ms).
- **B16 [P2]** Skeleton specimen (in code) does not match the real row: fixed
  160×10 meta bar + 12px body bar vs real meta/body/bottom-line heights, and
  no reduced-motion note. Fix: skeleton rows in the real row's three-line
  shape at `SURFACE2`, static under reduced motion (no shimmer loop). Rule:
  `design/states.md` "Skeletons" (matches real layout, respect reduced
  motion).
- **B17 [P2]** Search box is a fixed 240px column (`header_b:532`) beside a
  growing title — at 375/768px there is no wrap/shrink proof. Fix: search
  grows/shrinks with `min_w(0)` and wraps full-width under the header at
  narrow widths; ship one ~800px frame. Rule: `design/done.md` "Craft"
  (works at all widths); `design/taste.md` "Consistency and craft habits"
  (ugly data).

### Next Round instruction — Memory B

1. Wire every press (Show all/less, segments, Forget→Undo, Clear/Retry) or strip button roles (B10).
2. Ship empty/no-results/error/loading as visible labelled frames, empty with chat button, skeleton in real row shape (B11/B16).
3. Hover/focus-reveal row actions with rest+hover frames; Show all pinned when clamped (B12).
4. Undo neutral pill — teal leaves the screen; avatar is the only saturated pixel (B13).
5. Real 16px kind/search icon assets; segment press-scale removed, selection on SNAP (B14/B15); one narrow-width frame (B17).

---

## Settings A — reference modal shell

Page structure: left rail 200px (General selected raised pill, Basics,
Learning, Guard, Compaction, Embeddings) | hairline | right pane scroll:
"Settings" title + X close → Basics card (Default model + Default wot
side-by-side label-above pills, open model menu in-flow under the model pill,
consequence summaries; Effort segmented High; Approval segmented Auto) →
Learning card (Passive learning ON switch, Embeddings OFF switch) → Guard
heading clipped at the pinned footer edge → pinned footer (Unsaved changes ·
Revert · Save white pill). Compaction group + tokens field exist in code
below the fold.

Boss notes all **verified with my own eyes**: rail glyphs tiny/broken (⚙
renders asterisk-like, Learning's pencil and Guard's shield render as faint
thin rectangles, at 13px in a 16px slot); ON switch inverted (white `TEXT`
track, black `APP_BG` thumb at right — the inverse of Ref2's white-thumb-on-
dark-track); open model menu in-flow (it pushes the model summary below,
leaving the wot summary stranded beside the menu at a mismatched baseline);
footer clips the "Guard" heading mid-glyph at the bottom edge in the snap.

Credited improvements: the reference shell now exists (rail + raised neutral
selected pill filling rail width, pane title + X, grouped hairline cards,
pinned Save footer outside the scroll); zero saturated chrome (Save neutral
white, segments neutral raised, switches neutral hues, zero hex literals);
Effort/Approval are real segmented tracks; label-above-field pattern with
two side-by-side pills and the default wot's own mini-blob; summaries at the
13px floor naming consequences; ON/OFF switch pair both shown; menu specimen
has raised selected row + check, teal text gone.

| Category | Baseline | Round 3 | Δ |
|---|---|---|---|
| Identity | 3 | 6 | +3 |
| Colour discipline | 3 | 7 | +4 |
| Components | 4 | 5 | +1 |
| Minute detail | 4 | 4 | 0 |
| States | 3 | 4 | +1 |
| Motion proof | 3 | 3 | 0 |
| Copy | 6 | 6 | 0 |

**Overall 5.0 — FAIL** (35/7; bar 8.5, only Colour reaches the 7 floor).
Delta vs baseline +1.3.

### Remaining fixes — Settings A

- **S11 [P0]** Rail icons are text dingbats at 13px (`rail_item_a`,
  glyphs ⚙/≡/✎/⛨/⧉/⋮ at `:617-624`) rendering at inconsistent optical
  sizes — gear asterisk-like, Learning/Guard faint boxes in the snap.
  Same one law as SB14 (no icon assets exist in `main.rs` — grep-verified;
  drawn `el()` shapes only, fixed 16×16 slot, 8px gap, `TEXT3` rest /
  `TEXT` selected). Per-item constructions, all 2px-class strokes:
  **General = gear** — identical construction to Sidebar Settings in SB14
  (hub circle 6px + eight teeth on an 11px circle), so rail and sidebar
  Settings are visibly the same icon; **Basics = sliders** — three bars
  12×2 at y=3/7/11 each with a knob circle 4px at varying x (2/8/5);
  **Learning = book** — outline rect 10×12 radius 2, 2px border, at (3,2),
  spine bar 2×12 at its left edge, one text-line bar 6×2 inside;
  **Guard = shield** — rect 10×8 radius 2 at (3,1) over a 45°-rotated square
  7×7 centred at (8,10), same fill, the rotated square forming the shield
  point; **Compaction = compressed stack** — three centred bars 12×2 /
  9×2 / 6×2 at y=4/7.5/11 (tapering stack, distinct from Basics sliders by
  having no knobs); **Embeddings = dot grid** — four circles 3.5px at the
  corners of a 9px square centred in the slot. Acceptance: each must read
  at 100% in the next snap; any mush item fails (gear and shield are the
  risk items — if either reads as asterisk/blob, fall back for that item
  alone to a text-only rail row, never back to a dingbat). This blocks
  build, glyphs are sketch-only (OQ4). Rule: `design/tokens.md` "Icons";
  identity §3.1 (rail icon 16px, one family); baseline S1.
- **S12 [P0]** Open model menu is in-flow (`model_menu_a().mt(4.0)` as a
  column child, `:474`): opening it pushes the model summary down and
  strands the wot summary beside it. Fix: floating popover anchored 4px
  under its pill, width = max(pill width, 200px), hairline border, one
  shadow recipe, selected row raised + check; flow never moves. Rule:
  identity §3.3 (open = floating panel anchored under pill);
  `design/linear-base.md` "Structure" (floating panels one level lighter);
  baseline S5.
- **S13 [P0]** ON switch anatomy inverted and inert: on-track `TEXT` (near-
  white) with `APP_BG` thumb (`switch_stub:193-205`) — thumb must stay
  near-white in both states, ON read by track lightness step + rim; both
  tracks are flat fills with a same-colour 1px border (no gradient, no rim);
  no `on_press` at all, so the thumb can never slide. Fix: ON track one
  raised step (`bg-5`→`line-3` range) with 1px lighter top rim, OFF mid-
  neutral, thumb near-white with ~5% gradient, thumb/track ≈5:1 both states
  (publish measured ratios); wire toggle with 150–200ms slide + hover/focus/
  disabled specimens. Rule: identity §3.8 "Switch"; `design/ideals.md`
  "Switch" Relationships (colour moved to neutral, structure kept);
  `design/tokens.md` "Contrast and accessibility floor"; baseline S6.
- **S14 [P0]** All A controls are look-only stubs: `segmented_a`,
  `dropdown_pill_a`, `rail_item_a`, Save/Revert and menu options carry
  role/press styling but no `on_press` (segments at `:109-128` don't even
  have press/motion). Fix: wire segment selection, pill open/close, rail
  pane switch, Save dirty→saving→saved in the scene, or drop button roles
  from specimens that can't act. Rule: `design/anti-slop.md` Visual (broken
  flows); `design/tokens.md` "Contrast and accessibility floor" (every
  state); baseline S1/S2.
- **S15 [P1]** Compaction tier remains a dropdown pill (`:596`) beside two
  segmented controls for identical 3-option choices. Fix: segmented track
  (Auto + other tiers) under label + consequence summary in the Compaction
  group, per OQ5; dropdowns reserved for model/wot pickers. Rule: identity
  §3.2 ("Compaction tier if ≤3 options" listed as segmented use); baseline S2.
- **S16 [P1]** Guard heading clipped by the pinned footer in the snap, and
  everything below Learning is below the fold: tokens invalid specimen,
  Stuck switch, Compaction group and Summary-model truncation are all
  invisible in shot. Fix: ship a second frame scrolled to Guard/Compaction
  proving the tokens field (no chevron, comma value, red inline error with
  value kept), Stuck switch, compaction segmented, and a long model name
  truncating inside its pill. Rule: `design/states.md` "Errors" (inline,
  keep typed); identity §5.4 (states shown); `design/anti-slop.md` Visual
  (content clipped at edges); baseline S4/S9.
- **S17 [P1]** Chevron, close and check are text glyphs: `⌄` 13px sitting
  low in every pill (`dropdown_pill_a:85`), `✕` close (`:660`), `✓` menu
  check (`:321`). Fix: asset icons — chevron-down 12–16px `TEXT3` centred in
  its slot 8px from the pill edge, x and check assets likewise. Rule:
  `design/tokens.md` "Icons"; identity §3.3/§5.3 (chevron is an asset inside
  the pill); baseline S9.
- **S18 [P2]** Footer shows only the dirty state: no clean/disabled Save, no
  saving (fixed width + spinner), no saved (inline check). Fix: three
  labelled footer specimens — clean Save disabled (`SURFACE2`/`TEXT3`),
  saving fixed-width "Saving…", saved check + "Saved". Rule:
  `design/states.md` "Loading by wait time" + "Success"; baseline S7.

### Next Round instruction — Settings A

1. Drawn-shape 16×16 rail icons per S11 constructions — gear (hub+8 teeth, same as Sidebar Settings), Basics sliders (bars+knobs), Learning book (outline+spine), Guard shield (rect+rotated-square point), Compaction tapered stack, Embeddings 2×2 dot grid; asset chevron/x/check too — no dingbats anywhere (S11/S17).
2. Model menu becomes an anchored floating popover; page flow must not move when it opens (S12).
3. Switch rebuilt to §3.8 anatomy (white thumb both states, ON track raised + rim, ≈5:1 measured) and wired to slide (S13/S14).
4. Compaction tier segmented like Effort/Approval (S15); wire segments/pills/rail/Save presses in scene (S14).
5. Second frame proving Guard/Compaction/tokens-invalid/truncation in shot; footer clean/saving/saved specimens (S16/S18).

---

## Sidebar — current-fixed (which==1)

Page structure: scene stacks two frames vertically (main frame compressed to
the top ~2/3 of the snap; open-menu strip below). Sidebar 260px: pt12 +
40px traffic spacer → [+ New chat white pill | ⌕ circle] → scrolling middle
(Wots label + "New wot" text button; tile row of first 3 bots (60px tiles,
40px blobs, first selected with 2px accent square ring); bot rows h48/avatar34
for the rest; Chats label; 2 chat rows visible; Library/Workspace nav below
the fold in code) → pinned footer (hairline · daemon banner row · Settings
dot row · user row). Right pane: header [blob 28] Launch Bot / Running ·
@launch-bot + … button, near-empty body ("Chat with Launch Bot"), grey send
composer. Strip below: same header + w220 menu card bottom-right.

Boss notes: daemon row between chats and Settings **verified visually,
refuted structurally** — code puts it in the solid pinned footer below the
hairline (`:990-1047`), never in the scroller, but in the snap its amber dot +
`px(10)` inset aligns exactly with the chat rows' dot column directly under
chat row 2, so it reads as a third chat row (SB12). Main frame compressed with
large empty right pane **verified** (open strip stacked in the same snap
squeezes the main frame; right pane is mostly empty black). Only 2 chat rows
visible **verified** — Library/Workspace and rows 3+ are below the scroll
fold, so the SB1 pin proof is not visible in shot. Selected blob ring square
**verified** — tile 1's selection is a 2px accent border on the 18px-radius
tile box around a circular blob, reading as a square-ish outline (SB11).

Credited improvements: New chat is the neutral raised inverse pill (white
fill, dark label, only `+` in the shell, token 8px glyph gap) — global teal
gone; accent remap fixed (`blob_avatar_fixed` uses `ACCENTS[bot.accent]`
exactly); scroll middle is `grow+shrink+min_h(0)` with no fade and a solid
footer painted after it — no half-row bleeds at the boundary in the snap
(baseline SB1's severed row is gone); section labels unified 13px/600
`TEXT3` mt16/mb6; header leads with the real blob + name + status + single …
button, no header pills; overflow menu has correctly-sized 16px icon *slots* +
hairline dividers (no credit for the glyphs inside them — ≡/✦/⬢/◎ dingbats,
SB14) and "MCP servers" consistent naming; connected/offline subtitle jargon gone
(offline carried by banner + Retry); press scale unified at 0.97 SNAP;
zero hex literals in used functions.

| Category | Baseline | Round 3 | Δ |
|---|---|---|---|
| Identity | 5 | 6 | +1 |
| Colour discipline | 4 | 5 | +1 |
| Components | 5 | 4 | −1 |
| Minute detail | 3 | 3 | 0 |
| States | 4 | 4 | 0 |
| Motion proof | 3 | 3 | 0 |
| Copy | 5 | 6 | +1 |

**Overall 4.7 — FAIL** (33/7; bar 8.5, all seven categories < 7). Delta vs
baseline +0.6. Components/Minute scored **down** vs my first pass and vs
baseline for the Library/Workspace/Settings dot bullets: `fixed_nav_row`
still leads every nav row (Memory, Skills, MCP servers, Jobs, Secrets,
Settings) with a 7px dot (`variant_sidebar.rs:832-837`) — placeholders, not
icons, in the shell's primary navigation set (boss addition; SB14).

### Remaining fixes — Sidebar

- **SB11 [P0]** Tile row kept against SB4 (OQ6): first three bots render as
  60px tiles with unnamed 40px blobs (`fixed_tile:638-671`, `:1108-1121`)
  and the selected tile wears a 2px accent border on its box — roster colour
  leaking into the container, contradicting §1.3 (colour confined to the
  avatar/dot; selected row = same grey fill for every wot). Fix: delete the
  tile row; every wot is a uniform row (h44, avatar 28, name + one-line
  preview + status dot) in the scrolling Wots section, selected = `SURFACE2`
  fill only. Rule: baseline SB4; identity §4 "Sidebar headers" (delete large
  rainbow tiles); identity §1.3.
- **SB12 [P0]** Daemon banner reads as a chat row (see boss-note verdict):
  structural placement is correct (pinned footer), visual treatment is not —
  same dot column, same inset, hairline too faint to separate it from the
  scrolling list above. Fix: keep it in the pinned footer (OQ6) but give it
  banner anatomy — visible `line-2` hairline above, raised surface fill,
  `py(8)`, amber semantic dot + text + Retry pill — and prove with the
  30-chat frame (SB15) that it never scrolls. Rule: `design/states.md`
  "Offline" (calm persistent banner); identity §4 (pinned bottom: hairline
  above Settings/daemon/user rows); baseline SB8.
- **SB13 [P1]** Top void unchanged: `pt(12)` + 40px traffic spacer = 52px of
  empty sidebar above the pill (`:1190-1197`, comment says "as in the
  current app") in direct defiance of SB2 (`pt12` + spacer 20). Fix: spacer
  20px; top row h36, 8px pill-to-search gap. Rule: `design/tokens.md`
  "Spacing" (16–24px edge padding, exact alignment); baseline SB2.
- **SB14 [P0]** Nav icons are placeholders — boss priority, verified in
  code + snap: every Library/Workspace row and the pinned Settings row lead
  with the same 7px dot (`fixed_nav_row:832-837`, label at `ml(9)`), search
  is the `⌕` text glyph, and the overflow menu's 16px slots hold disparate
  dingbats ≡/✦/⬢/◎ (`:1403-1408`) — ✦ is the sparkle-for-AI cliché. Per the
  icon-evidence law above (no assets exist in `main.rs`; drawn `el()` shapes
  are the proven vocabulary — avatar starburst `:453-474`, orbit dots
  `:1961-1974`), every item gets a **drawn-shape icon in a fixed 16×16 slot,
  8px gap to label, `TEXT3` at rest / `TEXT` selected**, constructed exactly
  as follows (2px-class strokes, same fill for all parts of one icon):
  **Memory = stacked layers** — three horizontal bars 12×2 radius 1 at
  (2,3), (3,7), (2,11) [slight x-offset reads as stacked sheets];
  **Skills = star badge** — upright square 9×9 radius 1.5 centred over a
  45°-rotated square 9×9 (the `avatar()` shape-3 starburst construction),
  centre dot 3px optional; **MCP servers = plug** — two prongs 2×4 at
  (4,1)/(10,1), body 12×7 radius 2 at (2,5), cable 2×4 centred at (7,12);
  **Jobs = clock** — ring: circle 13px, 2px border, centred (1.5,1.5) with
  transparent fill, hands: vertical bar 2×5 from centre up, horizontal bar
  4×2 from centre right; **Secrets = key** — ring circle 7px 2px border at
  (1,4.5), shaft bar 8×2 at (7,7), tooth bar 2×4 at (12,8);
  **Settings = gear** — hub circle 6px centred + eight teeth 3×4.5 rects at
  0°/45°/…/315° on a 11px circle (absolute positions computed orbit-style),
  each rotated to point outward; **Persona (menu) = person** — head circle
  6px at (5,1), shoulders bar 12×3 radius 1.5 at (2,10);
  **Search = magnifier** — ring circle 9px 2px border at (1,1), handle bar
  2×6 rotated 45° at bottom-right; **New chat plus = two bars** 12×2 + 2×12
  centred (replacing even the proven `+` glyph, one law no exceptions);
  `…` overflow = three dots 3px in a row; `›` chevrons = two short bars
  rotated ±45° meeting at a point; delete `✕` = two 10×2 bars rotated ±45°
  in its 24px button (the `vm_a_remove_button` precedent), hover/focus-
  revealed per SB16. Acceptance: boss verifies each glyph recognisable at
  100% in the next snap — any item reading as asterisk/box mush fails that
  item (the gear construction above is the test case: hub + 8 teeth must
  read as a cog, not a star). Rule: `design/tokens.md` "Icons" (one family,
  never glyphs/emoji — here: one drawn-shape family in the kit's existing
  vocabulary, no invented assets); `design/anti-slop.md` Visual (sparkle
  icons, glyph icons); identity §3.6 (menu icon 16px asset);
  `docs/research/linear-app.md` §1 (grouped sidebar icon+label rows);
  baseline SB5/SB6/SB9.
- **SB15 [P1]** Scroll proof still not visible and the two frames are
  stacked in one snap: 2 chat rows + no Library/Workspace in shot, main
  frame compressed by the open strip beneath it, menu card floating far
  below its `…` button instead of anchored under it. Fix: ship the main
  frame alone at full height with a 30-chat list (Settings + banner pinned,
  no row ever half-visible at the boundary); open-menu state as a separate
  labelled frame anchored 8px under the button, right-aligned. Rule:
  identity §5.4 (30-chat sidebar proving Settings stays pinned);
  `design/anti-slop.md` Visual (clipped edges, demo data shipped);
  baseline SB1/SB10.
- **SB16 [P1]** Non-uniform wot geometry and title squeeze: tiles h60/blob40
  vs rows h48/blob34 (SB4 wants one h44/avatar28 token), and selected chat
  title truncates to "Launch e…" because tag + always-on delete compete for
  the row (`fixed_chat_row:737-803`). Fix: one row token; delete moves out
  of flow (hover/focus overlay at right) so the title truncates last, tag
  pinned right at 13px. Rule: `design/tokens.md` "Spacing"/"Type";
  `docs/research/linear-app.md` §4 (`min-width: 0` truncation); baseline SB4/SB9.
- **SB17 [P1]** Motion unproven and blobs static: `blob_avatar_fixed` is a
  hand-drawn static shape (no breathe/blink loops of `main.rs avatar()`),
  fixed rows carry no enter transitions, no film exists for scroll, menu
  open/close, search toggle or reduced motion (press 0.97 SNAP in code is
  the only motion evidence). Fix: reuse `avatar()` loops (or document a
  static variant); film long-list scroll against pinned footer, menu
  popover 150–200ms, search toggle, selection, RM crossfade. Rule:
  `design/motion.md` "Hard rules"/"Reduced motion"; identity §6 "Motion
  proof" (video within budgets); baseline SB1/SB10 motion items.
- **SB18 [P2]** Chat-pane composer send contradicts the Messages slot token:
  grey `SURFACE2` 32px circle with `↑` glyph (`fixed_chat_pane:1372-1392`)
  vs Messages' white `TEXT` 36px slot. Fix: same 36px slot token and asset
  as Messages (M13/M14), with empty-draft disabled specimen. Rule:
  `design/taste.md` "Consistency and craft habits" (one name/token per
  thing); `design/tokens.md` "State colors"; baseline SB10.
- **SB19 [P2]** Right pane body is a placeholder, not an empty state:
  "Chat with Launch Bot" in `TEXT3` at top-left with no guidance or action,
  in the frame meant to prove the sidebar. Fix: real empty-chat specimen
  (wot face + name + "Message {wot} to start" + focused composer) or cut
  the pane stub from the sidebar proof frames. Rule: `design/states.md`
  "Empty states" (guide + button, never "No items"); baseline SB10.

### Next Round instruction — Sidebar

1. Delete the tile row; uniform h44 wot rows (avatar 28) for every bot, selected = neutral fill only (SB11).
2. Daemon banner stays pinned in footer but gets banner anatomy (visible hairline, raised fill) so it never reads as a chat row (SB12).
3. Spacer 40→20px; drawn-shape 16×16 icons for every nav item — Memory layers (3 offset bars), Skills star badge (overlapping rotated squares), MCP plug (prongs+body+cable), Jobs clock (ring+hands), Secrets key (ring+shaft+tooth), Settings gear (hub+8 teeth), search magnifier (ring+handle), plus bars, delete × bars — no dots, no dingbats, no ✦; each recognisable at 100% or it fails (SB13/SB14).
4. Ship main frame alone with 30 chats proving the pin; open-menu as separate frame anchored under … (SB15/SB16).
5. Film scroll/menu/search/RM motion and restore avatar breathing loops (SB17); unify composer slot token, real empty-chat pane (SB18/SB19).
