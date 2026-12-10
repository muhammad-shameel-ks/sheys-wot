# Round 8 review — Sidebar re-score only (SB29/SB30)

Verdict: **PASS Sidebar — locked for build, 8.6 (60/70; bar 8.5 = 60/70,
no category below 7; minimum category 8).** Round 7 was 8.0 FAIL (56/70).
The delta is exactly the two minute variant fixes round 7 ordered, plus
motion evidence judged on code+log as briefed: SB29 removes Minute's sole
stated cap (11px icon labels), SB30 removes Copy's sole stated cap (MCP /
MCP servers), and the 179/180 video + tree-verified y625 clip lift Motion
on the same code+log basis Messages locked at in round 6. No other
category moves: Colour stays 8 (dark-only evidence), Components and
States stay 8 (active icon-cell and delete→Undo still unframed), Identity
stays 9. Build debts — RM/live films and the height query for full rows —
are carried below as ship gates, not variant blockers, per
`docs/design.md` §7. Messages A (8.7) remains locked and was not
re-scored; Memory 8.0 and Settings 8.1 are build-proof only and were not
re-scored this round.

Scope read (only these): `docs/design.md` (locked design);
`docs/tasks/round7-review.md` (Sidebar section, SB29/SB30, Next Round);
`docs/tasks/round6-review.md` (Sidebar OQ3 answer only);
`docs/research/identity-system.md` (icon/token rules);
`docs/review8/variant-sidebar-a.png`;
`docs/review7/variant-sidebar-a-tall.png`;
`docs/review7/icon-row-crop.png`;
`apps/desktop/src/variant_sidebar.rs` `which==1` (`fixed_icon_row`,
`fixed_overflow_menu`, `fixed_sidebar`/`current_sidebar_scene` path);
Shey `design/INDEX.md`, `design/motion.md`, `design/states.md`,
`design/done.md`, `design/anti-slop.md`. No other files read.

Evidence limits (bound every score): dark mode only — no light frame, no
200%-text frame this round. The R8 frame is the 800px short frame; the R7
tall frame and icon crop are credited only for what they proved and SB29/
SB30 did not change (tall pinning with 32 chats, icon legibility at 100%);
their 11px labels and "MCP servers" menu word are superseded by the R8
frame and code. Motion judged on code+log per brief: round-8 video
179/180 animating frames, clip boundary tree-verified by the designer
(scroll bottom y625, row gap). Cover-the-logo still passes (roster blobs
+ centred floating hero); re-colour test unchanged (only blobs/hero
resist a library recolour). Zero §1 violations in the `which==1` path:
neutral slate chrome (`TEXT`/`TEXT3`/`SURFACE`/`SURFACE2`/`BORDER2`),
saturated colour only in each wot's own blob/running dot
(`ACCENTS[bot.accent]`, sidebar rows), semantic `AMBER`/`GREEN_OK` dots
only for daemon state. No new hard-coded colour in the changed lines.

## Open question — answered

- OQ1 (design lock SB30 call): **Confirmed — "MCP" everywhere as the nav
  destination word (icon row and `…` menu alike), "servers" only in
  descriptive copy, never as the destination label. Rule:
  `docs/design.md` §3 Library icon row ("the nav word is MCP;
  descriptive copy may say servers"); identity §3.6 one verb per
  destination; `design/anti-slop.md` Copy (same action, same word).**

---

## Sidebar — current-fixed (which==1)

Page structure (R8 800px frame): fixed top (+ New chat neutral inverse
pill | search circle) → scrolling middle (Wots label + New wot; 6 uniform
bot rows, 28px faces, first selected; Chats label + h34 rows with @tag,
first selected) clipping cleanly on a row boundary — last visible chat
row complete, no half-row ghost at the footer hairline → pinned footer
(hairline · 5-cell Library icon row Memory/Skills/MCP/Jobs/Secrets,
drawn 16px icons over 13px labels · offline daemon banner + Retry ·
Settings gear row · user row). Right pane: header [blob 28] Launch Bot /
Running · @launch-bot + … → centred floating hero (56px + ground shadow +
name + guide) → composer → hugged specimen box (closed bar / search-open
field / open bar + menu card showing MCP / green-dot "Daemon connected").
R7 tall frame (credited for pinning only) proves the same pinned footer
under a 32-chat list.

Credited — SB29 **fixed**: icon labels 13px (`fixed_icon_row`,
`body(13.0, 500.0)`, was 11px), cells h52 (was h44), offset by mt/py
retunes in the icon row and both banners so the 800px scroll bottom
stays at y625 in the gap below chat row 4 (tree-verified; verified in
frame — boundary clip retained after the +8px footer growth, no ghost).
Fit proven in frame and code: 232 − px − gaps = 220 / 5 = 44px per cell,
"Secrets" (widest label) fits whole at 13px with no overflow or
truncation; all five labels read cleanly at production size. SB27
diamond-sheet Memory icon retained (R7 100% crop, carried).

Credited — SB30 **fixed**: one destination word, "MCP", in both places —
`fixed_icon_row` items and `fixed_overflow_menu` items both read "MCP";
the R8 specimen menu frame shows "MCP" (R7 tall showed "MCP servers").
No other destination synonym in the fixed path (Memory/Skills/Jobs/
Secrets/Settings identical in icon row, menu, and nav rows).

Retained exactly as round 7 ordered: SB27 icons, SB28 hugged specimen
box, SB24 always-compact icon row (OQ3, round 6), SB21 floating hero,
SB26 both banner states, SB22 wiring (selection, menu, search, Retry,
delete→Undo strip in code), hard boundary clip with no fade.

| Category | Round 7 | Round 8 | Δ |
|---|---|---|---|
| Identity | 9 | 9 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 8 | 0 |
| Minute detail | 8 | 9 | +1 |
| States | 8 | 8 | 0 |
| Motion proof | 8 | 9 | +1 |
| Copy | 7 | 9 | +2 |

**Overall 8.6 — PASS** (60/70; bar 60/70, no category below 7).
Delta vs round 7 +0.6 (56 → 60). Minute rises on SB29 alone: its round-7
cap was stated solely as the §5.2 FAIL (11px reading text, so §5.1–5.3
could not all PASS); at 13px with the fit and the y625 boundary both
proven, §5.1–5.3 pass on the fixed path (all fixed-path text ≥13px,
hairline/boundary clean, labels centred in 44px cells). Copy rises +2:
its round-7 cap was stated solely as the MCP/MCP servers mismatch
("one verb per destination"); with SB30 shipped the §6 Copy anchor is
met — banner copy follows `design/states.md` Errors (what + do + Retry)
and inline Success, destination words identical everywhere, no banned
slop words (`design/anti-slop.md` Copy). Motion rises +1 on code+log:
every inventoried area carries a named token in code (below), the
179/180 video proves the loops alive at the new footer height, and the
tree-verified y625 clip proves the scroll-pin boundary after the SB29
retune — the Messages round-6 basis (code+log, RM/live films as build
ship gates). Colour stays 8: zero §1 violations, but dark-only evidence
(no light frame) caps it, as for every locked part. Components stays 8:
the active icon-cell state and the Undo strip remain unframed in the
variant (code-wired only). States stays 8: menu/search/both banners/
selection/hero are framed, but hover/focus frames and delete→Undo are
still code-only — credited in code, not framed, so no new point without
new framed evidence.

**Motion inventory — Sidebar (which==1):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops every row, `.fps(30)` class | Smooth; filmed 179/180 |
| Floating hero | ±4px repeating sequence + shadow scale, `.fps(30)` | Strongest proof; RM static [build SB26b] |
| Row hover/selection | `.motion(SNAP)` + `hover_fill` + press 0.97, fill moves | Code pass; live film [build SB26b] |
| Menu open (main pane) | `enter_snap()` + POP under header … | Code pass; framed in specimen |
| Search open | field enter + SNAP | Framed in specimen box |
| Icon-row cells | `hover_fill` + press 0.97 SNAP, page switch on press; h52/13px labels retain tokens | Wired; live film [build SB26b] |
| Banner enter | `enter_rise()` + SNAP, both states | Both states framed; retuned mt/py keep y625 |
| Scroll edge | hard clip at row boundary, `min_h(0)` scroller, no fade | Tree-verified y625 row gap this round |

Motion proof **9/10** on code+log: no inventoried area is dead, instant,
or unpaced in the variant, and the one geometry SB29 put at risk (the
800px boundary after +8px of footer) is tree-verified. RM-on static hero
and live selection/scroll/menu films remain build ship gates (SB26b
below), exactly as Messages M16 rides at lock.

### Remaining fixes — Sidebar

Variant fixes: **none.** SB29 and SB30 are closed; SB27/SB28/SB24/SB21/
SB22 retained as-is. The items below are build debts carried at lock
(`docs/design.md` §7), ship blockers for build, not redesign.

- **SB26b [P1][build]** live films + Reduce Motion proof: scroll-pin
  film at 800px (geometry tree-verified this round; motion film still
  owed), row/icon-cell selection, menu/search/banner enters,
  delete→Undo, hero float, active icon-cell and hover/press states;
  RM on/off crops with the hero static (shadow still drawn). Rule:
  `design/motion.md` Reduced motion + transform/opacity budgets;
  `design/done.md` Craft (every state); `design/states.md` Destructive
  actions (undo). Owner: `main.rs` sidebar (`docs/design.md` §7).
- **SB26b-height [P2][build]** height query so full labelled
  Library/Workspace rows return at ≥1100px (round-6 OQ3 ship
  requirement; always-compact row locks the variant until then). Rule:
  `design/done.md` Craft (all heights); identity §5.4. Owner:
  `main.rs` sidebar (`docs/design.md` §7).
- **Cross-screen proof [P2][build]** one light-mode frame and a
  200%-text frame for the sidebar (13px icon labels fitting the 5-cell
  row at 200% text included). Rule: `design/done.md` Craft (200% text,
  contrast 4.5:1); `docs/design.md` §7 cross-screen proof.

### Lock statement

**Sidebar is locked for build at 8.6.** Port the `which==1` frame
exactly — SB29 13px/h52 icon row with the y625 retune, SB30 "MCP"
everywhere as nav word, SB27 icons, SB28 specimen hug (specimen
scaffolding itself does not ship), SB21 hero, pinned footer — with
SB26b live/RM films, the height query, and light/200% proof carried as
build ship gates above. No variant redesign round is owed for Sidebar.
