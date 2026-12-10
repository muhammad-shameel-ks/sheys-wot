# Round 3 baseline review — minute-detail scores designers must beat

Verdict: **FAIL all four parts.** Baseline, not a build gate: every part is below
the 8.5 pass bar and every part has categories below 7. These scores are the
floor round 3 must beat, category by category, not just on average.

Corrections applied over round 2 (priority over `round2-review.md`): (1) the
round-2 ruling X1 "converge on one teal accent `ACCENTS[0]`" is **cancelled**.
Colour follows each wot's own avatar colour (`ACCENTS[bot.accent]` in
`main.rs:71-79,434-435`); global chrome is neutral. Every teal spend below is
scored against that law, not against round 2. (2) Reference standard is the
user's dark settings modal / account menu / Usage page: left icon rail with a
raised neutral selection pill, grouped hairline cards, segmented controls with
a raised selected segment, outlined dropdown pills with label above field,
icon+label menu rows with hairline dividers, white (neutral) switches, bottom
avatar + raised pill action. Identity comes from components, dividers, icons,
surface steps and per-wot colour — not a saturated global accent.

Scope read: `desktop-revamp.md`, `round2-review.md`, `grok-chat.md`,
`linear-app.md`, `shey-philosophy.md`, `desktop-code-audit.md`; screenshots
`docs/review2/variant-{messages-a,memory-b,settings-a,sidebar-a}.png`; winner
branches only (`variant_messages.rs which==1`, `variant_memory.rs which==2`,
`variant_settings.rs which==1`, `variant_sidebar.rs which==1`); `main.rs`
`ACCENTS`/avatar usage; Shey `design/INDEX.md`, `psychology.md`, `taste.md`,
`brand.md`, `anti-slop.md`, `done.md`, `tokens.md`, `linear-base.md`,
`ideals.md`, `motion.md`, `states.md`.

Evidence limits: all evidence is dark, desktop-wide snaps. No light-mode,
375/768px, hover, focus or pressed frame exists for any part; state and motion
judgements come from winner code. No verdict on light mode or narrow widths is
possible. A snap cannot prove any motion claim — each part lists what the boss
must film instead.

Hard-coded hex in winner branches (grep, component literals only; token
constants in `main.rs` are tokens, not component hard-codes): Messages A —
`#f5f5f5` fill and `#111111` text in `vm_user`, `#0a0a0a` text in
`vm_sender_dot` (3 literals). Memory B — `#1a1a1a` search fill in the shared
header (1 literal; `#12251a` belongs to variant A `card_a`, excluded).
Settings A — **zero literals**, credit. Sidebar `which==1` — **zero literals**
in its used functions (`#111111` at `variant_sidebar.rs:1303` is variant B,
excluded).

## Score table

| Part | Identity | Colour | Components | Minute detail | States | Motion proof | Copy | Overall | Verdict |
|---|---|---|---|---|---|---|---|---|---|
| Messages A | 5 | 3 | 5 | 4 | 5 | 4 | 6 | **4.6** | FAIL |
| Memory B | 3 | 4 | 4 | 3 | 4 | 3 | 5 | **3.7** | FAIL |
| Settings A | 3 | 3 | 4 | 4 | 3 | 3 | 6 | **3.7** | FAIL |
| Sidebar (current-fixed) | 5 | 4 | 5 | 3 | 4 | 3 | 5 | **4.1** | FAIL |

Pass bar for round 3: overall ≥ 8.5 **and** no category below 7, per part.

---

## Messages A — centred notice

- **Identity 5/10** — the centred `↩ [initial] bob messaged you · 09:41`
  divider, reused for mara, is a real nameable signature; everything else
  (header, pill composer, orbit) could be any chat app with the logo covered.
- **Colour discipline 3/10** — `vm_sender_dot` fills shey, bob and mara
  identically with global teal `ACCENTS[0]` (`vm_accent()`), plus teal orbit,
  send, streaming caret and Retry text; per-wot colour law not applied once.
  Credit: A bullets were neutralised to `TEXT3`.
- **Components 5/10** — one-slot composer and state specimens exist, but the
  mic is drawn capsule shapes (7×12 + 11×2), send is a text `↑` glyph, the
  queued tile has no Send now/Remove controls and Retry is plain text.
- **Minute detail 4/10** — bullet dot still touches the word in the snap
  (`•Queued…`) despite `gap(8)` + `"• "`; state-strip tiles truncate at 11px
  ("Drafting the notes…", "Add stagin…"); header inset is 16px against a 24px
  transcript column.
- **States 5/10** — empty/streaming/queued/error specimens and a thinking row
  are present, but there is no paused, approval/guardian, secret or offline
  frame, and the live slot has no hover, focus or disabled treatment in code.
- **Motion proof 4/10** — code drops `enter_in_instant()` and presses at 0.97,
  but the orbit loops unconditionally with no reduced-motion path. Boss must
  film: orbit loop, enter-once on a new message, Mic→Send→Stop swap, and the
  reduced-motion static mark. None is provable from the snap.
- **Copy 6/10** — plain and specific ("Worked 14s · read the release notes…",
  "messaged you"); docked for the specimen verb hard-coded in the root
  ("Checking the three indexes · 12s") and "Show more" where the agreed verb
  family is Show relay / Show less.

Overall **4.6 — FAIL** (below 8.5; Colour 3 and Minute detail 4 below 7).

### Minute fixes — Messages A

- **M1. Sender dots (header + both dividers):** every dot is filled with the
  same teal `ACCENTS[0].0` flat circle with an initial, so shey, bob and mara
  are chromatically identical. Fix: pass each sender's `bot.accent` and fill
  with `ACCENTS[bot.accent].0`, or reuse `main.rs avatar()` blobs (18px in
  dividers, 28px in header); the name in `TEXT2` carries identity if two
  accents clash. Rule: `design/tokens.md` "Color" (colour belongs in data);
  `design/linear-base.md` "Custom parts" (activity timeline: small avatars).
- **M2. Wot reply bullets:** in the snap the dot touches the first word
  (`•Queued messages…`) and the three bullets stack at `gap(3)` against a
  `gap(6)` lead, reading as one tight block. Fix: dot in a fixed 14px-wide
  centred slot in `TEXT3`, 8px token gap slot-to-word, list gap 6px,
  lead-to-list gap 8px; delete the trailing-space hack in `"• "`. Rule:
  `design/tokens.md` "Spacing" (alignment exact, 2px off shows);
  `design/anti-slop.md` Visual (off-by-2px alignment flag).
- **M3. State strip tiles:** four tiles at `px(8) py(6)` with 11px labels and
  11px body truncate mid-word in the snap ("Add stagin…", "Drafting the
  notes…"), and the Queued tile duplicates its own label as a chip. Fix:
  take specimens out of the production frame (separate labelled frames);
  in-frame tiles get `min_w(160)`, `px(12) py(8)`, 13px caption text, and the
  queued tile shows the message plus real "Send now" / remove icon buttons.
  Rule: `design/states.md` "Empty states"/"Errors" (what + do + control);
  `design/anti-slop.md` Visual (demo data shipped flag).
- **M4. Composer slot:** live send is a 38px teal circle with a text `↑`
  glyph in `SURFACE` colour, no `hover_fill`, no focus ring, no disabled
  state (`vm_composer_a`), while specimen circles are 28px — a 10px size jump
  between specimen and live control. Fix: one 36px slot token for
  Mic/Send/Stop, neutral raised fill (`TEXT` fill, `APP_BG` glyph) for Send,
  real icon assets at 18px in one family, hover one surface step, visible
  focus ring, desaturated disabled when the draft is empty, press 0.97.
  Rule: `design/tokens.md` "State colors", "Icons" and "Contrast and
  accessibility floor" (every interactive element, every state);
  `design/ideals.md` "Android app look" Relationships (selected/filled =
  primary on a neutral palette, near white).
- **M5. Type scale jumps:** one snap uses 10, 11, 12, 12.5, 13, 13.5, 14.5
  and 15px (Today 12px `MUTED`, divider name/time 12.5px below caption,
  specimen labels 11px, queued chip 10px). Fix: lock three levels — body
  15/400 lh 1.5 for messages and relay, caption 13 `TEXT3` for Today, divider
  meta, worked-meta and all specimen text, header title 13.5/600 as the only
  other level; delete every 10/11/12/12.5px size. Rule: `design/tokens.md`
  "Type" (three levels, body never below 14, caption 13); `design/done.md`
  "Craft" (three text levels).
- **M6. Hard-coded colours:** user pill fill `#f5f5f5` / text `#111111` and
  sender-dot text `#0a0a0a` are literals duplicating tokens. Fix: pill fill
  `TEXT`, pill text `APP_BG`, dot text `APP_BG`; zero hex literals in the
  branch. Rule: `design/tokens.md` line 3 (never hardcode values in
  components); `design/done.md` "Craft" (no hardcoded values).
- **M7. Header chrome and inset:** the prototype label "A · centred notice"
  (12px `MUTED`) sits in the production header, and the header uses `px(16)`
  while the transcript column uses `px(24)`, so title and column edges do not
  align. Fix: label removed in production frames; header content inset set
  to the same 24px token as the column. Rule: `design/anti-slop.md` Visual
  (demo data shipped); `design/tokens.md` "Spacing" (16–24px edge padding,
  exact alignment).
- **M8. Thinking row:** the verb is a designer string baked into the root
  ("Checking the three indexes · 12s"), the orbit is global teal, and
  `vm_thinking_a` loops rotation+scale with no reduced-motion branch. Fix:
  verb and elapsed come from the run's status event (plain current action,
  never raw tool output), orbit colour follows the active wot's accent or
  `TEXT3`, and reduced motion shows the static 3-dot mark. Rule:
  `design/states.md` "Loading by wait time"; `design/motion.md` "Reduced
  motion" and "Custom animation"; `design/psychology.md` "The honesty line".
- **M9. Relay clamp:** mara's body is cut by a hard 132-char budget
  (`vm_bob_a_long`) and the affordance reads "Show more" at 12.5px. Fix:
  width-derived 3-line clamp at a word boundary for every relay, button
  13px `TEXT2` reading "Show relay" / "Show less", expanding in place with
  no height tween. Rule: `design/taste.md` "Consistency and craft habits"
  (one verb per action, ugly data); `design/motion.md` "Hard rules"
  (transform/opacity only).
- **M10. Error/queued tile copy:** error tile text dangles as "Send failed ·"
  with teal text "Retry" that is not a button. Fix: "Couldn't send. Draft
  kept." plus a real quiet Retry button in neutral `TEXT2`; queued tile
  drops the redundant "Queued" chip and keeps message + Send now + remove.
  Rule: `design/states.md` "Errors" (what happened, what to do, the control);
  `design/taste.md` "Consistency and craft habits" (one name per thing).

---

## Memory B — compact hairline rows

- **Identity 3/10** — hairline rows with a star meta line could be any notes
  or settings list with the logo covered; no wot avatar, no kind icon, no
  signature component is reused anywhere on the screen.
- **Colour discipline 4/10** — the least teal screen (only the Undo text is
  teal) and "Shared" green was correctly removed, but amber stars are the
  loudest colour on every row and the one teal spend (Undo) is global chrome.
- **Components 4/10** — the screen is three text lines per row: a text meta
  line, a text body, text actions. No leading kind icon, no avatar, no
  filter/segmented control; search is the only real control and the row
  buttons' `on_press` is empty.
- **Minute detail 3/10** — the forgotten row prints the same fact twice
  (muted body, then "Forgotten: 'Prefers short answers…'"); the prototype
  caption still shipped in the snap and now contradicts the code ("clamped
  on the longest item" vs uniform clamp); body is 13.5px at lh 1.38.
- **States 4/10** — collapsed, expanded and forgotten specimens, hover fill
  and press 0.97 on quiet buttons; but no loading skeleton, empty,
  no-results or error frame, actions always visible (no hover-reveal proof),
  no focus or disabled state.
- **Motion proof 3/10** — round-2 code gives `row_b` no enter transition at
  all and expand is an instant swap. Boss must film: Show all/Show less
  expand, hover reveal of row actions, skeleton-to-content, and the 8s Undo
  window. A snap proves none of these.
- **Copy 5/10** — "recalled ×4 · learned 2 days ago" and the symmetric
  Make shared / Make private pair are plain; docked for the repeated fact
  text in the forgotten row, "private unless marked Shared" (capital S
  mid-sentence), and the stale caption naming the old clamp rule.

Overall **3.7 — FAIL** (below 8.5; Identity, Components, Minute detail and
Motion proof at 3–4).

### Minute fixes — Memory B

- **B1. Forgotten row repeats the fact:** the muted body shows "Prefers short
  answers in chat; details only when asked." and the bottom line repeats it
  quoted ("Forgotten: "Prefers short answers…"", `clamp_chars(f.body, 64)`).
  Fix: forgotten row shows the fact once, muted, and the bottom line reads
  only "Forgotten" + Undo; no quoted repeat. Rule: `design/states.md`
  "Destructive actions" (prefer undo); `design/taste.md` "Consistency and
  craft habits" (compress dense repeated parts).
- **B2. Text wall — no kind icon, no wot presence:** header is the text
  string "@launch-bot · facts this wot remembers…" with no avatar, and every
  row starts with the bare word "Fact"/"Preference" — no leading icon, no
  avatar slot. Fix: header row carries `avatar(bot, 28)` in that wot's
  `ACCENTS[bot.accent]` gradient beside the name; each row gets a 16px
  leading kind icon from the one icon family in `TEXT3` (fact vs preference
  distinguishable by icon, not just word); meta and body indent to one
  shared text edge. Rule: `design/linear-base.md` "Custom parts" (grouped
  icon+label rows, activity timeline small avatars); `design/ideals.md`
  "Android app look" (rich rows: leading outline icon, title, summary).
- **B3. Row actions float mid-line:** the action cluster trails the meta text
  on the same flex line with an 8px spacer before Forget, so in the snap
  Make private → Forget → Show less sit at irregular distances starting
  ~180px in, anchored to nothing. Fix: bottom line is two clusters — meta
  left ("recalled ×N · learned …"), actions right-aligned as one cluster
  with a fixed 16px gap before Forget and Show all/less attached to the
  cluster's right edge. Rule: `design/tokens.md` "Spacing" (proximity =
  relation); `design/states.md` "Destructive actions" (destructive away
  from primary, extra spacing).
- **B4. Amber stars and tight body type:** stars render in `AMBER`
  (`#f5a623`) at 13px on every row — the loudest element on the screen —
  while the body is 13.5px with line-height 1.38. Fix: filled stars `TEXT2`,
  empty stars `TEXT3` (weight carries it, colour does not), screen-reader
  label "Importance N of 5" kept; body 14px at lh 1.5 via the `body()`
  token. Rule: `design/tokens.md` "Color" (semantic colour only for
  meaning) and "Type" (body never below 14, lh 1.4–1.6).
- **B5. Stale caption and search literal:** the snap still ships "Compact
  rows — fact text clamped on the longest item. · variant-memory-b" at
  11.5px `MUTED`, describing the deleted round-1 rule, and the search fill
  is a `#1a1a1a` literal. Fix: caption deleted in production frames; search
  fill `SURFACE2`, border `BORDER2`. Rule: `design/anti-slop.md` Visual
  (demo data shipped); `design/tokens.md` line 3 (never hardcode).
- **B6. No segmented filter for a 2–4 option choice:** kind/shared filtering
  does not exist; the screen is an undifferentiated wall. Fix: under the
  header, a full-width segmented track — All facts / Facts / Preferences /
  Shared, four equal segments, selected raised one surface step with white
  text, unselected muted — wired to real filtering in build, shown in its
  selected state in round 3. Rule: `design/ideals.md` "Android app look"
  (segmented control, selected on neutral primary); boss Usage reference
  (4-segment date range, raised selected segment, no saturated accent).
- **B7. Show all is a no-op; four states missing:** `quiet_button` presses
  do nothing (`on_press` empty), actions are always visible in the snap,
  and there is no skeleton, empty, no-results or error frame. Fix: Show
  all/less toggles real expanded state in the scene; actions reveal on row
  hover/focus (Show all stays visible when clamped); add skeleton rows
  matching meta/body/meta shape, empty ("No facts yet" + guide + button to
  a chat), no-results naming the query + Clear search, and error + Retry.
  Rule: `design/anti-slop.md` Visual (broken flows: every CTA goes somewhere
  real); `design/states.md` "Skeletons", "Empty states", "Errors".
- **B8. Teal Undo text:** the forgotten row's Undo is a bare text button in
  global teal `ACCENTS[0].0` (the screen's only teal spend, on global
  chrome). Fix: Undo as neutral raised pill (`SURFACE2` fill, `TEXT` label)
  or `TEXT` semibold text button; per-wot colour stays on the header avatar
  only. Rule: `design/tokens.md` "Color" (one accent, primary actions only —
  here neutral under the per-wot law).
- **B9. Type scale jumps:** title 24, subtitle 12.5, caption 11.5, meta 13,
  body 13.5, bottom meta 13, buttons 12.5, search 13 — seven sizes, four of
  them below the 13px caption floor. Fix: title 24/600, body 14/400 lh 1.5,
  everything else caption 13 (`TEXT3` meta, `TEXT2` weight-600 Shared/kind);
  buttons 13/500 in the same caption level. Rule: `design/tokens.md` "Type"
  (three levels, caption 13); `design/done.md` "Craft".

---

## Settings A — grouped rows, one scroll

Scored against the reference modal system (boss description): large rounded
dark modal, left icon rail with "Usage" selected as a raised pill filling the
rail width (white text/icon, others muted), right pane titled "Usage" with X
close; two side-by-side fields with small muted labels **above** outlined
pill dropdowns (value left, chevron inside right); a full-width 4-segment
date range with the selected segment raised lighter with white text; three
equal hairline stat cards (muted small label over large comma-grouped
value); a bordered chart card; a bordered table card (muted header row,
hairline, white primary + muted sublabel, right-aligned comma numerics).
Settings A round 2 has **none** of: left rail, segmented controls,
label-above-field pattern, or stat/table cards.

- **Identity 3/10** — grouped surface blocks under plain labels are iOS
  Settings / Linear with the logo covered; no rail, no signature component,
  and the flat teal switch carries no ideal rim, gradient or anatomy.
- **Colour discipline 3/10** — global teal `ACCENTS[0]` on Save, both
  on-switch tracks and the selected menu option ("High" in teal text);
  the Default wot pill carries no dot or avatar of that wot's own accent.
  Credit: zero hex literals in the file.
- **Components 4/10** — value pills gained role/hover/press but the chevron
  is a 12px text glyph `⌄`, the numeric pill has a dropdown chevron it
  should not have, switches are stubs with no press/hover/focus/motion, and
  Effort/Approval/Compaction tier (3-option choices) are dropdown menus
  instead of segmented controls.
- **Minute detail 4/10** — the open Effort menu (176px) floats in-flow
  between rows, pushing Approval mode down and leaving the summary column
  blank beside it; summaries are 12.5px against 13.5px labels; rows without
  summaries (Default wot, Summary model) are shorter than two-line rows, so
  hairlines sit at uneven distances.
- **States 3/10** — one dirty-footer specimen ("Unsaved changes" + enabled
  Save); no clean/disabled Save, no saving or saved state, no invalid-token
  error, no switch off-hover/focus specimen, no loading skeleton, and pill
  labels never truncate (a long model name overflows the pill).
- **Motion proof 3/10** — pills and Save press at 0.97 in code, but the
  switch thumb has no motion at all and the menu has no popover enter.
  Boss must film: thumb slide 150–200ms, segmented selection, menu open,
  Save dirty→saving→saved. The snap proves none of them.
- **Copy 6/10** — summaries are plain and name consequences, "120,000" is
  now comma-grouped, "Compaction tier" replaced "Method"; docked for
  "How much thinking to spend…" (vague) and menu options that are bare words
  with no consequence attached.

Overall **3.7 — FAIL** (below 8.5; Identity, Colour, States and Motion proof
at 3, Components and Minute detail at 4).

### Minute fixes — Settings A

- **S1. No modal shell, no left rail:** the screen is a bare page titled
  "Settings" with groups stacked in one scroll; against the reference it
  lacks the rail (icon+label rows, selected = raised pill filling rail
  width, white text/icon, others muted), the right-pane title and the X
  close. Fix: settings becomes the reference modal — left rail ~200px with
  icon+label entries (Basics, Learning, Guard, Compaction, Usage…),
  selected entry a raised neutral pill (`SURFACE2`/`BUBBLE_BOT` fill, `TEXT`
  label and icon), right pane with 24px title and an X icon button top
  right, content in grouped hairline cards. Rule: boss reference modal;
  `design/linear-base.md` "Structure" (three tiers, one inset panel,
  floating panels one level lighter).
- **S2. 3-option choices are dropdown menus, not segmented controls:**
  Effort (High pill + menu), Approval mode (Auto pill) and Compaction tier
  (Auto pill) all hide 3 options behind a menu. Fix: Effort = segmented
  Low / Medium / High and Approval mode = segmented Ask / Auto / Yolo,
  each a full-width equal-segment track with the selected segment raised
  one surface step, white text, unselected muted (Usage date-range
  pattern); menus reserved for the long model list only. Rule:
  `design/ideals.md` "Android app look" (segmented control; selected
  segment = primary on neutral palette); boss Usage reference.
- **S3. No label-above-field pattern:** Default model, Summary model and
  Default wot are left-label rows with a right pill; the reference puts a
  small muted label above an outlined pill dropdown (value left, chevron
  inside right), two fields side by side. Fix: Default wot and Default
  model become two side-by-side fields, label above at 13px `TEXT3`, pill
  h36, 1px `BORDER2` outline, value `TEXT` left at `px(12)`, chevron icon
  right; the consequence sentence moves below the field as the summary.
  Rule: boss Usage reference (Bot/Model fields); `design/tokens.md`
  "Spacing" (proximity = relation).
- **S4. Numeric pill has the wrong affordance:** "Max run tokens" renders
  `120,000` in the same `value_pill` as dropdowns, complete with a chevron
  implying a menu, and cannot be typed in. Fix: an outlined text field (no
  chevron), value left-aligned comma-grouped at 14px `TEXT`, label above,
  helper "Stop a run after this many tokens" below at 13px `TEXT3`, with an
  inline invalid specimen ("Tokens must be a whole number", value kept).
  Rule: `design/tokens.md` "Icons" (icons only where they add meaning);
  `design/states.md` "Errors" (inline validation, keep what they typed);
  `design/anti-slop.md` Copy (vague labels: say what and which unit).
- **S5. Open menu floats in flow:** the Effort menu is a column child
  between the Effort and Approval rows (`effort_row_with_menu_a`), so
  opening it pushes the page down and strands blank space in the summary
  column; selected option is teal text only, no raised row or check. Fix:
  any remaining dropdown (model list) is a floating popover anchored 4px
  under its pill, width = max(pill width, 200px), hairline border, one
  shadow recipe, selected row raised `SURFACE2` with a check icon and
  `TEXT` label, unselected `TEXT2`; never in-flow. Rule:
  `design/linear-base.md` "Structure" (floating panels one level lighter,
  radius ~16, hairline); `design/motion.md` "Timing budgets" (popover
  effects 150–200ms).
- **S6. Switch thumb contrast and anatomy:** hues are now right in shape
  (teal on-track, grey off-track) but the thumb is flat `TEXT` (#f7f7f7)
  20px — on the teal track it merges almost invisibly in the snap
  (~1.5:1), and on the `MUTED` off-track it is ~3:1, both under the ideal's
  ~5:1; `switch_stub` has no press, hover, focus or motion. Fix under the
  neutral law: on-track `TEXT` (near-white) with `APP_BG` thumb, off-track
  `BORDER3` with `TEXT` thumb and a 1px rim/shadow so the thumb edge reads
  in both states; thumb 20px in a 46×26 track at `px(3)`, sliding
  150–200ms, hover step and focus ring, desaturated disabled. Rule:
  `design/ideals.md` "Switch" Relationships (thumb/track ≈5:1 both states,
  thumb never one flat white — structure kept, colour moved to neutral);
  `design/motion.md` "Timing budgets" (small state 150–200ms).
- **S7. Save is global teal; Revert has no hit area:** Save fills
  `ACCENTS[0].0` teal with dark text, Revert is `TEXT3` text at `px(10)`
  inside an h36 shell against Save's `px(20)`. Fix: Save = neutral raised
  white pill (`TEXT` fill, `APP_BG` 13.5/600 label, h36 `px(20)` radius
  18); Revert = outlined pill, same h36, `BORDER2`, `TEXT2` label,
  `px(16)`; clean state Save disabled (`SURFACE2`/`TEXT3`), saving = fixed
  width + spinner + "Saving…", saved = inline check + "Saved". Rule:
  `design/ideals.md` "Android app look" Relationships (one filled action
  per screen, primary on neutral palette near white); `design/states.md`
  "Loading by wait time" (button loading keeps size, blocks double submit)
  and "Success".
- **S8. Type jumps and uneven row rhythm:** summaries render at 12.5px
  (`wrap()`), labels 13.5/600, pill values 12.5/500, chevron glyph 12px,
  group labels 13/600 — and Default wot / Summary model rows have no
  summary, so hairlines land at different heights down the block. Fix:
  summaries 13px `TEXT3`, pill values 13.5px, every row gets a one-line
  summary (e.g. Default wot: "New chats open with this wot") so rows share
  one height rhythm (`py(10)`), group label 13/600 `TEXT2` at a fixed 6px
  above its block. Rule: `design/tokens.md` "Type" (caption 13, three
  levels); `design/linear-base.md` "Structure" (13–14px, grey does
  hierarchy).
- **S9. Chevron is a text glyph; pill labels never truncate:** the trailing
  affordance is `"\u{2304}"` at 12px, sitting low and small in every pill,
  and `value_pill` labels have no `max_w`/truncate, so a long model name
  overflows its pill. Fix: chevron-down as a real icon asset, 16px, `TEXT3`,
  vertically centred with an 8px gap from the value; pill `max_w(280)` with
  the label truncating (full name on open/hover). Rule:
  `design/tokens.md` "Icons" (one real icon family, never glyphs);
  `design/taste.md` "Consistency and craft habits" (truncate ugly data).
- **S10. Numbers have no stat/table anatomy:** the only number on the
  screen is the tokens pill; against the reference, numbers elsewhere
  (a Usage pane) use three equal hairline stat cards (muted 13px label
  over a large comma-grouped value) and a table card (muted header row,
  hairline, white primary + muted sublabel per row, numerics right-aligned
  comma-grouped). Fix: do not fake stats in Basics — Max run tokens stays
  the S4 field; reserve the stat-card and table-card anatomy for a Usage
  rail pane built to that pattern when it lands. Rule: boss Usage reference
  (stat cards, table card); `design/tokens.md` "Type" (one number locale,
  every number formatted from it).

---

## Sidebar — current, fixed (which==1)

- **Identity 5/10** — per-wot blob avatars (gradient, shape, eyes) and
  `@tag` chat rows are genuinely this product and reused; but the 72px
  tile row and teal New chat pill could be any bot chat app with the logo
  covered, and the chat header carries no avatar at all.
- **Colour discipline 4/10** — bot blobs correctly use each bot's own
  `ACCENTS[bot.accent]`, yet one bot's accent is silently remapped
  (index 3 blue → 5 orange in `blob_avatar_fixed`), and the New chat pill
  spends cancelled global teal `ACCENTS[0]` as the loudest element in the
  shell.
- **Components 5/10** — the three-zone structure (fixed top, scrolling
  middle, pinned bottom) and the closed/open header are real components,
  but every nav row leads with a 7px dot instead of an icon, the overflow
  menu is text-only rows with no icons or hairlines (against the account
  menu reference), and search is a `⌕` text glyph in a circle.
- **Minute detail 3/10** — the snap itself fails the pin proof: the second
  chat row is half-height and severed by the footer hairline above
  Settings; top chrome wastes 40px (`pt(14)` + 26px traffic spacer) before
  the pill; section margins step 10/12/14/16px between groups.
- **States 4/10** — structure for long lists exists in code, but there is
  no empty, skeleton or offline frame: daemon-down is an 11px `MUTED`
  subtitle under the user name with no Retry, and delete is a 10px `✕`
  text glyph with no hit target on the selected row only.
- **Motion proof 3/10** — press scales vary by element (0.96/0.97/0.98/0.99)
  with no single token, and whether the scroll clips and fades cleanly at
  the footer boundary is exactly what the snap cannot show. Boss must
  film: scrolling a 30-chat list against the pinned footer, overflow menu
  open/close, search toggle, selection flight, reduced motion.
- **Copy 5/10** — "New chat"/"New wot" are plain and distinct, but the same
  destination is named "MCP Servers" in the nav and "MCP servers" in the
  overflow menu, nav says "Jobs & Runs" against the product word "Jobs",
  and the connection line is jargon ("Demo · wotd not reachable yet") with
  no action attached.

Overall **4.1 — FAIL** (below 8.5; Minute detail and Motion proof at 3).

### Minute fixes — Sidebar (current-fixed)

- **SB1. Footer overlap — cut row shows through:** in the snap the second
  chat row ("Refactor the side… @design-bot") renders at half height,
  struck through by the footer hairline above Settings; the scroll fade
  (16px) plus `pb(8)` on the middle does not clip at the boundary. Fix:
  the scrolling middle clips hard at its box edge (shrink + `min-height:0`
  semantics), inner bottom padding 16px, fade only inside the scroll area,
  footer hairline with `pt(8) pb(6)` belonging to the pinned block; prove
  with a 30-chat frame where no row is ever half-visible. Rule:
  `design/anti-slop.md` Visual (content clipped/touching edges flag);
  `design/tokens.md` "Spacing" (exact alignment).
- **SB2. Top chrome spacing:** `pt(14)` plus a 26px traffic-light spacer
  pushes the New chat pill 40px down the sidebar, leaving a void above it
  in the snap, and the search circle's `⌕` glyph sits small and low inside
  its 36px circle. Fix: `pt(12)`, spacer 20px, top row h36 with an 8px gap
  between pill and search, search as a real icon asset at 18px centred in
  the circle (`TEXT2` on `SURFACE2`, `BORDER2` hairline). Rule:
  `design/tokens.md` "Spacing" and "Icons" (one family, exact alignment).
- **SB3. New chat pill spends global teal:** fill `ACCENTS[0].0` with a
  text `+` glyph at 16px and "New chat" at `ml(7)` — the cancelled accent,
  and the glyph/label gap is eyeballed, not tokenised. Fix: neutral raised
  pill (`TEXT` fill, `APP_BG` label — the reference's raised pill action),
  plus icon asset 16px with an 8px gap to the 13.5/600 label, h36,
  radius 18, press 0.97. Rule: boss correction 1 (per-wot colour, neutral
  chrome); `design/tokens.md` "Icons"; `design/ideals.md` "Android app
  look" Relationships (filled action on neutral palette).
- **SB4. 72px tile row and accent remap:** the first three bots render as
  72px-tall tiles with 44px blobs, dominating the sidebar height, and
  `blob_avatar_fixed` remaps accent index 3 (blue) to 5 (orange), so a
  blue wot wears another wot's colour. Fix: delete the tile row; every wot
  is a uniform row (h44, avatar 28px, name + one-line preview + status
  dot) inside the scrolling Wots section, using `ACCENTS[bot.accent]`
  exactly as stored, no remap. Rule: `design/tokens.md` "Color" (colour
  belongs in data — the bot's own accent is the data); `design/anti-slop.md`
  Visual (every icon a different bright colour flag).
- **SB5. Nav rows lead with dots, not icons:** Memory, Skills, MCP Servers,
  Jobs & Runs, Secrets and the pinned Settings row all lead with the same
  7px dot (`fixed_nav_row`), including Settings — against the reference
  rail's icon+label rows. Fix: 16px leading icon assets from the one chosen
  family (`TEXT3` at rest, `TEXT` when active or selected), selected row a
  raised `SURFACE2` pill filling the row width at radius 10, Settings row
  gets a gear icon asset (never a text glyph, never a dot). Rule:
  `design/linear-base.md` "Custom parts" (grouped sidebar: icon+label
  rows); `design/tokens.md` "Icons".
- **SB6. Overflow menu is text-only:** `menu_item` rows are bare labels at
  `px(10)` h32 with no icons and no dividers; in the snap the menu reads as
  a plain text list (Memory / Skills / MCP servers / Persona). Fix:
  account-menu anatomy — w220 card, `py(6)`, each row 16px icon + label
  (13px `TEXT2`, `TEXT` on hover/focus), hairline dividers between items,
  hover raised `SURFACE2`, anchored 8px under the `…` button, right-aligned,
  one shadow recipe. Rule: boss reference (account menu: icon+label rows,
  hairline dividers); `design/linear-base.md` "Structure" (floating panel
  one level lighter, radius ~16, hairline).
- **SB7. Section label spacing jumps:** section margins step `mt` 10/12/14/
  16px with `mb(2)` and labels at 11px `MUTED` indented `ml(10)`, while the
  Wots header is a bespoke row at `ml(6)` — in the snap "Wots" and "Chats"
  do not share an inset. Fix: one section style everywhere — 13px/600
  `TEXT3`, `mt(16) mb(6)`, same text inset as the rows below it (icon edge
  alignment), tiny caret 12px only if the section collapses. Rule:
  `design/tokens.md` "Type" (caption 13 floor) and "Spacing" (one spacing
  scale, exact alignment).
- **SB8. User footer buries the offline state:** the user row shows avatar
  32px, name 13.5px and an 11px `MUTED` connection subtitle ("Demo · wotd
  not reachable yet" in the snap) with no recovery action. Fix: connected
  state is a quiet status dot + "Connected" at 13px `TEXT3`; daemon-down
  becomes a calm banner pinned above the footer hairline — "Daemon not
  reachable" + a Retry text button — and the footer row gains the
  reference's trailing raised action (chevron/menu icon button, 28px,
  `SURFACE2`) beside the avatar+name. Rule: `design/states.md` "Offline"
  (calm persistent banner, no blocking modal); boss reference (bottom
  avatar + raised pill action).
- **SB9. Chat row tag, delete and status dots:** chat tags render at 11.5px
  `TEXT3`, the selected row's delete is a 10px `✕` text glyph at `ml(6)`
  with no button role or hit area, and 8px status dots (`TEXT2`/`BORDER3`)
  mean nothing labelled. Fix: tag 13px `TEXT3`; delete becomes a 24px
  icon-button, hover/focus-revealed, destructive only with confirm-or-undo;
  running dot takes that wot's accent (status is data) with a screen-reader
  label, idle dot stays `BORDER3`. Rule: `design/tokens.md` "Type" and
  "Color"; `design/states.md` "Destructive actions" (prefer undo).
- **SB10. Chat header in the snap has no wot avatar and is duplicated:**
  the header is an 8px dot + "Launch Bot" + 11.5px `MUTED` subline with a
  text `…` glyph button, and the snap stacks a second identical header in
  the open-menu strip below, reading as one broken screen. Fix: header
  leads with `avatar(bot, 28)` in the wot's own accent gradient, name
  14/600, subline 13px `TEXT3` ("Running · @launch-bot"), overflow as a
  real ellipsis icon asset in a 32px button with hover/focus; closed and
  open-menu states ship as separate labelled frames. Rule:
  `design/linear-base.md` "Custom parts" (activity timeline: small
  avatars, bold names, relative times); `design/anti-slop.md` Visual
  (demo data shipped flag).

---

## Round 3 instructions (follow blind)

### Messages A

Keep the centred `↩ avatar name messaged you · time` divider as the signature, but render every sender — header, bob, mara — with that wot's real avatar in its own `ACCENTS[bot.accent]` colour, never flat teal. Global chrome is neutral: the composer send slot is a raised white circle with a dark arrow glyph, mic and stop are real icon assets in the same 36px slot, and bullets, orbit and Retry carry no saturated colour. Lock three type levels only (body 15, caption 13, header title 13.5) and give bullets a fixed dot slot with an 8px gap so dot-to-word spacing is exact. Show relay clamps every relay to a measured 3 lines with a 13px "Show relay / Show less" button. Take the specimen strip out of the production frame: ship separate frames for empty, streaming (partial answer in the transcript), queued (message + Send now + remove), approval/guardian, paused, and send-error with draft kept, each control with hover, focus, pressed and disabled states. The thinking verb and elapsed seconds come from the run status event, the orbit follows the active wot's accent, and under reduced motion it is a static mark.

### Memory B

Keep borderless hairline rows, but kill the text wall: the header leads with the wot's avatar in its own accent beside its name, and every row leads with a 16px kind icon from one family, with meta and body sharing one text edge. Add a segmented filter under the header (All facts / Facts / Preferences / Shared, equal segments, selected raised neutral with white text) and respect the reference pattern of label-above-control for the search field. "Shared" stays a word in semibold `TEXT2`, stars become `TEXT2`/`TEXT3` by weight only with their screen-reader label, and Undo is a neutral pill — no teal, no amber anywhere except the wot's own avatar. Body text is 14px at lh 1.5, meta and actions are 13px, and the bottom line is two clusters: recalled/learned left, Make shared/private + Forget + Show all/less right-aligned with a fixed 16px gap before Forget. The forgotten row prints the fact once with a single "Forgotten · Undo" line. Ship skeleton, empty, no-results and error+Retry frames, and film hover-reveal actions and the Show all expand.

### Settings A

Rebuild as the reference modal: a left rail of icon+label rows with the selected entry as a raised neutral pill filling the rail width (white icon and text, others muted), a right pane with title and X close, and content in grouped hairline cards — no saturated colour anywhere, switches neutral white. Choices of 2–4 options are segmented controls, never dropdown menus: Effort Low/Medium/High and Approval mode Ask/Auto/Yolo are equal-segment tracks with the selected segment raised lighter and white. Model and wot pickers are label-above-field outlined pills (small muted label above, value left, real chevron icon right), two fields side by side, with consequence summaries below at 13px. Max run tokens is a typed text field with no chevron, comma-grouped value, helper below and an inline invalid state. Save lives in a pinned footer as a neutral raised white pill with an outlined Revert beside it, disabled when clean, fixed-width while saving, check when saved. Reserve stat-card and table-card anatomy (muted label over large comma value; muted header row, hairline, right-aligned numerics) for a Usage pane in the rail — do not fake it in Basics.

### Sidebar (current-fixed)

Keep the three-zone shell and prove it: fixed top, the only scrolling middle, pinned bottom with hairline, and a 30-chat frame where no row is ever half-clipped at the footer boundary. The New chat pill is the reference's raised neutral pill (white fill, dark label, real plus icon at an 8px gap) — global teal is cancelled — and every wot row uses that bot's exact `ACCENTS[bot.accent]` blob avatar at uniform height with no tile row and no accent remapping. Nav rows become icon+label rows from one icon family (16px, muted at rest, white when selected on a raised pill), including a real gear icon for Settings; section labels share one 13px style, one inset and one margin rhythm. The header overflow menu is the account-menu pattern: icon+label rows, hairline dividers, raised hover rows, anchored under the ellipsis button. The footer keeps avatar + name + trailing raised icon button, with daemon-down as a calm "Daemon not reachable · Retry" banner above it instead of a muted subtitle. Film the long-list scroll, menu open/close, search toggle and reduced motion before calling it done.
