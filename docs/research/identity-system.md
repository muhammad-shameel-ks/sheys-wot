# Identity and colour system for sheys-wot desktop

Rules a designer can follow blind. No new screen is designed from taste; every part
below is either a locked rule, a named component, or a pass/fail check.

> Priority correction (overrides earlier work, including round-2 review X1/S2 in
> `docs/tasks/round2-review.md`, which converged everything on teal `ACCENTS[0]`):
> **there is NO global teal or any other global accent. Saturated colour comes only
> from a wot's own `ACCENTS` entry, only inside that wot's context.** Global chrome
> is neutral slate/raised always. Where this file and round2-review disagree on
> colour, this file wins.

Evidence note: Ref1, Ref2 and Ref3 below are **user-provided reference screenshots**,
known here only from the boss's description of them (dark account menu; dark settings
modal; Usage page). They are treated as user-provided references, not independently
visited pages. Real-shipped-product evidence comes from the Grok and Linear research
already in this repo; local rules come from the shey design files listed at the end.

---

## 1. Accent law

### 1.1 The law, in one sentence

- Surfaces are neutral slate tiers always; saturated colour is used **only** as the
  colour of one specific wot, picked from that wot's `ACCENTS` entry, and **only**
  where that wot is the subject of the surface.

### 1.2 Where colour is allowed (per-wot context only)

A use is allowed only if all three hold: the wot is named/visible on that surface,
the coloured element belongs to that wot, and removing the colour would remove
identity information, not just decoration.

| Allowed | Example in sheys-wot |
|---|---|
| The wot's avatar itself | Blob face gradient, its eyes stay near-black (see §2) |
| That wot as sender | Name/dot in a sender chip, header dot next to its name, its relay divider mark |
| Selected/running state **of that wot's own row** | Its roster row dot, its draft-wot chip dot, its running indicator |
| Primary action **inside that wot's own screen** | Send/composer primary in its chat, Save on its per-wot settings page, its thinking orbit |
| Data series that **is** that wot | Usage chart/table accent when filtered to one wot; never two wots' colours as competing series colours on chrome |

### 1.3 Where colour is banned (global chrome stays neutral)

- App primary buttons, Save in global Settings, switches, segmented selected state,
  rail/nav selected state, focus rings, links, composer send **outside a wot chat**:
  neutral raised fills only (`bg-4`/`bg-5` steps, or the inverse near-white raised
  pill with dark label), never `ACCENTS[0]`, never any wot colour.
- Bullets, icons, dividers, chart furniture, table headers, empty-state art: neutral
  (`text-3`/`line-*`). Colour on an icon means status or that wot, nothing else.
- One screen never shows two wots' saturated colours competing. A roster/list of
  many wots is the one place several avatar colours coexist, and there each colour
  is confined to its own small avatar/dot — it never leaks into row fills, labels,
  or the selected row (selected row = `bg-4` fill for every wot, same grey).

### 1.4 Code facts the law is built on (`apps/desktop/src/main.rs`)

- `ACCENTS` at **L72–79**: six `(light, base)` pairs — teal, purple, pink, blue,
  green, orange. This table is the only source of per-wot colour; never invent a
  seventh colour for chrome, and never reuse `ACCENTS[0]` (teal) as a global.
- `Bot.accent: usize` (**L116**) + `appearance()` (**L382–398**): curated face for
  known ids, deterministic hash (`h % 6`) for every other wot, so a wot's colour
  and shape are stable for life. `ACCENTS[bot.accent % ACCENTS.len()]` is the only
  correct lookup (already used at L435, L3029, L3237).
- Current violations to remove, because they spend teal globally:
  `status_dot` running fill `ACCENTS[0].0` (**L2015**),
  nav active dot `ACCENTS[0].0` (**L2704**),
  fallback `unwrap_or(ACCENTS[0].0)` (**L3030**).
  Replacements: running dot = that row's/bot's own accent;
  nav active dot = neutral `text-1` (selected fill already says "active");
  fallback when no bot is in context = neutral `text-3`, never teal.
- Already-correct per-wot uses to keep: avatar gradient (**L435**),
  header dot + shadow from the displayed bot (**L3028–3058**),
  draft-wot chip dot (**L3237**), thinking orbit taking the caller's
  `accent_hex` (**L1954–1988**, fed from L3028).

### 1.5 Exceptions (the only ones)

1. **Semantic status only, by meaning, never brand:** danger red, warning amber,
   success green, info — fixed hues so they never fight a wot colour
   (`design/palette.md`). A "paused/blocked" state is red even if that wot is
   pink; "needs approval" is amber even above a teal avatar. Status colour sits in
   a small dot/label, never in a whole surface.
2. **Destructive actions are red** even when red is off-brand for the wot.
3. **Running in a mixed list** (sidebar roster, runs list): each row's dot may be
   that row's own wot colour — this is data, not chrome. Label it in words for
   screen readers; colour is never the only signal.
4. **`MENTION` blue (L65) is demoted:** plain text mentions stay body colour
   (round2-review OQ5). A real interactive mention affordance, if built, is a
   neutral raised chip with `text-1` label — not a second global accent.
5. **Focus ring is always neutral** high-contrast (`text-1` outline), even inside a
   wot screen. A wot-coloured focus ring would make focus disappear on the wot
   whose colour is close to the surface.
6. **Contrast adaptation is allowed, hue invention is not:** on dark surfaces use
   the pair's light end for dots/fills on dark; a filled button inside a wot screen
   uses the light end with a near-black label (the avatar-eye colour role), and
   must pass 4.5:1 — if it fails, darken toward the base end, do not swap hue.

### 1.6 Why neutral-plus-per-wot, not one global accent

- Shey palette rule: neutrals are slate (chroma ≤0.006, hue ~255) and "the brand
  never touches them"; colour enters through the accent and through meaning
  (`design/palette.md`). Here the "accent" slot is deliberately **distributed**:
  each wot owns the accent role inside its own context, so neutral slate can stay
  untouched everywhere else.
- Real shipped agent UI does the same: Grok Bot tints "your 1:1 Bot messages and
  cards with each Bot's color" and offers Black as the alternative — per-bot
  colour, not a product accent (docs.x.ai, via `docs/research/grok-chat.md` §2).
- Refs 1–3 are almost colourless for the same reason: recognition is carried by
  components, spacing, hairlines and type weight, with colour saved for identity
  and status. That is the anti-slop fix for "every icon a different bright colour"
  (`design/anti-slop.md`).

---

## 2. Signature elements (the four ones, adapted)

`taste.md` locks four ones before any component: one style, one palette, one font
pair, one radius per role. Adapted to sheys-wot, and locked in `docs/design.md`
before build (round2-review X2 — that file is still missing and is a build gate):

| Locked one | Sheys-wot lock |
|---|---|
| 1. Style | Quiet slate shell (Linear-base surface tiers) + roster-of-wots home (Grok Bot). Components carry identity; surfaces stay calm. |
| 2. Palette | Neutral slate tiers always; saturated colour only per §1. One colour system, many owners. |
| 3. Font pair | Keep the existing pair; identity does **not** come from the font (Linear/Raycast/Modrinth share Inter and look nothing alike — `design/brands.md`). Weight + grey at 13–14px does hierarchy (`design/linear-base.md`). |
| 4. Radius per role | §3.5. One radius per role, nested shapes concentric. |

Inside those locks, **three signatures** must be reused everywhere they apply.
Cover the logo and the name; if the blob, the wot colour, and the relay divider
are recognisable, it passes the uniqueness test (`design/taste.md` step 7).

### Signature A — the blob avatar (the face)

- What it is, from code: `avatar()` (**L434–530**) — one filled shape + two pill
  eyes near-black `#101014` (**L515**); shapes: circle (0), rotated squircle (1),
  blob default arm via `blob_corners()` (**L402–410**, corner fractions
  0.34–0.64 × size, hashed from bot id), sparkle (3), capsule (4), diamond (5);
  gradient light→base from its `ACCENTS` entry (**L435–438**); breathing loop
  scale 0.99–1.015 + blink every ~3.9 s (**L436–437, L412–423**); running widens
  eyes 1.15× + 1.5 offset (**L516–520**). Curated faces at **L384–389**
  (launch circle/teal, data squircle/purple, media blob/pink, design sparkle/blue,
  copy blob/green, expense capsule/orange).
- Reuse law: the blob is the **only** place a saturated gradient may appear large.
  Every part of UI that represents a wot uses this face at a size from the scale
  below — never an initial letter, never a stock icon, never a coloured square
  with a glyph. Avatar sizes: roster row 22–26 px, sender chip 18–22 px,
  chat header 22 px, relay divider 16–18 px, empty-state hero ≥44 px (L2590 uses
  44, L2623 uses 38 today).
- State lives in the face, not in a badge stuck on it (Grok Bot: Idle/Working/
  Waiting/Blocked/Thinking/Done differ by motion; hover names the current action
  in words — `docs/research/grok-chat.md` §2). Breathing/blink = alive idle;
  eyes widen = running; reduced motion = static face, eyes open, no loop.
- The eyes are never recoloured to the wot colour and never white on light
  variants; near-black eyes on any `ACCENTS` gradient are the constant that makes
  six colours read as one family.

### Signature B — per-wot colour (the owner)

- The gradient pair in `ACCENTS[bot.accent]` is the wot's colour for life
  (`appearance()` hash). Reuse law: wherever Signature A appears small (dot,
  chip, header dot, orbit, relay mark), use that wot's **light** end on dark
  surfaces; wherever it fills a button inside that wot's screen, use §1.5.6.
- A wot's name is always `text-1`/`text-2`; colour goes on the dot/avatar **next
  to** the name, never on the name text itself (coloured text fails contrast on
  some hues and reads as a link). If two wots' colours clash, the name carries
  identity and the dots stay small.
- No other element may borrow a wot's colour "because it looks nice here":
  if the element is not that wot's avatar, dot, sender mark, orbit, or its own
  screen's primary action, it is neutral.

### Signature C — the centred relay notice (the fingerprint)

- The one contrast move / layout fingerprint: agent-to-agent and system events
  are **centred activity-timeline entries**, never user bubbles:
  hairline — small wot avatar/dot — **"<wot> messaged you"** (name bold/`text-1`,
  rest muted) — time in `text-3` — hairline, with the relayed body below it in
  quieter `text-2`, clamped to 3 measured lines with "Show relay / Show less"
  (round2-review M1; Grok Bot handoffs are visible inline events in one
  heterogeneous transcript — `docs/research/grok-chat.md` §2).
- Reuse law: every non-user, non-direct-reply event uses this divider shape —
  relay from another wot, "created routine/job", handoff, system creation cards.
  Direct replies from the chat's own wot use Signature A+B at left, bubble-free,
  name once per run (Grok consumer pattern). User messages are the **only**
  right-aligned pill. Three authorships, three shapes, never mixed.
- Its motion companion (not a second fingerprint): the **thinking orbit**
  (`thinking_row` L1954–2008: 3 dots + pulsing core, 22 px box) in the **active
  wot's** colour, next to a live verb + counting elapsed time, static 3-dot mark
  under reduced motion (round2-review M8). Orbit colour is Signature B at work;
  the orbit never appears in global chrome.

### What each part of UI must reuse — checklist

- **Sidebar roster:** A (22–26 px face per row) + B (its dot only) + neutral selected fill.
- **Chat header:** A small + B dot + name in `text-1`; nothing else coloured.
- **Transcript:** C for relays/system; A+B left for the wot's own replies; right pill only for the user.
- **Composer:** primary send in the chat wot's colour (Signature B); everything else neutral.
- **Memory/Skills/MCP pages:** A+B in the page header naming **whose** surface this is; rows neutral.
- **Settings (global):** no signature colour at all — rail, segments, switches, dropdowns all neutral (§3). Per-wot settings pages get A+B in their header only.
- **Empty/loading/error states:** A at hero size for wot empty states; orbit (static under reduced motion) for thinking; skeleton rows shaped like the real rows.

---

## 3. Component inventory (from Ref1, Ref2, Ref3 — sized for Rune)

Token roles only, no hex in components. Roles: `bg-1` outer frame, `bg-2`
sidebar/main panel, `bg-3` cards/grouped blocks, `bg-4` raised (composer,
popovers, chips, selected row), `bg-5` hover/selected-raised step; `line-1/2/3`
hairline / input border / strong border; `text-1` headings & key text (never pure
white), `text-2` body, `text-3` muted/meta/labels, `text-4` placeholder/disabled
only. Status hues per §1.5.1. Wot colour roles: `wot-light`, `wot-base`,
`on-wot` (near-black label on `wot-light`).

### 3.1 Modal / settings shell (Ref2 + Ref3)

- **Anatomy:** large rounded modal, `bg-2` fill, 1 px `line-1` border, radius role
  `modal` (§3.5); left rail fixed width, right pane scrolls independently;
  pane header = large title (`text-1`, ~20–24 px, semibold) top-left, quiet `×`
  icon button top-right; **no hairline drawn under the header** — spacing alone
  separates header from first group (Ref3).
- **Spacing rhythm:** modal padding 20–24 px; rail↔pane gap 20–24 px; title→first
  control 16–20 px; group→group 24 px; control→control 12–16 px; label→field 6–8 px.
  All gaps from the 4/8 space scale, no arbitrary values (`design/tokens.md`).
- **Rail selected state (Ref3 "Usage"):** raised pill (`bg-4`/`bg-5` fill) filling
  the full rail-row width, label `text-1`; unselected rows icon + label `text-3`,
  hover `bg-4` at lower contrast. Rail labels never coloured — not globally, not
  per-wot. Rail row = icon (16 px, one family/weight, `text-2` muted) + label,
  8–10 px radius hover/selected fill, no left stripe (`design/linear-base.md`).
- **When:** Settings, and any large secondary surface (Usage). Chat stays a page,
  not a modal. One shell, reused; per-section pages swap in the right pane only.

### 3.2 Segmented control (Ref2 Appearance; Ref3 date range)

- **Anatomy:** one full-width track, `bg-3` fill, 1 px `line-1` border, pill outer
  radius; equal-width segments, 3–4 px inner padding; **selected segment = lighter
  raised pill (`bg-5`, concentric inner radius) with `text-1` label**; unselected
  labels `text-3`; height 32–36 px; hover lifts unselected label to `text-2`;
  pressed scales none (segments are state, not buttons) — selection slides/fades
  150–200 ms (`transform`/`opacity` only).
- **Colour law:** global segments are **neutral selected, always** — Appearance
  System/Light/Dark (Ref2), date range (Ref3). A segment control never takes a
  wot colour, **including** when one segment names a wot — wot pickers are
  dropdowns (§3.3), so this ban has no exceptions to argue about.
- **Type:** label role 13 px, medium; selected semibold. Never mono, never uppercase.
- **Use for in sheys-wot:** Appearance (System/Light/Dark), Effort (Low/Medium/High),
  Approval mode (Ask/Auto/Yolo), Usage/Jobs date range (Today/7 days/30 days/All time),
  Compaction tier if ≤3 options. **Not** for: model choice (too many values → dropdown),
  wot choice (→ dropdown), anything with >4 options or long labels (→ dropdown or rows).

### 3.3 Dropdown pill with chevron (Ref2; Ref3 "Bot"/"Model" filters)

- **Anatomy:** outlined pill, transparent/`bg-3` fill, 1 px `line-2` border,
  full pill radius; current value left-aligned `text-1` 13–14 px; small chevron
  (12 px asset icon, `text-3`) pinned right inside the pill, 8 px from the edge;
  height 32–36 px matching segmented controls on the same screen; hover = border
  steps to `line-3` + fill `bg-4`; open = chevron rotates, menu is a floating
  panel (§3.1 shell colours, radius 12–16) anchored under the pill.
- **Label-above-field (Ref3):** small muted label (`text-3`, 12.5–13 px) sits
  **above** each field, never inside it; two filter fields sit side by side at
  equal width; the label names the field ("Bot", "Model"), the pill shows the
  current value ("All bots", "All models"). Placeholder/value never share a line
  with a second control.
- **States (required, reviewer checks):** rest, hover, focus ring (neutral),
  open (menu visible, one selected row marked `bg-4` + trailing check/dot),
  disabled (`text-4`, no chevron action). Long values truncate with ellipsis
  inside the pill (`min-width: 0`); full value on hover/open (`taste.md` ugly-data rule).
- **Use for:** default model, summary/compaction model, default wot, Bot filter,
  Model filter, approval-mode **default** if it ever exceeds 3 labelled options.
  A pill must look and behave like a button — if it has no menu, it is a label
  span, not a dropdown (round2-review S1).

### 3.4 Grouped card with hairline rows (Ref2 right pane; Ref3 stat/chart/table cards)

- **Anatomy:** one `bg-3` block, 1 px `line-1` border, radius role `card` (12 px);
  rows separated by 1 px `line-1` hairlines inset to the card padding — never a
  border around every row, never cards inside the card. Group heading above the
  block: small bold plain `text-3` label (13 px, not uppercase, not tinted —
  Android ideal in `design/ideals.md`), 8 px above the block.
- **Row anatomy:** label left (`text-1`, 13.5–14 px, medium), one-line summary
  under it (`text-3`, 13 px, clarifies consequence or unit — "Stop a run after
  this many tokens", not the label repeated), control right-aligned on the same
  baseline grid (§5). Row padding 12–16 px vertical, 16 px horizontal; hairline
  sits on the row boundary, full card width minus padding.
- **Use for:** Settings groups (Basics, Learning, Guard, Compaction), per-wot
  summaries, Memory/Skills grouped headers. **Not** for: chat transcript (hairline
  rows there are the activity timeline, no block fill), or data lists with sortable
  columns (→ table card §3.7).

### 3.5 Radius, height and type roles (locked table)

| Role | Radius | Height / size | Used by |
|---|---|---|---|
| `modal` (floating panel) | 16–20 px | — | Settings modal, menus/popovers |
| `panel` (inset content) | 10–12 px | — | Main content panel (`linear-base`) |
| `card` | 12 px | — | Grouped cards, stat/chart/table cards |
| `row` | 8–10 px | 32–36 px rows | Rail rows, menu rows, hover fills |
| `pill` | 999 px (half height) | 32–36 px | Dropdowns, segmented track+segments, chips, buttons, composer |
| `avatar` | blob/special | 16–44 px faces | Signature A only — never copied to chrome |

- Nested radius is concentric: inner = outer − padding (segment pill inside its
  track, chip inside a card). No 8/12/16 mix on sibling cards (`tokens.md`).
- Type roles (desktop, linear-base): page/modal title 20–24 px `text-1` semibold;
  row label 13.5–14 px `text-1` medium; body/reading 14 px `text-2` lh 1.5;
  summary/meta 13 px `text-3`; field label-above 12.5–13 px `text-3`;
  stat value 24–28 px `text-1` semibold, tabular figures, comma grouping, one
  number locale everywhere; chart axis dates 11 px `text-3` (only sub-13 text
  allowed, and it is non-reading furniture). Mono only for data that must align
  or be copied exactly: ids, paths, token counts in tables if tabular sans is
  unavailable. Everything ≥13 px that a user must read.

### 3.6 Icon+label menu row (Ref1 account menu)

- **Anatomy:** full-width row inside a `bg-4` floating menu (radius `modal`),
  icon 16 px asset (one family, one weight, `text-2` muted — gear, user, plug,
  doc icons are assets, never text glyphs/emoji), label `text-1`/`text-2` 13.5 px,
  trailing chevron `text-3` only on rows that open a submenu; rows grouped by
  1 px `line-1` hairline dividers between groups (Ref1: account group / divider /
  app group / divider / log out); hover = `bg-5` fill radius `row`; pressed =
  scale 0.97 or darken one step, 100–150 ms.
- **Menu footer (Ref1 bottom row):** identity row — small avatar/name left,
  **one raised neutral pill** right ("Connect apps" pattern): `text-1` fill,
  dark label, pill radius. This is the global-primary pattern: raised inverse,
  never saturated. In sheys-wot it maps to the pinned bottom account/daemon row
  and to global "New chat" (§4 sidebar).
- **Use for:** account/switcher menu, chat header "…" overflow (Memory, Skills,
  MCP servers, Persona — one verb per destination, always), row overflow menus.
  Destructive row (Log out/Delete/Forget) sits alone below a hairline, label in
  danger role only at the moment of the destructive control itself.

### 3.7 Stat card, chart card, table card (Ref3 Usage)

- **Stat card:** bordered card (`bg-3`, `line-1`, radius `card`), equal widths in
  a 3-up row, 12–16 px gaps; small muted label top ("Runs", "Tokens", "Cost",
  `text-3` 12.5–13 px), **large white-equivalent value below** (`text-1` 24–28 px
  semibold, comma grouping: `832,088`, `$0.00`). No icon, no delta arrow, no
  colour — a number that needs colour to be understood is being mislabeled.
  **Use only where real numbers exist and the screen's one question is
  "how much"** (Usage totals; a job's run count). Banned as decoration/KPI filler
  on Settings, Memory, or chat (`anti-slop.md`: same KPI cards copied everywhere).
- **Chart card:** bordered card, small muted title inside top-left ("Usage over
  time", `text-3`), plot furniture neutral (`line-*` gridlines max), bars/line in
  `text-1`/`bg-5` neutral by default; end date labels bottom-left/right in
  `text-3` 11 px. **One exception:** a series filtered to a single wot may use
  that wot's `wot-base` as the data colour (§1.2) — data colour, not chrome.
  Omit the card entirely if there is no real series; never draw a decorative chart.
- **Table card:** bordered card `bg-3`; header row `text-3` 12.5–13 px
  (Model / Calls / Input / Cached / Output / Cost), 1 px `line-1` hairline under
  header, data rows 13.5–14 px; **primary name `text-1` with a smaller muted
  sublabel under it** ("DeepSeek V4.1 Flash 1017" / "OpenCode Go" `text-3` 12.5 px)
  — this two-line cell pattern is the model for any entity+provider row;
  numeric columns **right-aligned**, tabular, comma-grouped, cost last/right;
  row padding 12 px vertical; hover `bg-4`. **Use for:** Usage by model, Jobs/Runs
  list (name+schedule sublabel, status word, last run, duration), Secrets list
  (name + hosts sublabel, Shared/Private word, Autonomous flag — never values),
  MCP servers list. Tables replace card walls wherever rows are comparable data.

### 3.8 Switch (Ref2: white thumb on dark track)

- **Anatomy (kept from `design/ideals.md`, colour moved to neutral per §1):**
  thumb always near-white with a faint ~5% lightness gradient (never one flat
  white/never pure saturated fill); **OFF** track = `bg-3`-level mid neutral,
  edges darker top/lighter bottom; **ON** track = one clear step lighter/raised
  (`bg-5`→`line-3` range) with a 1 px lighter top rim — read by lightness step
  and thumb position, thumb/track contrast ≈5:1 in both states. Track height
  24–28 px, thumb inset 2–3 px, travel = height − 2×inset − thumb.
- **Colour law:** global switches are **neutral on** (Ref2/Ref3: selection is
  raised neutral, no saturated accent anywhere in the modal). A switch **inside
  one wot's own settings page** controlling that wot may use the wot's colour as
  its on-track — the §1.2 exception, and the only place the old ideal-switch
  vivid track survives, recoloured per-wot. Never `ACCENTS[0]` teal globally
  (this supersedes round2-review S2's teal on-track).
- **States:** hover steps track one lightness step; focus = neutral ring outside
  track; pressed thumb scales 0.97; motion 150–200 ms spring on `transform` only;
  disabled = `text-4` thumb/track desaturated. Label always in words beside it;
  switch colour/position never carries meaning alone.

### 3.9 Sender chip and state chip

- **Sender chip:** horizontal pill-less cluster — wot face at 18–22 px (Signature
  A) **or**, at micro sizes, an 8 px `wot-light` dot — + name `text-1`/`text-2`
  semibold 13 px + optional `text-3` time/role word ("bob · 09:41"). No fill,
  no border, no coloured text. Used: transcript runs (once per run), relay
  divider (Signature C), chat header, draft-wot picker (dot version, as at
  L3237 today — keep dot neutral-fill active state around it).
- **State chip:** small pill, `bg-4` fill, `line-1` border, radius `pill`,
  padding 4 px vertical / 8–10 px horizontal; content = 7–8 px semantic dot
  (or the owning wot's `wot-light` dot when the state belongs to that wot in a
  mixed list, §1.5.3) + state word 12.5–13 px `text-2` ("Running", "Paused",
  "Needs approval", "Shared", "Queued"). **The word carries the meaning; the dot
  colour is redundant coding, never the signal.** Chips appear only for real
  status (anti-slop: pill badges everywhere is a flag) — max one state chip per
  row/card. "Shared" is a word in `text-2` semibold, **not** green
  (round2-review B5: shared = more exposed, green implies safe).
- **Heights:** sender chip row = avatar size; state chip 22–26 px tall. Both
  align text baseline to the avatar/dot centre (§5).

---

## 4. Blandness killers and per-screen fixes

Bland = defaults nobody chose (`design/anti-slop.md`): surfaces with no step,
text with no hierarchy, rows with no icon/avatar, colour spread thin everywhere
so it means nothing. Fixes are refusals + one named component per surface.

| Blandness killer | Fix (rule) |
|---|---|
| Text wall, everything one weight/size | Three prominence levels only: subject `text-1` semibold, body `text-2`, meta `text-3`; size/weight before colour (`tokens.md`). One subject per screen (`taste.md`). |
| Equal weight everything (header pills, row actions) | One filled/raised primary per screen; rest tonal, outlined, or hover-revealed (`ideals.md`; round2 D3/B6). |
| Missing icons / glyph dots pretending to be icons | Real asset icon family, one weight, 16 px in rows; gear/mic/chevron are assets, never "●"/"⚙" text (tokens Icons; round2 D4/M2). |
| No dividers, no surface steps — flat soup | Three surface tiers + hairlines inside grouped cards (§3.4); hierarchy by surface step + type, never left stripes or shadows (`linear-base`). |
| No avatar presence — agent text reads as user text | Signatures A+B on every wot-authored surface; Signature C for relays (§2). |
| Colour as decoration (teal bullets, green Shared, blue Save) | §1 law: colour = wot identity or semantic status only; bullets/meta go `text-3`. |
| Stock library look re-coloured | Restyle every component to §3 roles; cover-the-logo test per screen (§6). |

### Chat

- Kill the wall: wot reply = Signature A+B cluster once per run, bubble-free
  `text-2` body at 14 px lh 1.5, tool/activity lines as hairline-separated
  timeline rows with small muted glyphs, finished meta in `text-3`
  ("Worked 14 s · read the release notes…") — honest, from the real run event.
- Kill author confusion: user = right neutral pill (`bg-4`) only; relays/system =
  Signature C centred divider; wot's own words never right-aligned, never in the
  user pill fill.
- Kill header crowding: header = wot face+name+status left, "…" overflow right
  (Memory/Skills/MCP/Persona inside it, §3.6), transient Stop only while running.
  Composer = one pill, armed items as chips inside it, one trailing Mic→Send→Stop
  slot (Grok consumer pattern); Send fill = **this chat wot's** `wot-light` with
  near-black label (§1.5.6) — the one saturated fill on screen, earned because
  the screen is that wot's.

### Memory

- Kill the card wall: hairline rows on `bg-2`, no per-fact cards. Meta line is the
  pattern (the screen's identity): kind · importance (stars as labelled data,
  screen-reader "Importance 3 of 5") · #id mono · **Shared** word in `text-2`
  semibold (not green) · tags in `text-3`; body 13.5–14 px clamped uniformly to
  3 measured lines with real Show all/Show less; footer line = "recalled ×N ·
  learned 2 d ago" `text-3` left, actions right revealed on hover/focus.
- Whose memory, always visible: page header carries that wot's face+name
  (Signatures A+B) — the only colour on the screen besides semantic status.
- Empty state guides in words ("No facts yet — ask {wot} to remember something
  and it lands here") + one action to chat; never "No items".

### Settings

- Kill the endless identical rows: Ref2/Ref3 shell (§3.1) — rail pages, grouped
  hairline cards (§3.4), label-above-field filters (§3.3), segmented for
  ≤4-option choices (§3.2), neutral switches (§3.8). One section = one pane page
  once controls pass ~12 (Linear settings groups; round2 S6 note).
- Kill inert-looking controls: every dropdown pill has chevron+states; every
  switch shows on/off/hover/focus; Save pinned in a footer bar (disabled until
  dirty, saving/saved/error specimens) in **neutral raised inverse** for global
  settings — per-wot settings pages use that wot's colour (§3.8/§1.2).
- Usage page (Ref3 mapping): filters = two dropdown pills + full-width segmented
  date range; totals = stat cards **only** because real counts exist; series =
  chart card or nothing; breakdown = table card with provider sublabel pattern.
  Jobs/Runs and Secrets lists reuse the same table card, not new inventions.

### Sidebar headers (and pinned bottom)

- Section header = tiny caret + small bold plain label in `text-3` (not
  uppercase-tinted): "Wots", "Chats", "Library", "Workspace". Icon+label rows
  (§3.6 anatomy) at 34 px; wot rows lead with the 22–26 px face (Signature A) —
  delete large rainbow tiles (round2 D5).
- Three zones, hard layout: fixed top (switcher + labelled "＋ New chat"
  raised-inverse pill + search icon — the **one** `+` glyph in the shell),
  scrolling middle (`min-height: 0`, grows forever), pinned bottom
  (`flex-shrink: 0`, hairline above: Settings gear row + daemon/user row).
  Settings can never be scrolled away (Linear pinned-footer pattern, via
  `docs/research/linear-app.md` §1).
- Chat rows: title 1-line ellipsis (`min-width: 0`), `@wot` tag is a state-chip
  variant whose dot is **that chat's wot** colour (§3.9); delete on hover/focus
  only, with undo. Selected row = `bg-4` fill radius `row` for every wot alike.

---

## 5. Minute-detail checklist (pass/fail, reviewer-scored)

Each line is binary. Any FAIL in §5.1–5.3 caps Colour discipline at 5/10 (§6).

### 5.1 Spacing rhythm and alignment

- [ ] All padding/gaps on the 4/8 scale (4, 8, 12, 16, 20, 24, 32); zero arbitrary values.
- [ ] Icon (16 px) optically centred on the text line-height box; icon-to-label gap 8 px everywhere (menu rows, rail rows, sidebar rows identical).
- [ ] Avatar/dot centre aligns with first text line's cap-height centre in sender chips and relay divider; name baseline aligns with sublabel rows in table cells.
- [ ] Controls in a row share one baseline grid: dropdown pills, segmented track and switches on the same screen have the same height (32–36 px controls; switch track 24–28 px centred in its 32 px row box).
- [ ] Hairlines are 1 px `line-1`, inset by the group padding on both ends, never touching card borders at corners; divider-between-groups in menus spans full menu width minus padding.
- [ ] Modal/rail rhythm matches §3.1 numbers within ±2 px; no element touches a screen/modal edge closer than 16 px.
- [ ] Trailing controls (chevron, value pill, state chip) right edges align to one column per card/screen; numeric table columns right-align under their headers exactly.
- [ ] Screen-edge padding ≥16 px (20–24 in modals); long strings truncate with ellipsis inside their box and never push a trailing control off-screen.

### 5.2 Type and meta behaviour

- [ ] No reading text below 13 px; meta/labels 13 px `text-3` minimum (axis dates 11 px excepted, §3.5); body 14 px lh ~1.5.
- [ ] Exactly three prominence levels visible per screen (`text-1` / `text-2` / `text-3`); a fourth grey or a coloured label = FAIL.
- [ ] Meta lines follow one pattern per screen: ordered separators ("·"), `text-3`, same separators/order on every row; status word before metadata, never after actions.
- [ ] Numbers: one locale, comma grouping (`832,088`, `120,000`), tabular figures in tables/stats, units named ("tokens", `$`).
- [ ] Mono only for ids/paths/exact data; model names and labels are sans.
- [ ] Names truncate ~15–20 chars in dense rows with full value on hover/tap; demo-length text is never the design input.

### 5.3 Chips, pills and hairlines

- [ ] Chip padding uniform: 4 px vertical / 8–10 px horizontal, dot-to-word gap 6–8 px, word never touches dot.
- [ ] Belly-check: bullet dot-to-word gap in wot replies = 8 px (round2 M5 screenshot defect) — re-screenshot the list.
- [ ] Selected segment/pill is a raised step (`bg-5` or inverse fill), not bold text alone and not a saturated fill; unselected state still readable at a glance.
- [ ] Switch thumb has gradient + rim (§3.8); on/off distinguishable in greyscale screenshot.
- [ ] Dropdown chevron is an asset icon inside the pill at right, 8 px from edge, `text-3`; pill value truncates before chevron is ever squeezed.
- [ ] Hairline colour is `line-1` on `bg-3` cards and between menu groups; `line-2/3` reserved for input/strong borders. No shadows doing a hairline's job inside grouped cards.

### 5.4 States shown (feeds §6 States)

- [ ] Every control in shot: rest / hover / pressed / focused / disabled (+ open for dropdowns, on+off for switches).
- [ ] Every screen in shot: loading (skeleton matching real shape), empty (guides + one action), error (what + do + Retry, draft/value kept), success (inline confirmation).
- [ ] Chat additionally: streaming partial, queued message with Send now/Remove, thinking >10 s specimen, approval/guardian inline card.
- [ ] Works illustrated at ~800 px width (and 200% text claimed); long/ugly data specimen present (long model name, 60-char token, 30-chat sidebar proving Settings stays pinned).

---

## 6. Scoring rubric for the review loop

Score each category /10 from screenshots **and** code/host states, not the hero
frame alone. **Pass bar: ≥56/70 total, no category below 7, and zero §1
violations** (any global saturated accent, any `ACCENTS[0]` chrome use, or any
wot colour outside its context is an automatic FAIL regardless of total).
A category at 9/10 looks like the one line given; 10 requires the state frames
in §5.4 as well.

| Category | 9/10 looks like |
|---|---|
| **Identity** | Logo/name covered: blob faces, per-wot colour placement and the centred relay divider identify the product and the speaker on any screen without reading a word. |
| **Colour discipline** | Greyscale screenshot loses nothing except which wot is speaking; every saturated pixel traces to one wot's `ACCENTS` entry or a semantic status — zero global accent. |
| **Components** | Segmented, dropdown pill, grouped hairline card, menu row, switch, sender/state chips and Ref3 stat/table cards are recognisably one family (§3), each shown in all its states. |
| **Minute spacing and type** | §5.1–5.3 all PASS at 100% zoom: baselines, hairline insets, chip padding and meta patterns identical across screens; no off-by-2px drift. |
| **States shown** | Loading/empty/error/success plus chat streaming, queued, approval and >10 s thinking frames exist and match §5.4; no dead buttons or no-op controls. |
| **Motion proof** | Blob breathing/blink, per-wot thinking orbit, switch/segment/press motion shown on video within budgets (press 100–150 ms, small state 150–200 ms), `transform`/`opacity` only, reduced-motion static variants proven — no stock spinner. |
| **Copy** | Plain verbs consistent everywhere ("Delete" always Delete; "messaged you"; "Worked 14 s"), numbers grouped with units, live thinking verb from the real run event with elapsed time, zero banned slop words. |

Reviewer records: per-category score, the §5 FAIL lines by number, and any §1
violations with file/line. Identity or Colour discipline below 7 blocks build
even if the total passes — those two categories are the point of this system.

Motion/copy anchors: springs from live value, one signature animation for
thinking/loading (orbit + blob), no motion in repeated flows, cross-fade under
reduced motion (`design/motion.md` via `docs/research/shey-philosophy.md` §2);
smart defaults, honesty line for live verbs ("Thought · 12 s" must be true),
consistency so complete it is invisible (`design/psychology.md`).

---

## Sources

User-provided references (boss description; not independently visited — cited as such above):

- Ref1 — dark account menu card: icon+label rows, hairline group dividers, bottom avatar + raised inverse pill "Connect apps", muted icons, almost no saturated colour.
- Ref2 — dark settings modal: left icon rail with raised selected item, right pane grouped hairline cards, segmented controls (Appearance System/Light/Dark), outlined dropdown pills, white-thumb switches on dark track, almost no saturated colour.
- Ref3 — dark Usage settings page: rail selected raised pill, label-above-field dropdown pills (Bot/Model), full-width segmented date range with raised selected segment, three stat cards (Runs/Tokens/Cost), chart card, table card with provider sublabel and right-aligned numerics — no saturated accent; selection is neutral raised. Patterns extracted in §3.1–3.7.

Local shey design rules (read via `design/INDEX.md` in `/Users/testuser/.agents/skills/shey/`):

- Identity, dials, re-colour/cover-the-logo tests, signature animation: `design/brand.md`
- Real-brand lessons (font ≠ brand; surface recipes; one accent used rarely): `design/brands.md`
- Taste engine, intent/one-question screen, four ones, ugly data, consistency doc: `design/taste.md`
- Slate neutrals (chroma ≤0.006), 12-step ramp, one accent + semantic hues, gradient rule: `design/palette.md`
- Premium feel (consistency invisible), smart defaults, honesty line, retention: `design/psychology.md`
- Surface tiers, custom parts, activity timeline, 13–14 px hierarchy: `design/linear-base.md`
- Switch/button colour-role relationships; grouped tiles, one filled action: `design/ideals.md`
- Visual/copy red flags and 60-second slop check: `design/anti-slop.md`
- Spacing/radius/type/colour tokens, contrast floor, icon rules: `design/tokens.md`
- Definition of done (identity, craft, states, motion): `design/done.md`
- Motion budgets/springs/reduced motion and state shapes, via `docs/research/shey-philosophy.md`

Worktree research and code (`/Users/testuser/workspace/sheys-wot-ui-revamp`):

- Grok consumer chat + Grok Bot design evidence (per-bot tinted messages, avatar-carried state, inline handoffs, one-`+` pill composer): `docs/research/grok-chat.md`, citing https://x.ai/news/designing-grok-bot , https://docs.x.ai/grok-bot/bots , https://docs.x.ai/grok-bot/chat-and-collaboration , https://docs.x.ai/grok-bot/settings-and-notifications , https://www.saasui.design/application/grok
- Linear sidebar/settings/hierarchy evidence (pinned bottom, own settings shell, header discipline, truncation): `docs/research/linear-app.md`, citing https://linear.app/enablement/guides/navigating-linear , https://linear.app/docs/workspaces , https://linear.app/changelog/2024-12-18-personalized-sidebar
- Complaint-to-rule map, surface tiers, motion budgets: `docs/research/shey-philosophy.md`
- Round-2 winner review (M/B/S/D/X items; its teal-global X1/S2 colour convergence is superseded by the priority correction at the top of this file): `docs/tasks/round2-review.md`
- `ACCENTS` table L72–79, `appearance()` L382–398, `blob_corners()` L402–410, `avatar()` L434–530, `thinking_row()` L1954–2008, global-teal violations L2015/L2704/L3030, per-wot header dot L3028–3058, draft chip dot L3237: `apps/desktop/src/main.rs`
