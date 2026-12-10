# Round 2 review — Messages A, Memory B, Settings A, current Sidebar

Verdict: **FAIL for build, PASS as directions to iterate.** All three user-picked
directions are keepable. The current sidebar stays only as a shell to fix, not as
a layout to ship. 6 P0 (block build until the round-2 fix below is shown),
23 P1 (fix in round 2), 8 P2 (note for build). Every must-fix names its rule.

Scope read: `docs/tasks/desktop-revamp.md`, `docs/research/grok-chat.md`,
`docs/research/linear-app.md`, `docs/research/shey-philosophy.md`,
`docs/research/desktop-code-audit.md`, winner branches in
`variant_messages.rs` (A, `which==1`), `variant_memory.rs` (B, `which==2`),
`variant_settings.rs` (A, `which==1`), sidebar/header sections of `main.rs`,
screenshots `variant-messages-a.png`, `variant-memory-b.png`,
`variant-settings-a.png`, `apps/desktop/demo/launch.png`, and Shey
`design/INDEX.md`, `psychology.md`, `taste.md`, `linear-base.md`, `ideals.md`,
`anti-slop.md`, `motion.md`, `states.md`, `tokens.md`, `done.md`.

Evidence limits (not designer faults, but they bound this review):
- `docs/design.md` and `docs/avoid.md` **do not exist** in this worktree
  (verified by listing). The four-ones lock those files should hold is missing;
  see X2.
- All screenshots are dark, desktop-wide. No light-mode, 375/768-width, hover,
  focus, pressed, or disabled frame was provided for any part. Hover/pressed
  judgements below come from the winner code. No verdict on light mode is
  possible from the evidence given; see X4.
- `apps/desktop/demo/launch.png` is a simplified demo sidebar (big bot tiles,
  centred "Launch Bot" header pill, Stop/Share pills, user row, no Settings or
  header pills visible). It differs from production `view()` in `main.rs`.
  Sidebar structure below is judged from `main.rs` code; the screenshot is
  judged only for density, tiles, and the clipped/absent Settings symptom.
- No gear glyph exists in current sidebar code: `nav_row` (`main.rs:2700-2715`)
  renders a 7px dot, not a gear. OQ7 is judged as "do not add a text gear as
  the fix", see D4.

---

## Must-fix list (execute in this order)

Format: [Part][priority] Screen : wrong : exact fix : rule (file + heading/line).

### Cross-part (all winners)

- X1 [All][P0] Winners together : product accent splits three ways — teal send/dots
  in Messages, blue Save (`MENTION`) in Settings, green `Shared`/amber stars in
  Memory : converge on ONE product accent, teal `ACCENTS[0]`, for send, Save,
  switch-on track, active nav, thinking status; `MENTION` blue only on real
  interactive @mentions; green/amber only where defined as data/status below :
  `design/tokens.md` "Color" lines 56-61 (one accent, semantic only for meaning);
  `design/ideals.md` "Switch" line 17 (on-blue "is the product's one colour").
- X2 [All][P0] Project docs : `docs/design.md` missing, so style/palette/font
  pair/radius-per-role/signature/motion motifs are unlocked and hard-coded hex
  (`#f5f5f5`, `#111111`, `#1a1a1a`) already appears in winners : round 2 adds a
  one-page `docs/design.md` draft locking the four ones, the X1 accent, radius
  per role, the Messages divider as named signature, and 2-3 motion motifs; no
  new hard-coded hex in round 2, every colour/size is a named token constant :
  `design/done.md` "Identity" lines 6-10; `design/tokens.md` line 3 (never
  hardcode values in components).
- X3 [All][P1] All screens : muted text (`MUTED`, 11.5-12.5px) everywhere, no
  contrast evidence : run a contrast tool on every text/surface pair (body,
  meta, placeholder excluded, Save label, dark text on teal send), publish
  ratios in the round-2 reply; any reading text below 4.5:1 moves up one grey
  token (`TEXT3` role) : `design/tokens.md` "Contrast and accessibility floor"
  line 101 (check with a tool, never by eye).
- X4 [All][P2] All screens : dark wide frames only : round 2 adds one
  ~800px-wide frame per part (Messages column, Memory clamp, Settings rows);
  add light-mode frames only if a light theme actually ships :
  `design/done.md` "Craft" line 20 (works at 375/768/1440 and 200% text).

### Messages A — centred notice

- M1 [Messages][P1] Chat transcript, bob relay : short relay only; a long relay
  would push the whole conversation down with no way to fold it : clamp relay
  body to 3 measured lines under the always-visible divider, add quiet text
  button "Show relay" / "Show less" that expands/collapses in place; no button
  when the relay fits : `design/taste.md` "Consistency and craft habits" line 74
  (truncate, show full on hover/tap); `docs/research/grok-chat.md` line 92
  (expandable "messaged you" divider).
- M2 [Messages][P1] Composer : mic circle and filled send shown together, both
  38px, send enabled with an empty draft, mic glyph is a bare "●" dot : one
  trailing slot, same size/position, swapping Mic (empty+idle) → Send (text
  present) → Stop (running), 150ms crossfade; round 2 shows all three states;
  mic state uses a real mic icon asset, never a dot glyph :
  `docs/research/grok-chat.md` lines 32, 105 (Mic→Send→Stop one slot);
  `design/taste.md` "Intent first" line 13 (two equal primaries = two screens);
  `design/tokens.md` "Icons" lines 94-96 (one real icon family).
- M3 [Messages][P1] Thinking row : verb is a hard-coded designer string
  ("Checking the three indexes…", `variant_messages.rs:601-604`) and subline
  "Thought · a few seconds" has no elapsed time : live verb comes from the
  run's status event (current action in plain words, never raw tool output),
  fallback "Thinking · Ns" with a counting elapsed timer, changing text after
  5s; annotate the source in code and show a >10s specimen in round 2 :
  `design/states.md` "Loading by wait time" lines 15-21;
  `design/psychology.md` "The honesty line" lines 59-61 (feedback must match
  something real).
- M4 [Messages][P1] Chat screen states : no empty, streaming, queued, paused or
  error frame exists : round 2 adds frames — (a) empty chat: wot name +
  "Message {wot} to start" + composer focused, no starter chips; (b) streaming:
  partial wot text growing, thinking row replaced by answer; (c) queued user
  message above composer with "Send now" and remove; (d) inline approval/
  guardian card specimen in transcript; (e) send-failed error: what happened +
  Retry, draft kept : `design/states.md` lines 3, 35-45 (every screen ships
  loading/empty/error; error = what + do + control);
  `docs/research/grok-chat.md` lines 64, 95 (approval cards inline).
- M5 [Messages][P1] Wot reply bullets : teal "•" glyph touches the first word
  in the screenshot despite `gap(8.0)` (`variant_messages.rs:109-122`) : give
  the bullet span a trailing space/padding token (8px) so dot-to-word gap
  equals word spacing at 15px; re-screenshot the list only :
  `design/tokens.md` "Spacing" lines 16-18 (exact alignment, 2px off shows);
  `design/anti-slop.md` line 47 (off-by-2px alignment flag).
- M6 [Messages][P1] Composer + bubble controls : mic/send have press scale
  .94/.92 but no hover fill, no focus ring, no disabled state in code
  (`variant_messages.rs:479-512`) : add hover (one surface/accent step lighter
  in dark), visible focus ring, pressed scale 0.97; Send disabled
  (desaturated) exactly when the draft is empty and no run is stopping :
  `design/tokens.md` lines 82-84 (state colors) and 104 (hover, pressed,
  focused, disabled on every interactive element).
- M7 [Messages][P1] Thinking/meta type : verb 13px and sublines 12px in
  `MUTED`/`TEXT3` (`variant_messages.rs:207-222`), below the caption floor :
  verb 13.5-14px in `TEXT2`, subline 13px in `TEXT3`, then X3 contrast check :
  `design/tokens.md` "Type" lines 38-40 (caption 13, body never below 14);
  `design/linear-base.md` line 14 (13-14px, grey does hierarchy).
- M8 [Messages][P1] Thinking orbit motion : rotation+scale loops with no
  reduced-motion path : under reduced motion show the static 3-dot mark at
  rest, no rotation/scale loop; keep orbit on transform only :
  `design/motion.md` "Custom animation" line 23 and "Reduced motion" lines
  71-73; "Hard rules" lines 54-56 (transform/opacity only).
- M9 [Messages][P2] Accent use in transcript : teal on bullets, both sender
  dots, orbit and send makes every element the accent : bullets go neutral
  `TEXT3`; each sender dot takes that wot's own existing accent from bot data
  (identity is data), name in `TEXT2` carries identity if colours clash :
  `design/tokens.md` "Color" lines 60-61 (colour in data/status, not
  decoration) and line 68 (icons need no colour, colour means status/active).
- M10 [Messages][P2] Header : "A · centred notice" designer label sits in the
  production header where utilities belong : keep the label for round-2
  judging only; production header right side stays empty except transient
  Stop; lock user-pill radius 20 and composer pill radius as named radius
  tokens : `design/anti-slop.md` line 52 (demo data shipped flag);
  `design/tokens.md` "Radius" lines 28-30 (one radius per role).

### Memory B — compact hairline rows

- B1 [Memory][P1] Fact rows, longest item : "Show all" is a no-op button
  (`quiet_button` `on_press` is empty, `variant_memory.rs:156-170`) and only
  the single longest fact is clamped : wire Show all → Show less toggling the
  full/clamped body in the scene, every row clamped uniformly to 3 lines (B2);
  round 2 shows one collapsed and one expanded row : `design/anti-slop.md`
  line 53 (broken flows: every CTA goes somewhere real).
- B2 [Memory][P1] Fact rows, all widths : clamp is a fixed 330 chars on the
  longest fact only (`variant_memory.rs:330-337`) — at a narrow window 330
  chars is 6+ lines, at wide it is under 2 : budget = 3 lines derived from the
  measured row width (chars ≈ width / avg char width at 13.5px), cut at a word
  boundary with "…", applied to every row : `design/taste.md` line 74 (ugly
  data); `design/done.md` line 20 (works at all widths);
  `docs/research/linear-app.md` lines 198-199 (2-line clamp, full via peek).
- B3 [Memory][P1] Memory screen states : no loading, empty, no-results or
  error frame : round 2 adds — skeleton rows matching meta/body/meta shape;
  empty: "No facts yet" + one guiding line ("Ask {wot} to remember something
  and it lands here") + button to a chat; search-no-results: name the query +
  "Clear search"; load error: what happened + Retry :
  `design/states.md` lines 3, 26-45 (skeletons match layout; empty guides;
  search-no-results says what was searched).
- B4 [Memory][P1] Share/Forget actions : "Forget" sits inline with Share at
  equal weight, no confirm or undo; paired labels are asymmetric ("Share" vs
  "Make private") : immediate Forget + 8s undo toast naming the fact
  ("Forgotten: 'Prefers short answers…' Undo"); pair becomes "Make shared" /
  "Make private"; successful share/private change gets an inline success
  confirmation : `design/states.md` "Destructive actions" lines 57-59 (prefer
  undo) and "Success" lines 61-64; `design/taste.md` line 73 (one verb per
  action, consistency doc).
- B5 [Memory][P1] Meta line semantics : green "Shared" implies good/safe while
  shared means more exposed; amber stars read as warning; sizes are 11.5px :
  "Shared" in `TEXT2` semibold (the word carries the meaning, no green); keep
  stars amber only as defined importance *data* with a screen-reader label
  "Importance 3 of 5"; meta up to 13px `TEXT3` : `design/tokens.md` "Color"
  lines 56-57 (semantic colours only for meaning); "Type" lines 38-40.
- B6 [Memory][P1] Row actions presence : Share/Forget/Show all always visible
  at the same weight as meta text on every row : actions stay quiet `TEXT3`
  but reveal on row hover/focus (Show all always visible when clamped);
  Forget is the trailing action with 16px extra gap from Share :
  `design/states.md` line 58 (destructive away from primary, extra spacing);
  `docs/research/linear-app.md` lines 149-151 (transient tools materialise
  when relevant).
- B7 [Memory][P2] Expanded long token : the 60-char URL is hard-chunked at 28
  chars (`variant_memory.rs:105-128`) which can break the token the fact says
  to keep whole : expanded view renders long tokens with break-anywhere,
  selectable, full text intact; collapsed clamp never cuts mid-token :
  `docs/research/linear-app.md` lines 201-203 (break-anywhere where the exact
  value matters); `design/linear-base.md` line 15 (mono only for data).
- B8 [Memory][P2] Header chrome : prototype caption line ("Compact rows —
  fact text clamped… variant-memory-b") and a 240px fixed search box : caption
  removed in production; search box shrinks (`min_w(0)`, grows) at narrow
  width so the title never squeezes off : `design/anti-slop.md` line 52;
  `design/tokens.md` line 16 (16-24px edge padding, min-width:0 truncation
  pattern from `docs/research/linear-app.md` lines 192-197).

### Settings A — grouped rows, one scroll

- S1 [Settings][P1] Value pills (model/effort/mode/wot/tokens) : pills look
  like static labels — no button role, no hover/pressed/focus, no chevron
  (`variant_settings.rs:37-50`) : pill gets button role + surface-step hover +
  focus ring + trailing chevron from the icon asset set (12px, `TEXT3`), and a
  screen-reader label "Default model, currently deepseek-v4.1-flash, choose";
  round 2 shows one pill in its open-menu state : `design/tokens.md` lines
  94-97 (icons) and 104 (every control hover/pressed/focus/disabled);
  `design/ideals.md` line 51 (rich rows end in a trailing chevron).
- S2 [Settings][P0] Switches : both "on" switches render as a grey track with
  a white thumb, indistinguishable from off (`variant_settings.rs:53-70`) :
  round 2 recolours the on-track to the X1 product accent and shows an off
  specimen + hover + focus; build implements the ideal switch roles (vivid
  accent on-track with lighter top rim, neutral mid-grey off-track, near-white
  thumb in both states, thumb/track ≈5:1) : `design/ideals.md` "Switch" lines
  5-19, esp. line 17; `design/motion.md` line 31 (toggle 150-200ms — add thumb
  motion, currently none).
- S3 [Settings][P1] Save : Save is a single blue pill at the end of the scroll
  (`variant_settings.rs:245-251`), always enabled, no dirty/saving/saved
  states : move Save (+ quiet "Revert" text button) into a pinned footer bar
  inside the content panel; Save disabled until dirty; saving = fixed-size
  button, spinner + "Saving…", double-submit blocked; saved = inline check +
  "Saved"; error keeps typed values inline + Retry : `design/states.md` lines
  24 (button loading), 43-45 (errors), 61-64 (success);
  `design/ideals.md` line 70 (one filled action per screen).
- S4 [Settings][P1] Settings states : no loading/empty/invalid frame; a long
  model name in a pill has no truncate/max-width (`variant_settings.rs:37-50`) :
  round 2 adds skeleton groups specimen, invalid-token inline error specimen
  ("Tokens must be a whole number" next to the field, value kept), and a long
  model name pill truncated with full name on hover/open :
  `design/states.md` lines 3, 26-31, 43-45; `design/taste.md` line 74.
- S5 [Settings][P1] "Max run tokens" value : raw `120000`, no unit, no helper
  (`variant_settings.rs:205-210`) : display "120,000" with helper "Stop a run
  after this many tokens" in the summary slot; numeric pill becomes a text
  field in build : `design/tokens.md` line 50 (one number locale);
  `design/anti-slop.md` line 71 (vague labels: say what and which unit).
- S6 [Settings][P2] Row copy/size : summaries at 12.5px; row label "Method"
  under a "Compaction" group is vague : summaries to 13px `TEXT3`; relabel
  row "Compaction tier", summary unchanged : `design/tokens.md` lines 38-40;
  `design/anti-slop.md` line 71.

### Current sidebar (+ chat header in `main.rs`)

- D1 [Sidebar][P0] Sidebar column : no scroll container; bots + chats + nav
  stack past `h_full` and push Settings/user row off the bottom
  (`main.rs:2791-2959`, audit §6) : three zones — fixed top (search + New
  chat), scrolling middle `flex:1; min-height:0` (Wots, Chats, Library,
  Workspace), pinned bottom (`flex-shrink:0`, hairline above: Settings row +
  user row); round 2 shows a 30-chat frame proving Settings stays visible :
  `docs/research/linear-app.md` "Sidebar structure" lines 58-78 (pinned vs
  scrolling, the adopted pattern); `design/anti-slop.md` line 48 (content
  clipped/touching edges flag).
- D2 [Sidebar][P0] Create actions : three `+` glyphs — sidebar `new-chat-btn`,
  composer `composer-plus` doing the same `new_chat`, and `new-wot-btn`
  (`main.rs:2815, 2870-2878`; audit §2) : exactly one `+` glyph in the whole
  shell — labelled "＋ New chat" pill at sidebar top next to search; composer
  loses its `+` entirely (M2 slot only); "New wot" becomes a labelled text
  button in the Wots header, no bare circle : `docs/research/grok-chat.md`
  lines 89, 103 (two creates, two places, never two identical `+` side by
  side); `design/taste.md` line 75 (compress button rows into a menu).
- D3 [Sidebar][P0] Chat header pills : Memory/Skills/MCP/Persona `mini_pill`s
  permanently crowd the header (`main.rs:3067-3099`) : header keeps only wot
  avatar+name+status and a trailing "…" overflow button (Stop appears only
  while running); round 2 ships two frames — closed header (hero) and the
  open "…" menu listing Memory, Skills, MCP servers, Persona — production is
  click-to-open only : `design/taste.md` lines 12-14 (one question per
  screen) and 75; `design/anti-slop.md` line 39 (one main action, tuck rest
  behind progressive disclosure); `docs/research/linear-app.md` lines 160-168.
- D4 [Sidebar][P1] Settings row icon : brief assumes a gear glyph that renders
  asterisk-like at 14px; current code has only a 7px dot on every nav row :
  do not add a text "⚙" glyph; Settings row = real gear icon asset (16px, one
  icon family/weight, `TEXT2` grey, accent only when active) + "Settings"
  label; other nav rows keep dots in round 2, build swaps in the same icon
  family : `design/tokens.md` "Icons" lines 94-96 (one family, never emoji/
  text glyphs); `design/linear-base.md` line 26 (grouped sidebar icon+label).
- D5 [Sidebar][P1] Wot tiles : three large rainbow tiles (teal/purple/pink) in
  the launch screenshot eat the height that pushes Settings off and read as
  decoration, not status : remove the tile row; every wot is a uniform 34px
  row (22px initial avatar in that wot's data colour, name, one status dot)
  inside the scrolling Wots section : `design/anti-slop.md` line 14 (every
  icon a different bright colour flag); `design/linear-base.md` lines 21, 26
  (colour only in status; grouped icon+label rows); `design/tokens.md` line 68.
- D6 [Sidebar][P1] Sidebar states : no empty/loading/error frame; daemon-down
  is a muted subtitle ("Demo · wotd not reachable yet") with no recovery :
  round 2 adds — empty Wots/Chats with guide buttons ("Create your first wot",
  "Start a chat"), skeleton rows while loading, and a calm pinned-bottom
  offline banner "Daemon not reachable. Retry" above the user row :
  `design/states.md` lines 3, 35-39 (empty guides), 49-53 (offline banner,
  cached reads, no blocking modal).
- D7 [Sidebar][P1] Sidebar motion : search row and header pill carry
  `enter_in_instant()` (`main.rs:2852, 3052`) which the audit found suppresses
  live enter transitions (audit §3, labelled a guess there) : remove
  `enter_in_instant()` from those elements, keep enter transitions on new
  rows/menus only (transform/opacity, token springs), reduced-motion crossfade
  for the "…" menu : `design/motion.md` lines 54-56 (entrance plays once per
  visit) and 71-73; `docs/research/desktop-code-audit.md` §3 lines 44-49.
- D8 [Sidebar][P2] Chat row delete : always-visible 22px "✕" on every chat row
  (`main.rs:2935-2951`) : show delete on row hover/focus only; deletion gets
  confirm-or-undo (toast with Undo), destructive styling only in that moment :
  `design/states.md` lines 57-59; `docs/research/linear-app.md` lines 149-151.
- D9 [Sidebar][P2] Evidence frame : `launch.png` demo sidebar differs from
  production `view()` (tiles, centred pill, Stop/Share) : re-shoot the sidebar
  frame from the production view after D1-D6 before build sign-off :
  `design/anti-slop.md` line 52 (demo data shipped flag).

---

## Open questions (one line each)

- OQ1 Messages: **Yes** — clamp long relays to 3 lines with "Show relay"/"Show less" under the always-visible "bob messaged you" divider (M1).
- OQ2 Messages: **Yes** — one trailing composer slot swaps Mic → Send → Stop by state; never mic and send together (M2, Grok pattern).
- OQ3 Messages: live verb text comes from the run's status event (current action in plain words from the daemon/agent loop), counting elapsed time, never a hard-coded or fabricated string (M3).
- OQ4 Memory: **Yes** — clamp budget scales with measured row width to a uniform 3-line clamp on every row, not fixed 330 chars on the longest only (B2).
- OQ5 Memory: @mentions inside fact text **stay plain** body colour — colour is reserved for real interactive mentions, or the paragraph becomes confetti that implies links (B7 note; screenshot already plain, keep it).
- OQ6 Sidebar: click-to-open is the product design; an always-open menu is acceptable in round 2 only as a second labelled stub frame next to the closed-header hero, never as the shipped layout (D3).
- OQ7 Sidebar: **icon asset** — a real gear from the one chosen icon family at 16px beside the "Settings" label; never a text glyph (D4).
- OQ8 Settings: look-only stubs are acceptable for the round-2 winner **only** with the S1/S2 specimens added (one open pill menu; switch on/off/hover/focus); real controls are a build gate (S1-S3).

---

## Per-part evidence

### Messages A — centred notice ("bob messaged you" divider)

Page structure (from screenshot + `variant_messages.rs:545-622`):
header 56px [shey dot] "Weekly release notes" / "shey · bob is in this chat
too" + designer label right → hairline → centred column max 720px: "Today" →
user pill right (max 540, wraps) → wot reply left, bubble-free (bold lead,
teal-bullet list, "Worked 14s · read the release notes…" meta) → bob divider
(rule — ↩ [b] **bob** messaged you · 09:41 — rule) → bob relay left in `TEXT2`
→ long user pill right (wraps inside pill) → thinking row (orbit dots +
"Checking the three indexes…" / "Thought · a few seconds") → composer pill
(max 720, h56): field | mic "●" circle | teal send "↑" circle.

1. One question / one main action. The screen answers "what did shey and bob
   say, and what do I send next?" — correct single question, and the centred
   divider does the attribution job the old white user-bubble failed (audit
   §4). Violations: mic + send as two always-visible equal circles (M2), and
   the designer label in the header (M10). Send is the one filled action —
   correct per `ideals.md:70` once mic is folded into the same slot.
2. Psychology (`design/psychology.md`). Applies: **Smart defaults** (Six
   levers #1, line 7) — placeholder names the current wot ("Message shey"),
   header identity pre-selected, no model picker demanded up front.
   **Premium feel** (lines 17-24): #1 Anticipate — the thinking verb shows
   work before the user asks; #2 Pace transitions — press feedback and one
   enter motion; #5 Consistency so complete it is invisible — one divider
   signature, one accent after X1; #8 Errors tell people how to fix it —
   currently missing (M4). **Emotional design** (line 51): "Worked 14s · read
   the release notes and the migration log" reports what the wot actually did,
   human feedback not a bare tick. **Honesty line** (lines 59-61): the verb
   must match the real live action or it is manipulation (M3). Deliberately
   not applied: Goal gradient / Loss aversion — no fake progress ring, no
   guilt copy on errors.
3. Hierarchy / accent / tests. Hierarchy is by type weight and grey
   (bold lead, `TEXT` reply, `TEXT2` relay, `TEXT3` meta) with one hairline
   divider — surface/type, not boxes: pass, and the relay correctly sits
   *below* its divider in quieter `TEXT2` so provenance reads first. Accent:
   teal is spent on bullets, both dots, orbit and send (M9). Cover-the-logo:
   partially unique — the ↩ + initial-dot divider plus "Worked 14s" meta is a
   nameable signature (`taste.md:68`), everything else could be any chat app.
   Re-colour test: swap teal for blue and nothing breaks because identity
   lives in the divider/orbit/type, not the hue — acceptable only if the
   divider is locked as the signature in X2's doc; the orbit is the second
   candidate signature (custom thinking animation, `motion.md:18-24`).
4. States. Present: long user text wraps inside its pill (audit §1 fixed),
   thinking verb + timed-feel subline, truncated header/verb. Missing: empty
   chat, streaming partial answer, queued message with Send now/Remove,
   paused-needs-approval and guardian/secret inline cards, send error +
   retry, offline, disabled send, hover/focus on mic/send, stop-while-running.
   All are must-fixes M2-M4/M6, not optional polish — a chat screen without
   queued/error/empty frames cannot be built safely (`states.md:3`).
5. Motion. Winner correctly drops `enter_in_instant()` and uses `enter_rise()`
   (code comment lines 18-21, audit §3). Remaining: orbit has no
   reduced-motion path (M8); press scales .92/.94 are off the ~0.97 token
   (M6); enter must play once for new messages only — verify on video, since
   full-tree rebuilds made mount detection flaky in the audit (§3). Budgets
   (`motion.md:28-34`): press 100-150ms, list enter 200-300ms.
6. Copy. Plain words throughout; no banned slop words (`anti-slop.md:67`).
   One name problem: live phase is called "Checking…" (verb), "Thought · a
   few seconds" (subline) and finished phase "Worked 14s" — pick one verb
   family (live "Checking… · 12s", done "Worked 14s") per `taste.md:73`.
   "bob is in this chat too" is plain and specific: pass.
7. Visible flaws. Bullet dots touching words (M5) is the screenshot's clearest
   defect. Mic "●" is not an icon and reads as a recording dot (M2). The
   variant label top-right is prototype chrome (M10).

### Memory B — compact hairline rows, clamped longest

Page structure (`variant_memory.rs:330-504`): "Memory" 24px + "@launch-bot ·
facts this wot remembers, private unless marked Shared" + prototype caption,
search field right (240px) → hairline-separated rows: meta line (kind ·
★★★☆☆ · #id · Shared · #tags) → body 13.5px wrapped (longest clamped to
3 lines + "…", others full) → bottom line ("used ×4 · learned 2 days ago" +
Share/Make private + Forget [+ Show all on the clamped row]).

1. One question / one main action. Question: "what does this wot remember
   about me, and is it shared?" — one question, correctly a list, not cards.
   The per-row actions are secondary utilities, but shown at equal weight on
   every row they compete with reading (B6). Search is the screen's main
   action and is correctly quiet at top-right.
2. Psychology. Applies: **Smart defaults** (Six levers #1) — private is the
   unmarked default, only "Shared" is flagged, matching the vault rule that
   the wot decides. **Premium feel** #5 Consistency — one meta pattern per
   row so scanning is invisible; #6 Empty states that guide and #8 Errors
   that fix — both missing (B3). **Loss aversion** (Six levers #5, line 11)
   applies in its one honest form: Forget names the actual fact being lost
   (B4), never fake urgency. **Honesty line** — choices stay reversible, so
   Forget needs undo and Make private must be one tap back (B4). Not applied:
   Reciprocity/IKEA gamification of memory counts — "used ×12" is data, not a
   reward (B5 copy note: "used" should say recalled/injected to be honest
   data, P2 wording inside B5's edit).
3. Hierarchy / accent / tests. Strong pass on surface/type: no card fill, no
   border boxes, hairlines only between rows (`linear-base.md:11-13` tiers),
   meta in small grey vs body in `TEXT`. Accent spend is the problem: green
   + amber + `TEXT` body compete before the text does (B5). Cover-the-logo:
   this could be any notes/settings list today. Nameable signature candidates
   are the star+Shared meta pattern; lock one in X2 or this stays generic.
   Re-colour test fails quietly: recolour green/amber and it is still a
   generic list — identity must come from the meta pattern and type, which is
   why B5 removes colour-as-meaning and keeps type carrying it.
4. States. Present: hover fill + press scale on quiet buttons (code lines
   164-167), wrapped long token without right-edge overflow (the §1 bug is
   fixed here), clamped longest row. Missing: loading skeleton, empty,
   search-no-results, error+retry, expanded state, disabled, forget
   confirmation/undo, share-success feedback, focus-visible on rows/buttons.
   B1-B4 cover these. Long-text: uniform width-derived clamp (B2) plus
   break-anywhere expanded token (B7).
5. Motion. Quiet buttons already use the right press token (0.97, SNAP —
   within the 150-200ms small-state budget, `motion.md:31`). Missing: row
   enter for newly learned facts (200-300ms, stagger ~40ms, `motion.md:32`)
   and any expand motion — expansion must not tween height (`motion.md:54`);
   use the existing snap/fade token and accept the layout step (B7). No
   reduced-motion variant exists for the expand; crossfade fallback applies
   (`motion.md:71-73`).
6. Copy. Mostly plain. Fixes: "Share"/"Make private" asymmetry and "used ×N"
   vagueness (B4/B5); the fact bodies themselves are user data — em dashes and
   "(yo stop it)" inside facts are content, not UI copy, and stay. Kind labels
   are lowercase ("fact", "preference") while every other heading is title
   case — one naming style per `taste.md:73` (fold into B5's edit). No banned
   slop words found.
7. Visible flaws. Fixed-330 clamp on the longest only (B2) is visible as
   uneven row heights; the 3-day-old short facts and the 3-line clamped row
   scan at three different densities. "Shared" green on 3 of 5 rows is the
   loudest element on the screen (screenshot) — louder than the facts.
   @mentions in the first fact render plain white, which is correct (OQ5).

### Settings A — grouped rows, one scroll

Page structure (`variant_settings.rs:153-270`): "Settings" 24px → group label
"Basics" over one rounded surface block (radius 12, hairlines between rows):
Default model / Effort / Approval mode / Default wot, label+summary left,
value pill right → "Learning": Passive learning + switch → "Guard": Stuck
detection switch + Max run tokens pill → "Compaction": Method + Summary
model pills → blue Save pill bottom-right at scroll end.

1. One question / one main action. Question: "what are my defaults and
   guardrails?" — one question. Main action is Save, the page's only filled
   accent element: correct shape (`ideals.md:70`, `taste.md:13`). Violations:
   Save scrolls away at the end of a long page so the one action is not
   reachable without scrolling (S3), and every control looks equally inert
   so nothing reads as *the* thing to change (S1/S2).
2. Psychology. Applies centrally: **Smart defaults** (Six levers #1, line 7)
   — this screen *is* the defaults setting; each row shows the current
   default as a recommendation with its consequence in the summary
   ("Reads and workspace writes run freely. Riskier commands ask first") —
   **Premium feel** #1 Anticipate (line 17). **Contrast/anchoring** (Six
   levers #6, line 12): Basics first sets the scale of the page; keep it
   first. **Premium feel** #5 Consistency — one pill pattern, one switch
   pattern; #8 Errors tell how to fix — missing inline validation (S4).
   **Honesty line**: edits must be reversible as easily as they are made —
   Revert beside Save, no asymmetric trap (S3); Loss aversion only in its
   real form, "3 unsaved changes", if a discard warning ever appears.
3. Hierarchy / accent / tests. Best hierarchy of the three winners: group
   label (small, bold, plain — not uppercase/tinted, `ideals.md:48`), one
   surface block per group, hairlines inside, label/summary/control by type
   and grey — exactly the audit §7 fix. Caveat: the file's own evidence
   (`linear-app.md:84-96`) recommends one section per page for large settings
   sets; A is acceptable at ~9 controls but becomes a wall again as Secrets/
   MCP/per-wot pages arrive — P2 build note inside S6's scope: split by
   group when controls exceed ~12, do not redesign now (user picked A).
   Cover-the-logo: could be iOS Settings or Linear with the logo covered.
   Signature candidate: the ideal switch (S2) plus grouped-block rhythm —
   lock in X2. Re-colour: blue→teal (X1) changes nothing structural, which
   confirms identity must come from switch/block/type, not hue.
4. States. Present: wrapped two-line summaries inside rows (no right-edge
   overflow), grouped surface separation. Missing almost everything else:
   pill hover/pressed/focus/open, switch off/hover/focus/disabled, numeric
   invalid, dirty, saving, saved, save-error, loading, empty model/wot list,
   long model name. S1-S5. This is the part where "looks finished" is most
   misleading: the screenshot is a static specimen, not a control set.
5. Motion. Save press (0.96, SNAP) is within budget. Switch thumb has no
   motion at all — small-state budget is 150-200ms (`motion.md:31`, S2).
   Pill menu open (when built) is a popover: effects 150-200ms token
   (`motion.md:46-48`), panel enter within sheet/modal budget only if it
   becomes a sheet. No group/row enter transitions in A — correct for a
   repeatedly visited settings page (`motion.md:62-65`: no motion in repeated
   flows); do not add scroll reveals.
6. Copy. Plain and specific; summaries name consequences. Fixes: "Method"
   vagueness (S6), "120000" unit/format (S5). No banned slop words. "Passive
   learning" is product jargon but used consistently everywhere — keep.
7. Visible flaws. Value pills read as grey labels stuck to the right edge, not
   controls (S1 — the brief's named flaw, confirmed in screenshot and code:
   no role, no chevron). Both switches read "on = grey" (S2). Save blue is a
   different accent from Messages teal (X1). "120000" is the only unformatted
   number on the screen.

### Current sidebar — keep current, fix in place (both round-1 variants rejected)

Page structure (production `main.rs:2791-3020`): fixed 260px column, no
scroll: traffic-light spacer → top-right search "⌕" + new-chat "+" circles →
conditional search field → "Wots" header + new-wot "+" → up to 3 bot tiles →
bot rows → "Chats" rows (title truncates, `@bot` tag, delete ✕) → Library
(Memory, Skills, MCP Servers) + Workspace (Jobs & Runs, Secrets) nav →
grow spacer → Settings nav row (7px dot + label) → user row. Chat header
separately carries Memory/Skills/MCP/Persona pills (`main.rs:3067-3099`).

1. One question / one main action. Sidebar's job is "where do I go / what
   needs me" — one question, but three competing `+` glyphs (D2) and four
   header pills in the chat (D3) make the shell answer four questions at
   once. This is the single worst one-action violation in the app today.
2. Psychology. Applies: **Smart defaults** (Six levers #1) — default wot and
   its chats preselected at top, New chat as the labelled first action
   (D2). **Premium feel** #1 Anticipate — unread/running dots should surface
   what needs attention before the user asks (the roster states in
   `grok-chat.md:54`); today dots are unexplained decoration, so either label
   them (status text for screen readers) or remove them (D5 edit).
   #5 Consistency invisible — nav rows already share one pattern; keep it.
   #6 Empty states guide — missing (D6). **Retention / Earned switching
   cost** (`psychology.md:45`): the scrolling chat history is user-owned
   value made visible; making the middle scroll (D1) is what lets that value
   pile up without breaking navigation. **Honesty line**: daemon-down must
   be said plainly with a Retry, not buried in a subtitle (D6).
3. Hierarchy / accent / tests. Selected row = soft fill (no left stripe),
   hover step, type-weight active state: correct `linear-base.md:13`
   pattern in code. Accent: active dot teal is the only accent in nav —
   correct discipline, undermined by the rainbow tiles in the screenshot
   (D5). Cover-the-logo: tiles + dots could be Slack/Discord; uniform wot
   rows with initial avatars + `@tag` chat tags are the nameable signature
   to lock in X2. Re-colour: Linear with the logo covered is the failure
   mode `linear-base.md:31` warns about — the wot-initial/@tag system, not
   colour, is what must carry identity.
4. States. Present in code: hover fills, press scales, selected fill +
   matched-selection flight, truncated chat titles and bot previews.
   Missing: scroll itself (D1, P0), empty wots/chats, loading skeletons,
   offline/error with retry, disabled states, focus-visible rows, overflow
   menu (D3/D6). Streaming/queued states belong to the chat header area and
   are covered in M4; the sidebar only needs the running-chat status dot
   already present.
5. Motion. `enter_in_instant()` on the search row and header pill suppresses
   their enters (D7, audit §3 — note the audit labels the mechanism a guess;
   the fix is still safe: removing the call cannot break anything else).
   Nav/chat rows use `enter_snap()` with matched-selection flights — keep,
   but ensure they play on mount/new only, not on every rebuild
   (`motion.md:56`). The "…" menu (D3) enters as a floating panel: effects
   150-200ms, no height tween. Reduced motion: crossfade only (D7).
6. Copy. "MCP Servers" (sidebar) vs "MCP" (header pill) is two names for one
   thing (D3 fixes by using one label in the menu: "MCP servers").
   "Jobs & Runs" vs product term "Jobs" — pick one in X2's consistency doc
   (`taste.md:73`). Row previews and chat titles are plain, correctly
   truncated. No banned slop words in sidebar chrome.
7. Visible flaws. Settings pushed off-screen / absent in the demo frame (D1);
   two identical "+" circles doing different jobs, plus composer's third
   (D2); header pill crowd (D3, from code — the wide demo header pill row in
   `launch.png` shows the same crowding pattern); tile rainbow (D5); if a
   builder adds a text gear glyph it will render broken at 14px (D4/OQ7).

---

## Round 2 instruction — Messages A

Keep variant A exactly: centred divider, bubble-free wot text, right user pill.
Fix bullets (8px dot gap, neutral bullet colour), fold mic/send/stop into one
trailing composer slot and show all three states, raise thinking/meta text to
13px+ in TEXT2/TEXT3, and derive the thinking verb from the run status event
with a counting elapsed timer (show a >10s specimen). Add five state frames:
empty chat, streaming, queued message with Send now/Remove, inline approval
card, send-error with Retry keeping the draft. Add reduced-motion static orbit.
Remove the teal from bullets; sender dots take each wot's own data colour.
Production header right stays empty; designer label is round-2 only.

## Round 2 instruction — Memory B

Keep hairline rows, no cards. Clamp every row to a uniform 3-line,
width-derived budget (delete the fixed 330 and the longest-only rule).
Wire Show all/Show less to a real expanded state and show one expanded row.
"Shared" loses green (TEXT2 semibold, word carries it); stars keep amber as
labelled importance data with a screen-reader label; meta text up to 13px.
Actions reveal on row hover/focus, Forget trails with 16px extra gap and
works as immediate-forget + undo toast naming the fact; rename the pair
"Make shared"/"Make private". Add skeleton, empty, no-results and error+
Retry frames. Fact @mentions and URLs stay plain body colour.

## Round 2 instruction — Settings A

Keep grouped surface blocks in one scroll; do not add a left nav in round 2.
Make every value pill a real-looking control: button role, hover step, focus
ring, icon-asset chevron, one pill shown with its menu open. Recolour switch
on-tracks to the single teal accent, show off + hover + focus specimens, add
150-200ms thumb motion. Pin Save + Revert in a footer bar: Save disabled
until dirty, plus saving/saved/error specimens (invalid tokens inline, value
kept). Format "120,000" with a unit helper; relabel "Method" to "Compaction
tier"; truncate a long model-name pill with full name on hover. Save turns
teal (X1); summaries 13px.

## Round 2 instruction — Current sidebar

Keep the current shell sections and row patterns; fix structure, not layout
taste. Middle becomes the only scrolling zone (fixed top search/New chat,
pinned bottom Settings + user row with hairline) and prove it with a 30-chat
frame. Exactly one "+" glyph in the shell: labelled "＋ New chat" pill at
top; composer loses its "+"; "New wot" is a labelled text button. Chat header
loses all four pills: wot identity + trailing "…" only, shown closed and with
the Memory/Skills/MCP servers/Persona menu open. Settings row uses a 16px
gear icon asset (no text glyph, no dot). Delete the rainbow tile row — uniform
34px wot rows in the scroll. Add empty, skeleton and daemon-error+Retry frames;
remove `enter_in_instant()` from search/header; re-shoot from production view.

---

## Build gates (P0s restated)

X1 one accent, X2 `docs/design.md` lock + no new hard-coded values, S2 ideal
switches, D1 sidebar scroll/pin, D2 one "+", D3 header overflow menu. No
production build from these winners until each P0 fix is visible in a round-2
frame. Everything else above is P1 (round 2) or P2 (build note).
