# Shey philosophy check: complaints mapped to exact rules

Sources are only the eight files read, in order: `design/INDEX.md`,
`design/taste.md`, `design/linear-base.md`, `design/ideals.md`,
`design/anti-slop.md`, `design/motion.md`, `design/states.md`,
`design/palette.md` under `/Users/testuser/.agents/skills/shey/`.
Line numbers below are those files' lines as read.

## 1. Complaint-by-complaint map

### 1a. Text runs past the box

- **Complaint:** Long names/labels overflow their container instead of being contained.
- **Rule:** `design/taste.md:74` — “Design for ugly data: long names, huge
  numbers, 10,000-row tables, empty lists. Truncate long strings around 15
  to 20 characters with an ellipsis and show the full value on hover or tap.
  Demo data lies.”
- **Related:** `design/anti-slop.md:47-48` — off-by-2px alignment/random
  spacing, and “content … touching screen edges” are flags; fix is exact
  alignment, safe areas and 16–24px edge padding.
  `design/states.md:29-31` — reserve space / match real layout size “so
  nothing jumps when content arrives” (the same contain-don’t-shift idea).
- **Plain fix (one line):** Truncate at ~15–20 chars with ellipsis, full
  value on hover/tap; never let demo-length text be the design input.

> Gap note: none of the eight files states a literal CSS `overflow` rule;
> `taste.md:74` is the governing rule, by intent.

### 1b. Two plus icons confuse

- **Complaint:** Two `+` icons on one screen, doing (or looking like they
  do) different things.
- **Rule:** `design/anti-slop.md:18-21` — emoji-as-icons, sparkle-for-AI,
  and “Lucide by reflex” are flags; fix: “One real icon family, one weight”,
  “Say what the feature does in words”, “icons only where they add meaning”.
  `design/anti-slop.md:21` — “Filled icon next to stroke icon | One style
  per product.”
- **Related:** `design/taste.md:73` — one-page consistency doc: “text
  sizes, button heights, spacing, action verbs. ‘Delete’ is always
  ‘Delete’, never ‘Remove’ elsewhere.” Same action = same verb/icon
  everywhere. `design/taste.md:75` — compress dense repeated parts:
  “button rows become a ‘...’ menu, text chips become icons.”
  `design/linear-base.md:20` — the sanctioned pattern is an “icon-only pill
  button with a hairline and a split chevron for a menu”, i.e. one icon,
  one menu affordance.
- **Plain fix (one line):** Keep exactly one `+` (one icon family/weight,
  one verb) for the one create action; demote the second create to the
  split-chevron `...` menu — never two bare pluses.

### 1c. Custom animations do not work

- **Complaint:** Bespoke animations are broken/janky/absent.
- **Rule:** `design/motion.md:16-24` (“Custom animation is part of the
  brand”) — build it with live inputs and settings, “keep it frame-rate
  independent: step the simulation at a fixed rate”, “plain canvas or CSS
  first”, “pause when off screen, no per-frame allocation, stop when done”,
  and respect reduced motion.
- **Hard rules that break animations:** `design/motion.md:54-58` —
  “Animate only `transform` and `opacity`. Never width, height, top, left
  or margin (they cause layout jank)”; “Never block the UI thread with
  network or heavy JS during an animation”; “Never stack CSS blurs during
  animation”.
- **Physics:** `design/motion.md:7-13` — springs over tweens, animate from
  the *live* value not the old target, feedback on pointer-down, drags
  track 1:1 with `setPointerCapture`, default spring critically damped
  (ratio 1.0), bounce (~0.8) only after a flick/hero moments.
- **Related:** `design/motion.md:71-73` — honour `prefers-reduced-motion`:
  swap movement for cross-fades, keep opacity.
- **Plain fix (one line):** Rebuild it as a fixed-step, canvas/CSS spring
  animating only `transform`/`opacity` from the live value, paused
  off-screen and still under reduced motion.

### 1d. Settings page looks like AI slop

- **Complaint:** Settings reads as generic/generated defaults.
- **Rule:** `design/anti-slop.md:3-5` — “Slop is defaults nobody chose.
  Brand is choices made on purpose… never let the AI choose colors, icons
  or layout without being told.” The flag table then names the usual tells:
  - `:11-14` purple/black, tinted dark greys, rainbow cards → “Neutral
    surface + one accent, semantic colors only for meaning”; slate
    neutrals from `palette.md`.
  - `:23` — “The UI library’s demo look with new colours (default radius,
    default font, default focus ring, stock components) | Restyle every
    component to the brand.”
  - `:17,39,54` — everything centred/no hierarchy, many competing actions,
    same KPI cards copied across pages → one subject/one question per page.
  - `:39` — “Wall of links or tiny text with no hierarchy, many competing
    actions on one screen | One main action per screen; tuck the rest
    behind progressive disclosure.”
  - `:45` — “Bouncing/pulsing arrows, hover animation on everything |
    Motion only from the motifs.”
  - `:51` — “No focus, hover or empty states | Design every state.”
- **Lock it first:** `design/taste.md:24-33` — lock the four ones before
  any component: one style, one palette (neutrals + one accent + semantic),
  one font pair (two max), one radius per role. And `:67-69` uniqueness
  test: cover the logo — could it be any other product?
- **Plain fix (one line):** Run the 60-second slop check
  (`anti-slop.md:74-82`), restyle every stock component to the locked
  palette/type/radius, and group by the user’s ideals model
  (see §2–3) instead of raw library rows.

### 1e. Agent messages render as user messages; should be a small wot icon in the middle like “x messaged you”

- **Complaint:** Wot/agent output is styled identically to the user’s own
  messages, so authorship is unreadable.
- **Rule (closest exact precedent):** `design/linear-base.md:23` —
  “Activity timeline: small avatars, muted sentence, bold names, relative
  times.” That is precisely a centred/left small-avatar + muted sentence
  (“x messaged you”), not a chat bubble claiming the user spoke.
  `design/linear-base.md:21` — “Status circles and small coloured glyphs.
  Colour appears only here and in status.”
- **Why bubbles are wrong here:** `design/taste.md:14` — hierarchy: “one
  subject, everything else turned down. If everything is the same size,
  the user has to read all of it.” `design/taste.md:81-84` — simple tasks
  get direct-manipulation UI; complex tasks get agent/chat; never let AI
  generate raw UI — assemble pre-built components. A wot relay is an
  *event in a timeline*, not the user’s turn.
- **Plain fix (one line):** Render wot-delivered messages as a centred
  activity-timeline entry — small wot avatar/icon, muted “<wot> messaged
  you”, then the content — never in the user-message style.

### 1f. Memory / Skills / MCP in the chat screen is bad UX

- **Complaint:** Management surfaces for memory, skills and MCP servers
  crowd the chat screen.
- **Rule:** `design/taste.md:11-14` — “One screen answers ONE question…
  Delete the rest”; “Two equal-weight primary actions on one screen means
  it should be two screens”; “Every screen is a sentence: one subject,
  everything else turned down.”
- **Fix pattern:** `design/anti-slop.md:39` — “One main action per screen;
  tuck the rest behind progressive disclosure.” Chat’s one job is talking
  to the wot; Memory/Skills/MCP are their own screens (reachable from
  sidebar/settings), surfaced in chat only as a quiet collapsed note when
  they change (see `linear-base.md:22-23` inline chips/timeline as the
  in-chat trace, not the management UI).
- **Plain fix (one line):** Remove Memory/Skills/MCP management from the
  chat screen entirely; chat keeps one subject, those live on their own
  screens linked from the sidebar.

### 1g. Settings hidden; sidebar not scrollable

- **Complaint:** A primary destination is undiscoverable and the nav
  overflows with no way to reach lower items.
- **Rule (navigation home):** `design/linear-base.md:11,26` — three surface
  tiers: dark outer frame, “a sidebar with no fill or border of its own”,
  one inset content panel; sidebar is a “Grouped sidebar: section labels
  with a tiny caret, icon + label rows, favourites.” Settings belongs as a
  labelled row in that grouped sidebar, not buried/hidden.
- **Rule (reachability):** `design/taste.md:12-13` — if a screen fights
  the main screen it should be its own screen; by parity, a destination
  that exists must be reachable — hiding it breaks the one-question-per-
  screen structure because users cannot find the screen at all.
- **Honest gap:** none of the eight files contains a literal “sidebar must
  scroll” / overflow rule. The governing principles above imply it
  (grouped sidebar must expose all groups; `anti-slop.md:48` forbids
  content touching edges/clipping). Anything more specific (scroll
  shadows, sticky section labels) would need `design/tokens.md` /
  `design/web.md` / `design/mobile.md`, which were out of scope here.
- **Plain fix (one line):** Put Settings as a visible labelled row in the
  grouped sidebar and make the sidebar itself scroll when groups overflow.

## 2. The philosophy in one pass

### The one accent rule

- `design/palette.md:14-19,50-54` — neutrals are slate and “the brand
  never touches them”; tint chroma 0.004, hue 255, never above 0.006.
  Never tint greys with brand hue; never Tailwind `slate-900`/Tokyo
  Night/Nord bases (tint 0.02–0.04 reads blue/purple).
- One brand accent only: primary button, focus ring, links, active nav,
  small selected states. Dark: L 0.60–0.74, chroma ≤0.22; light:
  L 0.46–0.60 (`palette.md:51-52`). Hover lighter in dark/darker in
  light; pressed darker.
- `design/palette.md:58-60,64` — “The primary button is the most branded
  thing on the screen… Everything else stays neutral. Colour in data and
  status only.” Status hues are fixed (danger 25, warning 85, success
  150, info 250 by hue) and used for meaning only, so they never fight
  the accent.
- `design/ideals.md:17,64-70` — the ideal switch’s on-blue “is the
  product’s one colour”; in the Android ideal, `primary` is reserved for
  the filled action/selected segment, everything else tonal or outlined.
- Measured basis: `palette.md:24-27` — Linear sampled at chroma
  0.0025–0.0045; median of 44 dark brands 0.002, 32/44 ≤0.008. “Treat
  shipped products as the evidence, and let a measurement beat an
  opinion.”

### Surface tiers

- `design/linear-base.md:11-13` — (1) dark outer frame (slight gradient),
  (2) sidebar with no fill/border of its own, (3) ONE inset content panel,
  1px hairline, soft 10–12 radius. Floating panels (agent chat, command
  menu) sit one level lighter, radius ~16, hairline. Selected row =
  `bg-4` fill; hover = `bg-5`; “No left stripes.”
- `design/palette.md:33-44` — the 12 steps and their jobs: bg-1 outer
  frame L0.14, bg-2 sidebar/main panel 0.20, bg-3 cards/comments 0.235,
  bg-4 raised (composer, popovers, chips) 0.255, bg-5 hover/selected
  0.28; lines 0.30/0.36/0.45; text-4 placeholder-only 0.48, text-3 muted
  0.65, text-2 body 0.86, text-1 headings 0.97 (never pure white).
- `design/palette.md:68` — the only gradient is a slight vertical one on
  the outermost frame (bg-1 toward ~L0.195); “Never a gradient on panels,
  text or buttons by default.”
- `design/ideals.md:69-71` — “Hierarchy comes from surface steps and type
  weight, never from borders or shadows” (Android ideal); pills for
  actions, rounded rectangles for content.
- `design/anti-slop.md:29` — coloured left stripe on cards is banned;
  hierarchy through type and spacing.

### Type rules

- `design/taste.md:30` — one font pair: headings + body; one family
  fine, two max. `anti-slop.md:22` — Inter/Geist/Space Grotesk “by
  reflex” is a flag; choose for the brand.
- `design/linear-base.md:14-15` — text 13–14px, hierarchy by weight and
  grey (`text-1/2/3`), page titles ~24. “Mono only for data: ids, branch
  names, inline code chips, diff counts.” (`anti-slop.md:37` — mono as
  decoration is a flag.)
- `design/ideals.md:48` (Android ideal) — stock platform type, never a
  web font; big bold page title that shrinks into the top bar on scroll;
  section labels “small, bold and plain, not tinted or upper case”.
- `design/ideals.md:51` — rich rows: leading outline icon, large title,
  softer 1–2 line summary, trailing chevron, “tall enough to tap easily,
  never cramped.”
- `design/taste.md:73-75` — consistency doc fixes sizes/heights/verbs;
  design for ugly data (truncate 15–20 chars); compress dense repeats.

### Motion rules: spring budgets and when not to animate

Budgets (`design/motion.md:28-37`):

| Interaction | Budget |
|---|---|
| Tap / press confirm | 100–150ms (press scale ~0.97, spring back) |
| Small state (toggle, chip, check) | 150–200ms |
| List items / cards appearing | 200–300ms (small upward move + fade, stagger ~40ms) |
| Screen push / pop | 300–350ms (directional) |
| Sheet / modal | 350–500ms (spring + scrim fade) |
| Large spatial move | up to 500ms |

“Over 400ms on a small transition feels slow. Ship faster, not slower.”
Physics (`:7-14`): springs over tweens; from the live value; feedback on
pointer-down; drag 1:1; hand velocity to the spring; rubber-band edges;
default critically damped (1.0), bounce ~0.8 only after flick/hero.
M3 curves when springs unavailable (`:41-48`): expressive fast/default/
slow spatial 350/500/650ms, effects 150/200ms.

When NOT to animate (`design/motion.md:60-67`):

- Data entry; flows repeated many times a day; anything blocking a task.
- “Inside productive apps, keep motion to state changes and confirmations.
  Celebrate completions only.”
- No scroll-jacking, flying elements, bouncing/pulsing arrows, spinning
  for no reason, decorative gradient sweeps, hover animations everywhere.
- “One delight moment per meaningful action, not per screen.”
- Signature animation (`:18-24`): every brand gets at least one, used for
  loading/working/thinking/success/empty — never a stock spinner when the
  brand has its own; fixed-step, canvas/CSS first, pause off-screen.

States that frame motion (`design/states.md:7-9,15-19,28-31`): visual
response <100ms even if work takes longer; nothing shown under 1s;
skeleton 1–2s; spinner+text 2–5s; skeletons match real layout.
Reduced motion (`motion.md:71-73`): cross-fades, keep opacity.

### “One main action per screen” — what it means for chat header and settings

Rule: `design/taste.md:12-14` — one screen = one question; two equal-weight
primaries = two screens; every screen a sentence with one subject.
`design/anti-slop.md:39,81` — one main action per screen; rest tuck behind
progressive disclosure. `design/ideals.md:70` — “One filled, high-contrast
action per screen. Everything else is tonal or outlined.” Plus
`ideals.md:64-66`: main button = `primary`, secondary = outlined,
FAB = `primaryContainer` — i.e. a visible ranking, not equal buttons.

- **Chat header:** the one main action is *send/talk to the wot* (via the
  composer, `linear-base.md:25`: bordered box, muted placeholder, round
  send button, small menu on the left). The header holds identity only —
  wot name/avatar, status — with at most quiet icon-only utilities
  (`linear-base.md:20`). It must NOT carry Memory/Skills/MCP buttons:
  those are equal-weight primaries that turn one screen into three forced
  into one (`taste.md:13`). In-chat traces of them are collapsed
  timeline/chip notes, not actions.
- **Settings:** the one main action is *the thing being set* on the
  focused row/section (toggle on, save) in the one filled `primary`
  style (`ideals.md:64,70`; `palette.md:59` — primary button is the most
  branded thing on screen). Every other row is a navigational tile —
  surfaceContainer fill, title + softer summary + chevron
  (`ideals.md:50-51,61`) — i.e. tonal/neutral, never a second filled
  button. Destructive actions sit away from the primary with extra
  spacing (`states.md:58`). Grouped under plain small-bold section
  labels, one group = one rounded block (`ideals.md:50`), which is also
  the anti-slop fix for a settings page that looks like a wall of stock
  rows (`anti-slop.md:39`).

## 3. Root-cause summary

Every complaint above is the same failure in shey’s terms: defaults nobody
chose (`anti-slop.md:3-5`). The fixes are never “add a widget” — they are
refusals: refuse overflow (truncate), refuse a second plus (one verb/icon,
menu the rest), refuse management UI inside chat (one question per
screen), refuse wot-as-user bubbles (activity timeline), refuse two filled
actions (one primary, rest tonal), refuse tinted/rainbow colour (slate
neutrals + one accent), and refuse decorative motion (springs only,
inside the budgets, only for state changes/confirmations — plus one
signature animation built properly). The uniqueness test
(`taste.md:67-69`) is the final gate: logo covered, could this settings
page be any product? If yes, it fails.

## Sources

Local shey design files (the only files read, per brief):

- `/Users/testuser/.agents/skills/shey/design/INDEX.md` — knowledge-base
  map; “Rules only, one home per rule” (line 3).
- `/Users/testuser/.agents/skills/shey/design/taste.md` — intent/one
  question per screen (11–15), four ones (24–33), ugly data (73–76),
  design-rules-not-screens (81–84), uniqueness test (65–69).
- `/Users/testuser/.agents/skills/shey/design/linear-base.md` — three
  surface tiers (11–13), 13–14px/mono-for-data (14–15), custom parts
  inc. activity timeline and composer (19–27).
- `/Users/testuser/.agents/skills/shey/design/ideals.md` — switch/button
  colour roles (5–41), Android settings look: grouped tiles, rich rows,
  one filled action (43–71).
- `/Users/testuser/.agents/skills/shey/design/anti-slop.md` — visual
  flags table (9–55), copy flags (63–72), 60-second slop check (74–82).
- `/Users/testuser/.agents/skills/shey/design/motion.md` — springs
  (5–14), custom/signature animation (16–24), timing budgets (26–37),
  hard rules (52–58), when not to animate (60–67), reduced motion (69–73).
- `/Users/testuser/.agents/skills/shey/design/states.md` — feedback
  speed (5–9), loading by wait time (11–24), skeletons (26–31), empty/
  error/destructive (33–59).
- `/Users/testuser/.agents/skills/shey/design/palette.md` — slate neutrals
  (12–19), 12-step ramp (29–46), one accent (48–54), where brand shows
  (56–60), status hues (62–64), gradient rule (66–68), checks (70–76).
