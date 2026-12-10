# Round 4 review — identical rubric re-score

Verdict: **FAIL all four parts.** Bar unchanged: overall ≥8.5 **and** no category
below 7, per part (`docs/research/identity-system.md` §6). All four parts improve
over round 3; none reaches the bar, mainly because state/motion evidence is still
specimen tiles in the production frame, stills instead of films, and no
light / 375px / hover / focus / reduced-motion frame anywhere. Remaining fixes
continue round-3 IDs (M11–M19, B10–B17, S11–S18, SB11–SB19) with new IDs from
M20 / B18 / S19 / SB20, split **[variant]** (fixable in the scene harness) vs
**[build]** (film / runtime proof), so round 5 can follow blind.

Scope read: `round3-review.md` (prior IDs + scores), `round3-baseline-review.md`
(rubric skim), `identity-system.md`, `animation-audit.md`; snaps
`docs/review4/variant-{messages-a,memory-b,settings-a,sidebar-a}.png` and
`variant-sidebar-a-tall.png` (1280×2300 — evidence for Library/Workspace icons
below the fold at 800px + all 32 chat rows); winner branches only
(`variant_messages.rs which==1`, `variant_memory.rs which==2`,
`variant_settings.rs which==1`, `variant_sidebar.rs which==1` incl.
`sidebar_current_fixed` / `fixed_*`); Shey `design/INDEX.md`, `psychology.md`,
`taste.md`, `brand.md`, `anti-slop.md`, `done.md`, `tokens.md`,
`linear-base.md`, `ideals.md`, `motion.md`, `states.md`. No other files read.
Boss preference added mid-review and applied throughout: the centred floating
bot (large blob + name centred, Grok-Bot style) is a loved identity signature
to keep and strengthen, not empty space to clean away (Sidebar Identity, SB21,
M20, OQ6).

Evidence limits (bound every score): all snaps are dark, desktop-wide. No light
mode, 375/768px width, 200%-text, hover, focus, pressed or disabled frame exists
for any part; Sidebar tall is extra *height*, not width. Per `design/done.md`
"Craft" and identity §5.4, no part can reach 9–10 in States or Minute detail on
this evidence. Hard-coded hex in winner branches, component literals only:
**zero in all four winners** — Messages A tokens in `vm_user_a` (old `vm_user`
literals are B/C, excluded), Memory B search `SURFACE2` (`#1a1a1a`/`#12251a`
are variant A, excluded), Settings A none, Sidebar `which==1` none (`#111111`
is variant B, excluded). Credit all.

Motion evidence as given: boss filmed `variant-messages-a` round 4, 60/60 frames
animating (video outside worktree, judged from logs + code). Code-verified:
orbit `.rotation(1.4).fps(30)` (`vm_thinking_a:367`), streaming caret
`.looping(opacity…)` (`vm_states_strip_a:1162`), and real `avatar()` calls
(breathe/blink loops) in Messages presence and every Sidebar bot row / empty
face (`fixed_bot_row:1017`, `fixed_chat_pane:1626`). That proves loops render
and advance in Messages. It proves nothing about Mic→Send→Stop swap,
switch/segment/menu motion, scroll, or reduced motion — no film exists for
Memory, Settings or Sidebar, and **no winner has a reduced-motion branch**
(Messages comment `:353-355` defers it as a build item; Memory skeleton is
static by construction, which is the one RM-safe claim).

**Motion re-scored under the boss priority addition** (animations must be
smooth; every part must animate; no dead static areas — `design/motion.md`
budgets: press 100–150ms, small state 150–200ms, transform/opacity only,
reduced motion honoured): each part now carries an element-by-element motion
inventory below, token names taken from source grep of the winner branch,
and Motion proof is scored **down** for every major area with zero animation
or an instant swap where a SNAP/SETTLE/MORPH/REFLOW/POP token exists.
**Proof requirement for round 5 (binding):** the boss will film each variant
scene to video and frame-diff it — designers must use renderer
loops/transitions (`.looping(...)` with `.fps(30)` self-waking pacing,
`.sequence(...)`, `.transition(enter_*)`, `.motion(SNAP|SETTLE|MORPH|REFLOW|POP)`,
`token_press_motion`) that actually animate in `--video` captures, not
hover-only tricks that never render; first-frame mounts land instant by
design (audit `apply.rs:274`), so entrances must be proven on
post-first-frame/scripted or live daemon mounts, while paced loops are the
reliable video-visible proof. Cover-the-logo:
Messages divider + blobs and Sidebar roster + floating bot pass; Memory (blob
header only) and Settings (reference modal, no signature colour by design)
partially fail, capping Identity. Re-colour test (`design/brand.md`):
recolouring tokens would not reproduce the relay divider or floating bot —
those two carry identity; everything else is library-shaped and scored as such.

Icons, all parts: no icon asset library exists (round-3 grep evidence stands);
round 4 builds every icon as a drawn `el()` construction in a 16×16 (slot
20–36px where noted) slot — arrows, mic, magnifiers, kind shapes, rail icons,
nav icons, chevrons, × and check. That is the lawful vocabulary here; no asset
is claimed anywhere. Where a construction reads as mush at 100% it is flagged
by item below (Memory layers, SB23).

## Open questions — answered one line each

- OQ1 Messages: **M12 separate frames + M15 wired Show relay are round-5 variant fixes; M13 focus ring + filmed Mic→Send→Stop swap are build-only (variant ships labelled slot frames); M16 static-orbit RM specimen frame is a variant fix, RM film is build proof.**
- OQ2 Memory: **Block — pinned-visible actions do not pass B12 / identity §4 hover/focus reveal; acceptable only as an interim variant specimen, build must implement group-hover/focus reveal (Show all pinned when clamped) or the boss amends §4 in writing.**
- OQ3 Memory: **Yes, require one ~800px frame in round 5 — code shrink/wrap (B17) is necessary but §5.4/done "Craft" evidence is the captured frame, unproven until shot.**
- OQ4 Settings: **Yes, S16 second scrolled frame is required for sign-off (tokens-invalid / Compaction / Stuck are invisible in the round-4 shot); yes, the chunky gear cog is acceptable at 16px — it reads as a cog in the snap, keep the construction.**
- OQ5 Sidebar: **SB17 film/RM proof is still owed in build (scroll / menu / search / RM crops + avatar-breathe crop); redesign Memory icon by one minute change — middle bar to x=5/w=10 so three offset bars read as stacked layers, not ≡ (SB23).**
- OQ6 Floating bot: **Floating presence lives in the centred empty state only (hero avatar ≥44px, identity §2) — the deleted tile row stays deleted (§4 "delete large rainbow tiles", §1.3 colour confined to the avatar); strengthen the centred hero, do not restore tiles.**

---

## Messages A — centred notice

Page structure (from snap + `which==1` code): header 56px [blob 28]
"Weekly release notes" / "shey · bob is in this chat too" → hairline → centred
720px column: "Today" → user pill right (short) → shey run (blob 20 + name,
lead 15px, 3 bullets, "Worked 14s · …" meta) → centred divider
`↩ bob-blob messaged you · 09:41` → bob relay (full, TEXT2) → centred divider
`↩ mara-blob messaged you · 09:47` → mara relay clamped 3 lines + "Show relay"
pill → long user pill right (3 lines, long token) → thinking row (orbit +
"Checking the three indexes · 12s") → specimen strip (slot specimens + 6 state
tiles, 3 rows) → composer pill (field + disabled 36px slot).

Boss notes with my own eyes: names now neutral **verified fixed** — `shey`
TEXT2 in header sub, TEXT everywhere else; colour only on blobs. Bullet gap:
**code-conforming, optically still tight** — dot is now a 6px `TEXT2` element
centred in a 14px slot with 8px gap (12px dot-edge to word, `:209-220`), but
at snap scale `•Queued…` still reads crowded against the capital and no 100%
crop was shipped (M17). Specimen strips busy **verified** — strip + slot row
+ composer still occupy the bottom ~22% of the production frame (M12).

Credited improvements: M11 fixed at all four sites (neutral names, per-wot
blob colour only — the §1 violation is gone); M18 fixed (second pill is a
3-line wrap inside `max_w(540)` with the long token intact); M14 fixed as
drawn shapes (arrow bars, mic capsule+stem+base, stop square — all readable
in the slot row); specimen tiles no longer truncate (Queued Send now + drawn
×, Error "Couldn't send. Draft kept." + Retry pill, Paused "Needs approval" +
Resume, caret looping in Streaming); live slot has a real disabled-on-empty
state (quiet circle, TEXT3 arrow); orbit paced `.fps(30)` and Messages film
shows 60/60 animating frames.

| Category | Round 3 | Round 4 | Δ |
|---|---|---|---|
| Identity | 8 | 8 | 0 |
| Colour discipline | 5 | 8 | +3 |
| Components | 6 | 7 | +1 |
| Minute detail | 5 | 6 | +1 |
| States | 6 | 6 | 0 |
| Motion proof | 6 | 5 | −1 |
| Copy | 7 | 7 | 0 |

**Overall 6.7 — FAIL** (47/7; bar 8.5, Minute/States/Motion < 7). Delta vs
round 3 +0.6. Motion scored **down** from the pre-inventory 7 under the boss
priority: orbit/caret/enter are smooth, but composer swap, approval and
paused entrances have no motion token at all.

**Motion inventory — Messages A** (verdict per `design/motion.md` budgets):

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Thinking orbit | `LoopSpec::rotation(1.4).fps(30)` orbit (`:367`); core `LoopSpec::scale(1.4,0.85–1.12)` (`:390`, **no fps**) | Smooth in round-4 film (60/60); core is display-rate (idle-freeze risk, audit G2); no RM branch | Partial — add `.fps(30)` to core loop; RM static specimen = M16 |
| Streaming caret | `LoopSpec::opacity(1.06,0.15–1.0)` (`:1162`, strip) | Smooth, filmed animating | Pass in code; build: same loop on in-transcript caret |
| Message enter (user/wot) | `.transition(enter_rise())` wot (`:228`); user pill `.motion(MORPH)` + `enter_rise` (`:920-921`) | Code smooth (SETTLE/MORPH); scene first-frame mounts land instant (audit) | Partial — proof needs post-first-frame mount, build |
| Relay enter (bob/mara) | `.transition(enter_rise())` (`:423`, `:513`) | As above | Partial, same proof debt |
| Approval card entrance | Tile `vm_a_state_tile` has **no** transition/motion (`:1096-1124`) | **Missing — instant** | Fail — inline card gets `.transition(enter_snap())` [variant, M19] |
| Paused banner/tile | Same tile, no transition; amber dot static (`:1244-1257`) | **Missing — instant** | Fail — same `enter_snap()` fix [variant, M12 frame] |
| Composer slot swap Mic/Send/Stop | Slot only `token_press_motion(INSTANT,SNAP)` (`:1362`); `draft_empty` fill/border/arrow-colour swap instant, no `.motion`/crossfade; specimens static circles | **Jumpy/missing — major area** | Fail — build: slot+glyph `.motion(SNAP)` 150ms crossfade (M13); variant: labelled frames |
| Hover / press buttons | `vm_a_button` press 0.97 `token_press_motion(INSTANT,SNAP)` + `hover_fill`, no `.motion()` on button (`:944-954`) | Press smooth-code; hover fill is an instant step | Partial — add `.motion(SNAP)` to specimen/live buttons |
| Transcript scroll edge | `scroll_edge_fade(16)` (`:1440`) | Present in code | Pass in code; scroll film owed [build] |
| Avatar breathe/blink | `avatar()` main.rs loops (audit §5), presence/header/dividers | Smooth subtle, filmed in messages capture | Pass; RM freeze is by design (audit G1) |

Motion proof **5/10**: loops and enters are real and filmed, but three major
areas (slot swap, approval entrance, paused entrance) are instant or absent,
and reduced motion is unproven — capped below the 7 floor.

### Remaining fixes — Messages A

- **M12 [P0][variant]** Specimen strip still ships inside the production
  composer zone (`vm_states_strip_a` is a child of `vm_composer_a:1382`):
  slot specimens + Empty/Streaming/Queued/Error/Approval/Paused tiles crowd
  the bottom fifth and steal transcript height — all six states shown
  simultaneously is demo data, not a screen. Fix: remove the strip from
  `vm_composer_a`; ship each state as its own labelled frame at production
  width — empty (M20), streaming partial in transcript, queued inline above
  composer, approval inline card (M19), paused inline, error inline.
  Rule: `design/anti-slop.md` Visual (demo data shipped);
  `design/states.md` "Empty states"/"Errors"; baseline M3.
- **M20 [P0][variant]** (new, boss floating-bot preference) The Empty
  specimen is not an empty chat: the tile reads only "Message shey" — no
  floating bot, no guidance, and it contradicts the Sidebar empty language.
  Fix: empty frame = centred floating bot identical to Sidebar SB21 —
  avatar 56px centred between header hairline and composer, name 15/600
  `TEXT` mt12 under it, guide "Message shey to start" 13px `TEXT3` mt4,
  composer below with the disabled slot. Same token everywhere (56 / mt12 /
  mt4) in both parts. Rule: identity §2 Signature A (empty hero ≥44px) +
  §2 checklist (A at hero size for wot empty states); `design/states.md`
  "Empty states" (guide + action); `design/taste.md` Consistency (one
  language per state); boss preference OQ6.
- **M21 [P1][variant]** (new) Specimen buttons are dead: `vm_a_button`
  (Send now / Retry / Approve / Deny / Resume) and `vm_a_remove_button`
  carry role + press_scale but **no `on_press`** (`:934-988`) — they
  animate and do nothing, the exact broken-flow pattern Memory B10 fixed.
  Fix: wire each to a scene-State toggle that changes its visible state
  (Retry → "Retrying…" disabled; Approve → check + "Approved";
  Send now → queued tile swaps to "Sent"; remove × → tile clears),
  following the Memory `varmem:*` toggle pattern. Rule:
  `design/anti-slop.md` Visual (broken flows);
  `design/tokens.md` "Contrast and accessibility floor" (every state).
- **M15 [P1][variant+build]** Relay clamp + toggle (OQ1): budget is now
  derived from constants (`body_w 600 / char_w 8.8 × 3`, `:498-500`) tied
  to no laid-out width, and "Show relay" has no `on_press` (`:573-597`,
  comment admits build item). Fix [variant]: wire Show relay ↔ Show less
  to a State toggle swapping clamped/full strings in place (no height
  tween), and lift `600` to the one body-width token both `max_w(600)`
  and the budget read. Fix [build]: recompute from measured laid-out
  width on resize. Rule: identity §2 Signature C ("clamped to 3 measured
  lines"); `design/taste.md` ugly data; baseline M9.
- **M13 [P1][build, variant frames]** Composer slot states (OQ1): hover
  (one step to `TEXT2`) and disabled-on-empty now exist in code; what is
  missing is the neutral focus ring (no helper in harness, comment
  `:1336-1338`) and any filmed Mic→Send→Stop swap — the strip shows all
  three slots statically side by side, which is a specimen row, not a
  swap. Fix [variant]: ship three labelled slot frames (Mic / Send /
  Stop + disabled) from M12's frame set, each carrying
  `.motion(motion::SNAP)` so state fills tween. Fix [build]: 1px `TEXT`
  focus outline offset 2px on slot + field (`.motion(SNAP)` step); film
  draft-empty→typed→running swap as a 150ms `motion::SNAP` crossfade on
  slot fill + glyph (transform/opacity only) — the round-4 instant
  fill/icon swap is the jump to kill. Rule:
  `design/tokens.md` "State colors" + focus floor; identity §1.5.5
  (focus always neutral); `design/motion.md` "Timing budgets".
- **M16 [P1][variant+build]** Thinking row (OQ1): verb is still the
  designer string baked into the root (`:1423` "Checking the three
  indexes · 12s") with no run-status source, and there is still no
  reduced-motion branch — orbit rotation under RM is unverified and the
  comment defers it (`:353-355`). Orbit `.fps(30)` pacing is now in code
  and the round-4 film animates, credit — but the core scale loop has no
  `.fps(30)`, so it stays display-rate (audit G2 idle-freeze risk); add
  `.fps(30.0)` to the core `LoopSpec::scale` too. Fix [variant]: add a labelled
  reduced-motion specimen frame — static 3-dot mark, no rotation/scale
  loops, same verb line. Fix [build]: verb + elapsed from the run status
  event; film orbit crops RM on/off + fps A/B (audit §7). Rule:
  `design/motion.md` "Reduced motion"; `design/states.md` "Loading by
  wait time"; `design/psychology.md` "The honesty line"; baseline M8.
- **M19 [P1][variant]** Approval tile is still thinner than the real
  card: "bash · Write risk · Approve / Deny" with no operation summary,
  no guardian verdict line and no entrance motion (tile has no
  transition token). Fix in M12's approval frame: inline card carrying
  `.transition(enter_snap())` (SNAP, 150–200ms) at transcript width —
  tool + risk chip, plain-words operation line
  ("Run this command: …"), guardian line when autonomous ("Guardian:
  allowed — {secret purpose}"), buttons "Allow once" (primary) / "Deny".
  Paused copy is now correct ("Needs approval" + Resume) — keep.
  Rule: `design/states.md` "Errors" (what + do + control); identity §3.9
  state word carries meaning; round-3 M19.
- **M17 [P2][variant]** Bullet proof still owed (boss note): slot math
  is right (6px dot, 14px slot, 8px gap) but no 100% crop was shipped,
  and at snap scale the dot still crowds the capital. Fix: ship a 100%
  crop of the bullet list at production width in round 5; if dot-to-word
  reads <8px there, widen slot 14→16px (dot-edge gap 12→13px) — numbers
  are the whole fix, no restyle. Rule: `design/tokens.md` "Spacing"
  (exact alignment); identity §5.3 belly-check.

### Next Round instruction — Messages A

1. Delete the specimen strip from the composer (M12); ship six labelled frames at production width — empty, streaming, queued, approval (M19), paused, error.
2. Empty frame = centred floating bot matching Sidebar SB21 token-for-token (avatar 56, name mt12, guide mt4, vertically centred) (M20).
3. Wire every specimen button + Show relay/Show less to State toggles that visibly change state (M21/M15 variant part); lift the 600 body-width token.
4. Slot Mic/Send/Stop as labelled frames (M13 variant); thinking gets a static-dot reduced-motion specimen frame (M16 variant); 100% bullet crop or slot 16px fallback (M17).
5. Animation additions (exact tokens, boss will film + frame-diff): slot specimens + buttons gain `.motion(motion::SNAP)`; approval inline card `.transition(enter_snap())`, paused tile/card same; thinking core loop gains `.fps(30.0)`; build film: slot Mic→Send→Stop swap as 150ms `motion::SNAP` crossfade (fill+glyph), focus-ring SNAP step, RM on/off orbit crops (static 3-dot under RM) (M13/M16/M19).

---

## Memory B — compact hairline rows

Page structure: header [owner blob 28] "Memory" 24px / "Launch Bot · private
unless marked shared" + search pill right (drawn magnifier) → 4-segment filter
track (All facts selected) → states strip (4 tiles: Empty / No results /
Error / Loading) → hairline rows: kind chip (● Fact / ◆ Preference) · stars ·
#id · Shared word · #tags → body 14px (expanded #42, clamped #43 with long
URL intact, muted forgotten #7) → bottom line (recalled/learned left;
Make shared/private + Forget + Show all/less right; forgotten "Forgotten" +
neutral Undo pill).

Boss notes verified with my own eyes: states strip visible in shot **yes**
(now directly under the filter, above the fold — the round-3 invisibility
is fixed as evidence); skeleton bars present in the Loading tile (shape
mismatch, B16); Undo neutral pill **yes** (dark raised pill, TEXT label,
no teal); kind chips drawn **yes** (circle Fact / diamond Preference pills
readable at snap scale).

Credited improvements: B10 fixed properly — `quiet_button` takes a real
`on_press`, segments filter the list, Show all/less, Make shared/private,
Forget→Undo, Clear/Retry/Go-to-chat all toggle scene state (code
`:648-653, 728-786, 993-1020`); B13 fixed (Undo neutral); B14 fixed
(search magnifier + kind shapes drawn, 16px); B15 fixed (no segment press
scale, SNAP selection); B11 evidence fixed (all four states in shot with
controls: empty guide + Go to chat, no-results naming "shameel" + Clear,
error + Retry); type/meta/bottom-cluster discipline from round 3 kept;
long URL token kept whole as ugly-data proof.

| Category | Round 3 | Round 4 | Δ |
|---|---|---|---|
| Identity | 5 | 6 | +1 |
| Colour discipline | 6 | 8 | +2 |
| Components | 5 | 7 | +2 |
| Minute detail | 6 | 6 | 0 |
| States | 4 | 6 | +2 |
| Motion proof | 4 | 4 | 0 |
| Copy | 7 | 8 | +1 |

**Overall 6.4 — FAIL** (45/7; bar 8.5, Minute/States/Motion < 7). Delta vs
round 3 +1.1. Motion held at 4 under the boss priority: row enters exist in
code, but skeleton is dead-static, expand/Forget swaps are instant, search
focus has no state, and nothing is filmed.

**Motion inventory — Memory B:**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Row enter stagger | `row_b` `.motion(SNAP)` + `.transition(enter_snap())` + `enter_in_instant` + `enter_delay(idx*0.03)` (`:1045-1048`) | Code smooth (SNAP offset+fade, 30ms stagger); first-frame/unprompted mounts land instant (audit §2), so a scene `--video` first frame cannot show it | Partial — proof needs post-first-frame/scripted mount [build] |
| Filter segment selection | Seg `.motion(SNAP)` (`:647`), no press_scale (correct) | Selected fill swaps discretely between segments; no sliding pill; SNAP may tween fill only | Jumpy discrete — film it; sliding pill via absolute `.motion(MORPH)` pill [build if pursued] |
| Show all/less expand | **Explicit instant layout swap**, comment `:850-851` "swaps layout instantly, no height tween"; row `.motion(SNAP)` only | **Jumpy — major area** | Fail — row container `.motion(motion::REFLOW)` for the layout change + film (B18) |
| Forget → Undo swap | Toggle instant; Undo uses `quiet_button` `.motion(SNAP)` press only (`:185-187`) | **Jumpy** content swap | Fail minor — bottom line `.transition(enter_snap())`, Undo pill `token_press_motion(INSTANT,POP)` |
| Skeleton pulse | **Zero loops in file** (grep: no `looping`/`sequence`); bars static `SURFACE2`, comment "no shimmer loop" | **Dead static** (RM-safe by accident) | Fail per boss smooth rule — bars get `LoopSpec::opacity` pulse `.fps(30)`; RM specimen frame stays static (B16/B18) |
| Search focus | Field `.motion(SNAP)` (`:559`); pill border static `BORDER2`, no focus ring/transition in code | **Missing** focus state/animation | Fail — build neutral focus ring stepped with `.motion(SNAP)`; variant labelled focused frame |
| Row action hover/press | `quiet_button` `.motion(SNAP)` + `hover_fill` + press 0.97 `token_press_motion(INSTANT,SNAP)` (`:185-194`) | Press/hover smooth-code | Partial pass — group hover reveal itself absent (B12) |
| List scroll edge | `scroll_edge_fade(16)` (`:1158`) | Present | Pass in code; film owed |

Motion proof **4/10**: enters and presses exist in code, but expand,
Forget→Undo, skeleton and search-focus are instant or dead, and no film
proves any of it — capped below the 7 floor.

### Remaining fixes — Memory B

- **B11 [P0][variant]** States are visible but misplaced: the strip now
  sits permanently atop the production list (`:1139-1141`), showing
  Empty + No-results + Error + Loading simultaneously above real facts —
  useful evidence, impossible screen (same defect as Messages M12).
  Fix: remove the strip from the page; ship the four states as separate
  frames that *replace* the list (empty page with guide + Go to chat,
  no-results page naming the query + Clear search, error page + Retry,
  loading page = skeleton rows per B16). In those frames, state buttons
  left-align to the tile padding edge — in the round-4 snap "Go to chat /
  Clear search / Retry" float centred under left-aligned text.
  Rule: `design/anti-slop.md` Visual (demo data shipped);
  `design/states.md` "Empty states"/"Errors"/"Skeletons"; baseline B7.
- **B12 [P1][build]** Hover reveal unwired (OQ2, **block**): actions are
  pinned-visible at full weight on every row; code comment `:853-856`
  cites no group-hover callback in the harness patterns. Pinned-visible
  is an acceptable *interim specimen* and a defensible touch fallback,
  but identical-rubric §4/§5.4 require hover/focus reveal — it does not
  pass. Fix [build]: row group hover/focus reveals Make shared/private +
  Forget (opacity only, 150ms), Show all/less stays pinned whenever the
  row is clamped/expanded; ship rest + hover frames or film. No variant
  fake: do not simulate reveal with a static dimmed state.
  Rule: identity §4 Memory ("actions right revealed on hover/focus");
  `design/states.md` "Destructive actions"; baseline B7.
- **B18 [P1][variant+build]** (new) Motion proof still absent, with
  named dead/instant areas (see inventory): expand is an explicit
  instant layout swap, Forget→Undo swaps instantly, skeleton has zero
  loops, search focus has no state. Fix [variant]: skeleton bars get
  `LoopSpec::opacity(...).fps(30)` pulse (RM specimen frame static);
  row container gets `.motion(motion::REFLOW)` so Show all/less layout
  animates instead of jumping; bottom line gets
  `.transition(enter_snap())` and Undo pill
  `token_press_motion(INSTANT, motion::POP)`. Fix [build]: film row
  stagger on a post-first-frame mount, segment switch, expand,
  Forget→Undo→restored, skeleton→content, search focus ring step,
  RM-on skeleton (identical static frame) + expand. Rule:
  identity §6 "Motion proof" (video within budgets);
  `design/motion.md` "Timing budgets"/"Reduced motion".
- **B16 [P2][variant]** Skeleton bars don't match the real row: the
  Loading tile shows four generic bars vs the real three-line row
  (chip+meta / body / bottom line). Fix in B11's loading frame:
  skeleton rows in real shape — 72×24 chip bar, meta bar, two body bars
  (100% / 70%), bottom bar 40% — `SURFACE2` on `APP_BG` pulsing via
  `LoopSpec::opacity(...).fps(30)` (boss smooth rule); the reduced-motion
  specimen frame is the same bars static. Rule: `design/states.md`
  "Skeletons" (matches real layout, respect reduced motion);
  `design/motion.md` "Reduced motion"; baseline B16.
- **B17 [P1][variant]** Narrow frame still not captured (OQ3): header
  wraps and search shrinks in code (`flex_wrap`, `min_w(0)`,
  `max_w(240)`, `:573-625`) but no ~800px frame proves it. Fix: capture
  one ~800px wide frame (375px if the harness allows) — search full-width
  under title, segmented labels fit or truncate, meta lines wrap inside
  rows, no horizontal overflow. Rule: `design/done.md` "Craft" (375/768/
  1440, 200% text); identity §5.4.

### Next Round instruction — Memory B

1. Delete the states strip from the page top; ship empty / no-results / error / loading as frames that replace the list, state buttons left-aligned (B11).
2. Loading frame uses real-row skeleton shape (chip bar, meta, 2 body bars, bottom bar) at SURFACE2 pulsing `LoopSpec::opacity(...).fps(30)` — RM specimen frame static (B16/B18).
3. Capture the ~800px narrow frame proving header wrap + search shrink (B17).
4. Keep B10 wiring exactly as-is (segments, toggles, Forget→Undo) — it is the model the other parts now copy.
5. Animation additions (exact tokens, boss will film + frame-diff): row container `.motion(motion::REFLOW)` for Show all/less; bottom line `.transition(enter_snap())` + Undo `token_press_motion(INSTANT, motion::POP)`; skeleton `LoopSpec::opacity` pulse `.fps(30)`; search focus ring `.motion(SNAP)` step [build]. Build film: post-first-frame row stagger, segment switch, expand, Forget→Undo, skeleton→content, group hover reveal with Show-all pinned (B12, blocks pass per OQ2), RM static skeleton/expand crossfade (B18).

---

## Settings A — reference modal shell

Page structure: left rail 200px (General selected raised pill, Basics,
Learning, Guard, Compaction, Embeddings) | hairline | right pane:
"Settings" title + drawn-X close → Basics card (Default model + Default wot
side-by-side label-above pills, model popover floating open under its pill,
Effort segmented High, Approval segmented Auto) → Learning card (Passive
ON, Embeddings OFF switches) → Guard heading + Stuck-detection row clipped
by the pinned footer at the frame edge → pinned footer (Unsaved changes ·
Revert · Save white pill).

Boss notes with my own eyes: rail icons readable **verified** — gear cog
(selected, white on raised pill, centre hole visible), sliders (bars +
knobs), book (Learning), shield (Guard), tapered stack (Compaction), dot
grid (Embeddings) all read at 16px in the snap; the round-3 dingbat mush is
gone (S11 fixed, OQ4). ON vs OFF switch distinction **subtle — verified**:
both tracks read dark grey, white thumb differs only by position. Open
model popover covering summary text behind it: **correct behaviour, not a
flaw** — a floating popover (§3.3, one level lighter, anchored 4px under
its pill) occludes flow beneath it and flow correctly does not move; the
minute flaw is its hard-coded 312px width (S20). Pinned footer clipping
the Guard/Stuck row mid-switch at the bottom of the frame **verified as
evidence** (scroll viewport edge in the snap; the app clips correctly at
the scroll box, but no second scrolled frame was shipped — S16).

Credited improvements: S11 fixed (drawn constructions per spec, gear reads
cog); S12 fixed (absolute popover, flow immobile, selected row raised +
drawn check); S15 fixed (Compaction tier segmented, code `:1025` —
invisible in shot, S16); S17 fixed (drawn chevron rotating when open,
drawn ×, drawn check); S14 mostly fixed (segments store selection, pills
toggle, rail stores selection, switches toggle, menu options store +
close, Save cycles dirty→saving→saved — all in code); switch thumb now
near-white in both states (S13 anatomy half-fixed); footer states exist
in code (S18 half-fixed). Zero saturated chrome; launch-bot mini-blob in
the wot pill is the one lawful per-wot spend.

| Category | Round 3 | Round 4 | Δ |
|---|---|---|---|
| Identity | 6 | 7 | +1 |
| Colour discipline | 7 | 8 | +1 |
| Components | 5 | 7 | +2 |
| Minute detail | 4 | 5 | +1 |
| States | 4 | 5 | +1 |
| Motion proof | 3 | 3 | 0 |
| Copy | 6 | 7 | +1 |

**Overall 6.0 — FAIL** (42/7; bar 8.5, Minute/States/Motion < 7). Delta vs
round 3 +1.0. Motion held at 3 under the boss priority: presses exist, but
page/groups have no enter transition at all, segmented/dropdown/chevron
swaps are instant, the switch slide is an unproven layout flip, saving has
no animation, and nothing is filmed.

**Motion inventory — Settings A:**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Page / group enter | **No** `transition`/`enter_*` anywhere in file (grep 0); `group_a`/root static | **Missing — instant mount** | Fail — each group `.transition(enter_snap())` with `enter_delay(idx*0.03)` stagger like Memory [variant] |
| Rail selection move | `rail_item_a` `.motion(SNAP)` + press token (`:419-421`) | Selected fill swaps discretely; no sliding pill | Jumpy discrete — film; sliding pill [build] only if discrete fill reads jumpy on film |
| Segmented selection slide | Segments have **no `.motion()`**, no press (by design), `hover_fill` only (`:218`) | **Jumpy — instant fill swap, major area** | Fail — add `.motion(motion::SNAP)` to every segment [variant]; film 150–200ms selection |
| Switch slide | Track `.motion(SNAP)` (`:477`), thumb `.motion(SNAP)` (`:488`), state by `justify_end` layout flip (`:479-481`) | **Jumpy/unproven** — layout justify change likely snaps thumb position (transform-only rule) | Fail major — thumb+track `.motion(motion::MORPH)`, film thumb crop (S13) |
| Dropdown open/close | Pill `.motion(SNAP)` (`:163`); menu `pill_menu_a` **no transition** (`:674-682`); chevron arms rotate-value swap, chevron el **no `.motion`** (`:64-85`) | **Jumpy** — menu pops in, chevron flips instantly | Fail — menu `.transition(enter_snap())`; chevron wrapper `.motion(SNAP)` so rotation tweens 150ms [variant] |
| Save dirty→saving→saved | `save_button_a` `.motion(SNAP)` (`:537`); fill/label swap per press; **no spinner/loop** while saving | **Jumpy/dead saving state** | Fail — "Saving…" label pulses `LoopSpec::opacity(...).fps(30)` (caret pattern), fixed 104px; saved check `.transition(enter_snap())` |
| Invalid tokens shake | Field `.motion(SNAP)` press only (`:728`); error text static (`:737`); **no shake/sequence** | **Missing** | Fail — error text `.transition(enter_snap())` on appear + field one-shot shake via `.sequence(...)` x ±4px copying main.rs blink-sequence pattern [build verify]; RM: no shake |
| Hover / press controls | Pills/rail/menu options `.motion(SNAP)` + press 0.97 `token_press_motion(INSTANT,SNAP)` + `hover_fill` | Press smooth-code, unfilmed | Partial pass pending film |
| Pane scroll edge | `scroll_edge_fade(16)` (`:1243`) | Present | Pass in code |

Motion proof **3/10**: presses are the only animated behaviour; every
state-change area (segment, switch, dropdown, save, invalid, page enter)
is instant or absent, and no film exists — capped at baseline.

### Remaining fixes — Settings A

- **S16 [P0][variant]** Second scrolled frame still missing (OQ4): Guard
  tokens-invalid specimen, Stuck switch (full row), Compaction segmented
  track and Summary-model long-name truncation are all below the fold or
  clipped by the footer in the only frame. Fix: ship a second frame
  scrolled to Guard/Compaction proving, in shot: Stuck switch full row,
  tokens field (no chevron, comma value, red inline error, value kept),
  4-segment Compaction track, long model name truncating inside its
  216px pill. Rule: `design/states.md` "Errors" (inline, keep typed);
  `design/anti-slop.md` Visual (content clipped at edges);
  identity §5.4.
- **S13 [P1][variant+build]** Switch state too subtle (boss verified):
  ON `BUBBLE_BOT` vs OFF `SURFACE2` is one faint token step, rim is a
  uniform 1px border (no lighter top rim), thumb is flat `TEXT` (no ~5%
  gradient), and the "≈9–12:1" claim is a code comment with no measured
  ratios. Fix [variant]: ON fill `BORDER3` + 1px top rim bar (absolute
  1px strip across the track top, rim colour), OFF stays `SURFACE2`/
  `BORDER2`, white thumb both states; publish measured thumb/track
  ratios (tool, both ≥5:1) in the round-5 reply; thumb and track move
  from `.motion(SNAP)` to `.motion(motion::MORPH)` so the slide tweens
  instead of snapping via `justify_end`. Fix [build]: film the
  150–200ms MORPH slide (thumb crop, frame-diff) + hover/focus/disabled
  specimens. Rule: identity §3.8
  "Switch" + §5.3 (on/off distinguishable in greyscale);
  `design/ideals.md` "Switch" Relationships; `design/tokens.md`
  "Contrast and accessibility floor"; baseline S6.
- **S19 [P1][variant]** (new, S14 remainder) Two controls are still dead
  stubs: the Max-run-tokens field is a `role("button")` el with
  press_scale and **no `on_press`** (`:714-735`) — it cannot be typed
  into; the header Close × has press styling and no handler
  (`:1097-1125`). Fix: tokens field becomes a real `text_input`
  specimen (shows `120,000`, invalid red line under it, value kept) or
  drops its button role and is labelled a static specimen; Close ×
  toggles a "closed" specimen state in `expanded`. Rule:
  `design/anti-slop.md` Visual (broken flows);
  `design/states.md` "Errors" (form validation in the field).
- **S18 [P1][variant]** Footer states cycle in code but only dirty is in
  shot. Fix: ship three labelled footer frames — clean (Save disabled
  `SURFACE2`/`TEXT3`), saving (fixed 104px "Saving…"), saved (drawn
  check + "Saved", Save disabled) — capture them, don't just toggle
  them. Rule: `design/states.md` "Loading by wait time" + "Success";
  identity §5.4; baseline S7.
- **S20 [P2][variant]** Model popover width is a hard-coded 312px at the
  720 measure (`:913`, comment admits the assumption) — at any other
  pane width it will miss its pill. Fix: render the model menu like the
  wot/summary menus (child of the pill wrapper, `w_full` at pill width,
  absolute 4px under), delete the 312 constant. Shadow recipe is
  [build] if the harness gains one; the `SURFACE2` + `BORDER2` edge
  already separates it in the snap. Rule: identity §3.3 (anchored under
  pill, width = max(pill, 200px)); `design/tokens.md` "Spacing" (no
  arbitrary values).
- **S21 [P1][variant+build]** (new) Motion areas are instant or absent
  (see inventory): no page/group enter, segmented selection has no
  `.motion`, dropdown menu pops in with an instant chevron flip, saving
  has no loop, invalid has no shake. Fix [variant] exact tokens: groups
  `.transition(enter_snap())` + `enter_delay(idx*0.03)`; every segment
  `.motion(motion::SNAP)`; dropdown menu `.transition(enter_snap())` +
  chevron wrapper `.motion(motion::SNAP)` (rotate tweens 150ms);
  "Saving…" label `LoopSpec::opacity(...).fps(30)` pulse at fixed
  104px; saved check `.transition(enter_snap())`; invalid error text
  `.transition(enter_snap())` + field shake `.sequence(...)` x ±4px
  one-shot copying main.rs blink-sequence pattern (RM: no shake).
  Fix [build]: film group enter, rail/segment selection, switch MORPH
  slide, dropdown open/close, Save cycle, invalid shake + RM
  crossfades; frame-diff must show intermediate frames in each.
  Rule: identity §6 "Motion proof"; `design/motion.md` "Timing budgets".

### Next Round instruction — Settings A

1. Ship the second scrolled frame: Stuck row full, tokens field with red inline error (no chevron), Compaction segmented, long summary-model name truncating in its pill (S16).
2. Switch: ON track `BORDER3` + top rim bar (OFF unchanged), measured ≥5:1 ratios published (S13 variant part).
3. Wire tokens as a real text-input specimen + Close × toggle (S19); capture footer clean/saving/saved as three labelled frames (S18).
4. Model popover width from its pill wrapper, delete the hard-coded 312 (S20). Keep rail icons exactly as drawn — S11 is done (OQ4).
5. Animation additions (exact tokens, boss will film + frame-diff): groups `.transition(enter_snap())` + `enter_delay(idx*0.03)`; every segment `.motion(motion::SNAP)`; switch thumb+track `.motion(motion::MORPH)`; dropdown menu `.transition(enter_snap())` + chevron wrapper `.motion(SNAP)`; "Saving…" `LoopSpec::opacity(...).fps(30)` pulse, saved check `enter_snap()`; invalid error `enter_snap()` + field shake `.sequence(...)` x ±4px one-shot, none under RM. Build film all of the above incl. RM crossfades (S13/S21).

---

## Sidebar — current-fixed (which==1)

Page structure: fixed top (pt12 + 20px spacer → [+ New chat white pill |
drawn magnifier circle]) → scrolling middle (Wots label + "New wot";
uniform h44 bot rows avatar28, first selected neutral fill; Chats label +
32 chat rows h34 — all inside the scroll) → pinned footer (hairline ·
Library/Workspace nav — below fold at 800px, visible in tall evidence ·
daemon banner raised box · Settings row · user row). Right pane: header
[blob 28] Launch Bot / Running · @launch-bot + drawn … button → **centred
floating empty bot** (blob 44 + name + "Message Launch Bot to start") →
composer with disabled 36px slot. Below the main frame in the same snap:
"Menu states" specimen box (closed bar, open bar + menu card).

Boss notes with my own eyes: Library/Workspace drawn icons exist and are
legible **in the tall evidence only** (Memory bars, Skills badge, MCP plug,
Jobs clock, Secrets key all read at tall scale) but at 800px the first
view hides Library entirely behind Wots + Chats — **verified, and not
acceptable IA** (SB20: primary nav must not sit after an unbounded list;
pinned above the daemon banner is the fix, see below). Daemon banner
raised box in footer **verified distinct** (SURFACE2 box, BORDER2, amber
dot, Retry pill — no longer reads as a chat row, SB12 fixed). Menu-states
specimen box large empty middle **verified** (bars top-left, menu card
bottom-right, ~40% of the box empty between them — SB15). Settings gear
drawn **verified** (footer row + menu). Floating bot: with the boss
preference this is now scored as a signature **plus** — the centred blob
+ name is the product's face in the pane; its flaws are polish items
(SB21), not grounds for removal, and the tile row stays deleted (OQ6).

Credited improvements: SB11 fixed (no tiles, uniform h44 rows, selected =
neutral fill only, exact `ACCENTS[bot.accent]`); SB13 fixed (32px top
inset total, pill near the top); SB14 fixed except Memory icon (SB23) —
magnifier, plus bars, overflow dots, chevrons, clock, key, plug, badge,
person and delete-× all drawn and readable in tall/menu evidence;
SB12 fixed (banner anatomy above); SB18 fixed (shared 36px slot token,
disabled specimen shown); SB19 fixed in kind (real floating empty state);
press unified 0.97 SNAP; avatar breathe/blink restored via real
`avatar()` in rows and empty face (code-verified, film owed SB17). Pinned
footer proof in tall: Settings + banner + user stay put below 32 chats
with no half-row bleed at the boundary.

| Category | Round 3 | Round 4 | Δ |
|---|---|---|---|
| Identity | 6 | 8 | +2 |
| Colour discipline | 5 | 8 | +3 |
| Components | 4 | 6 | +2 |
| Minute detail | 3 | 5 | +2 |
| States | 4 | 5 | +1 |
| Motion proof | 3 | 3 | 0 |
| Copy | 6 | 7 | +1 |

**Overall 6.0 — FAIL** (42/7; bar 8.5, Components/Minute/States/Motion < 7).
Delta vs round 3 +1.3. Motion held at 3 under the boss priority: avatar
breathe/blink is restored, but the floating hero does not float, menu and
banner entrances have no transition, selection never moves, and no Sidebar
film exists. Identity +2 is the floating-bot preference applied: the
centred hero blob + name is a signature (cover-the-logo passes on roster
blobs + floating hero); tile-row colour is not missed, per OQ6.

**Motion inventory — Sidebar (which==1):**

| Element / area | Animation in code (source) | Smooth / jumpy / missing | Verdict |
|---|---|---|---|
| Bot avatar breathe/blink | `avatar()` main.rs loops (audit §5: root `LoopSpec::scale` 3.2s 0.99–1.015, blink repeating `.sequence` ~3.9s, eyes `.motion(SNAP)`) on every row (`:1017`) | Smooth subtle in code; display-rate loops, no `.fps` pacing (audit G2 idle risk) | Partial pass — film crop owed; pace loops `.fps(30)` [build] if film shows freeze |
| Centred floating bot (empty) | Same `avatar()` breathe/blink at 44px (`:1626`); **no float/translate loop** (grep: zero `looping` in file) | Breathe present, **float missing** — static in space | Fail per boss floating signature — wrapper float `.sequence(repeating, y ±4px, ~2.4s)` copying main.rs blink pattern; RM static (SB21/SB17) |
| Row hover / selection | Rows `.motion(SNAP)` + `hover_fill` + press `token_press_motion(INSTANT,SNAP)` (`:1009-1012` etc.); selection static (`i==0`, bot/chat `on_press` empty) | Hover/press smooth-code; **selection animation missing** (never moves) | Partial hover, fail selection — wire SB22, then selected fill `.motion(SNAP)` filmed |
| Menu open/close | Menu card **no transition** (`:1818-1831`); main … button **no `on_press`** (`:1596-1615`) | **Missing in main frame**; specimen is static | Fail — menu `.transition(enter_snap())`, … press toggles it (SB22/SB15); film 150–200ms |
| Scroll edge fade | `fixed_scroll_middle` **no fade by design** (`:506-517`, hard clip SB1); `scroll_edge_fade(16)` exists only in excluded B helper (`:298`) | Hard cut at footer edge — correct anti-bleed clip, abrupt edge | Accept hard clip, do **not** re-add fade (ghost half-row, SB1); film scroll proving no bleed |
| New chat press | Press 0.97 `token_press_motion(INSTANT,SNAP)` + `.motion(SNAP)`, wired `new_chat` (`:1521-1524`) | Smooth-code | Partial pass pending film |
| Daemon banner enter | Banner row **no transition/motion** (`:1314-1366`); only Retry press token | **Missing — instant** appear on offline flip | Fail minor — banner `.transition(enter_rise())` (SETTLE); RM: opacity crossfade only |
| Search toggle | `fixed_search_btn` `.motion(SNAP)` press, flips `search_open` (`:984-989`); no search field animation in fixed top | **Jumpy/missing** field state | Fail minor — search field `.transition(enter_snap())` + `.motion(SNAP)` width step when open [variant/build] |
| Composer send slot (pane) | Press token SNAP + hover (`:1727-1730`), disabled specimen static | Partial (swap governed by Messages M13) | Partial |

Motion proof **3/10**: avatar loops keep every row alive, but float, menu,
banner, search-field and selection motion are absent and nothing Sidebar-side
is filmed — capped at baseline despite the restored loops.

### Remaining fixes — Sidebar

- **SB20 [P0][variant]** Library/Workspace buried (boss question,
  answered: **must pin**): nav order is Wots → 32 Chats → Library →
  Workspace (`:1435-1488`), so at 800px Library is unreachable without
  scrolling past an arbitrarily long chat list; tall evidence legibility
  does not cure first-view invisibility. Fix: move Library label +
  Memory/Skills/MCP-servers rows and Workspace label + Jobs&Runs/Secrets
  rows out of the scroller into the pinned footer block, directly above
  the daemon banner with the footer hairline above Library; scrolling
  middle becomes Wots + Chats only. Ship the 800px frame proving Memory
  visible without scrolling and Settings/banner/user still pinned below
  the Library block. Rule: identity §4 (three zones; pinned bottom is
  where primary nav lives so it can never be scrolled away);
  `design/done.md` "Craft" (works at all widths); identity §5.4
  (30-chat frame proving the pin).
- **SB15 [P0][variant]** Specimen box stretches and frames are still
  stacked: the "Menu states" box fills leftover height so the menu card
  sits far below its … button across an empty middle (code `:1869-1878`
  row is inside a grow child), and the main frame is still compressed
  above it — the same one-snap-two-frames defect as round 3. Fix: box
  shrink-hugs content (no grow; menu row `pt(8)` directly under the open
  bar, box `pb(8)`), menu anchored 8px under its button right-aligned;
  ship main frame alone at full height (800px + tall) and the menu-states
  frame as a separate labelled snap. Rule:
  `design/anti-slop.md` Visual (clipped edges, demo data shipped);
  identity §5.4; baseline SB10.
- **SB21 [P1][variant]** Floating empty bot — keep and polish, do not
  remove (boss preference, OQ6): it currently sits at `pt(48)` in the
  upper third with avatar 44, name mt12, and ~60% dead space below to the
  composer; face is always idle (`avatar(...,0,false)`) even though the
  header says Running. Fix exact: avatar 44→**56**, vertically centred
  in the body between hairline and composer (equal grow spacers above/
  below the face+name+guide group), name 15/600 mt16, guide 13px TEXT3
  mt4 unchanged ("Message {bot} to start"), face running flag = header
  status, and the group actually floats: wrapper carries a gentle
  repeating float `.sequence(repeating y-offset ±4px, ~2.4s)` copying
  the main.rs blink-sequence pattern, on top of `avatar()` breathe/
  blink (RM specimen: static, no float). Composer stays put (disabled
  slot is correct for empty).
  Rule: identity §2 Signature A (hero ≥44px; state lives in the face —
  eyes widen when running); `design/states.md` "Empty states";
  `design/taste.md` signature/contrast move.
- **SB16 [P1][variant]** Selected chat title still squeezed to
  "Launch e…": delete × is absolute at x198 over the tag zone plus a 28px
  in-flow spacer (`:1092-1122`), so title, tag and × compete and the
  title truncates first. Fix: remove the in-flow spacer entirely; ×
  absolute at the row's right edge (24px slot, right:4), tag pinned
  right before it, title `min_w(0)` truncating last; ship a frame where
  the selected row's long title ("Launch email subject lines") shows
  ≥12 characters before the ellipsis. Rule: `design/tokens.md`
  "Spacing"/"Type"; identity §4 chat rows (title ellipsis, delete on
  hover/focus only); baseline SB9.
- **SB22 [P1][variant]** Dead presses across the shell: bot rows, chat
  rows, delete ×, user-menu chevron, daemon Retry and Persona menu item
  all carry `on_press(|_| {})` or no handler (header … button has none);
  they press-animate and do nothing. Fix: wire scene toggles — bot row
  press moves the neutral selected fill, chat row press moves chat
  selection, delete press removes the row with an Undo affordance,
  header … press opens the menu specimen in the main frame, Retry swaps
  the banner to its connected state, Persona press shows its state —
  or drop the button role from any control that cannot act.
  Rule: `design/anti-slop.md` Visual (broken flows);
  `design/states.md` "Destructive actions" (prefer undo).
- **SB23 [P2][variant]** Memory icon reads ≡ (OQ5): the SB14 spec
  construction (three 12×2 bars, middle offset x=3) renders as a
  hamburger at 16px — the 1px offset is invisible. Fix exact: bars at
  (2,3) 12×2, (5,7) 10×2, (2,11) 12×2 — asymmetric stacked sheets,
  still one colour, same slot; verify recognisable as layers (not
  list/menu) at 100% in both tall frame and menu specimen. Rule:
  `design/tokens.md` "Icons" (one family, recognisable); SB14
  acceptance line (mush at 100% fails the item).
- **SB17 [P1][variant+build]** Motion proof owed (unchanged ID): avatar
  breathe/blink restored in code (credit) but float, menu enter, banner
  enter, search-field enter and selection moves are absent (inventory).
  Fix [variant] exact tokens: hero float `.sequence(repeating, y ±4px)`
  (SB21); menu card `.transition(enter_snap())`; daemon banner
  `.transition(enter_rise())`; search field `.transition(enter_snap())`
  + `.motion(SNAP)`; selected row fill `.motion(SNAP)` once SB22 wires
  selection. Fix [build]: film scroll against the pinned footer (hard
  clip, no fade re-added), menu open/close, search toggle, selection,
  hero breathe+float crop, New-chat press, banner appear, RM static
  avatar (eyes open, no float) — frame-diff must show intermediates.
  Rule: `design/motion.md` "Hard rules"/"Reduced motion"; identity §6
  "Motion proof".

### Next Round instruction — Sidebar

1. Pin Library + Workspace nav in the footer directly above the daemon banner (hairline above Library); scroll middle = Wots + Chats only; prove it at 800px with 32 chats (SB20).
2. Floating empty bot stays and is strengthened: avatar 56, vertically centred between hairline and composer, running eyes from header status, name mt16, wrapper float `.sequence(repeating, y ±4px, ~2.4s)` over `avatar()` breathe/blink (SB21). Tile row does not come back (OQ6).
3. Menu-states box hugs its content (no grow, menu 8px under its … button); main frame and menu frame ship as separate labelled snaps (SB15).
4. Chat-row delete out of flow (no spacer, × at right edge, title truncates last); wire or de-role every dead press (bot/chat/delete/…/Retry/Persona) (SB16/SB22).
5. Memory icon: middle bar x=5/w=10 so layers read as sheets, not ≡ (SB23). Animation additions (exact tokens, boss will film + frame-diff): menu card `.transition(enter_snap())`, daemon banner `.transition(enter_rise())`, search field `.transition(enter_snap())` + `.motion(SNAP)`, selected row fill `.motion(SNAP)`; build film scroll-pin (hard clip, no fade), menu, search, selection, hero breathe+float, New-chat press, banner appear, RM static avatar (SB17).

---

## Loop status

No part passes (bar: overall ≥8.5, no category <7). Round-5 variant work
above (M12/M20/M21, B11/B16/B17, S16/S19/S20, SB20/SB15/SB21/SB16/SB22/SB23)
closes every *evidence* gap that is fixable in the harness; the [build]
items (films, RM proof, focus rings, measured clamps, status-event verbs,
hover reveal per OQ2) are the remaining gate to 8.5 and must not be faked
in variant frames. Colour discipline is now ≥8 everywhere — the §1 law
holds in all four winners; the loop is now about frames, pins, and the
dead/instant motion areas inventoried above — every one needs its named
token (SNAP/SETTLE/MORPH/REFLOW/POP, `.transition(enter_*)`, paced
`.looping(...).fps(30)` / `.sequence(...)`) proven on boss-filmed video.
