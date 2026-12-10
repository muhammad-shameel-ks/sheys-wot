# Built review — winners ported to real code (Messages / Memory / Settings / Sidebar)

Verdict: **FAIL all four parts as built** — Messages 7.3, Memory 6.6,
Settings 8.0, Sidebar 7.9 against the locked bar (≥8.5 overall, no category
below 7). None is a redesign failure: the locked winners are recognisably
ported (centred relay, hairline Memory rows, Settings rail + pinned save
bar, pinned sidebar footer) and several build debts genuinely closed in code
(composer slot derivation, S23 tokens field, S26b switch token promotion,
`tx.animated()` poll rescue, fps30 loops, 13px Library labels, MCP-everywhere).
But the built frames regress against the locked variants in named, fixable
places: assistant replies shipped as generic grey bubbles with no sender
cluster (the exact shape Messages A replaced), Memory's core-notes cards
bury the facts and one "Shared" pill is green, Settings repeats its title,
and the sidebar daemon banner truncates at production width. Scores are
judged on built evidence (screenshots + code + live log), not variant
promises; no score was raised to reach the bar.

| Part | Variant | Built | Δ | Categories <7 | Verdict |
|---|---|---|---|---|---|
| Messages A | 8.7 PASS locked | **7.3** (51/70) | −1.4 | none | FAIL |
| Memory B | 8.0 | **6.6** (46/70) | −1.4 | Colour, Minute, Copy | FAIL |
| Settings A | 8.1 | **8.0** (56/70) | −0.1 | none | FAIL (closest) |
| Sidebar | 8.6 PASS locked | **7.9** (55/70) | −0.7 | none | FAIL |

Scope read (only these): `docs/design.md`; `docs/tasks/desktop-revamp.md`
(brief + build debts); `round7-review.md` (B17b/B12/B20, S23/S25/S26b);
`round8-review.md` (Sidebar lock, SB26b); `round6-review.md` (Messages lock,
M13/M16); `docs/research/identity-system.md`; `docs/research/animation-audit.md`;
screenshots `docs/built/{launch,thinking,settings,memory}.png`; live log
`docs/built/live-test.log`; `apps/desktop/src/main.rs` chat/relay/composer/
header/sidebar/empty/poll sections by grep + targeted reads; `library.rs`
Memory page; `settings_page.rs` structure + tokens field; Shey `design/INDEX.md`
then `psychology.md`, `taste.md`, `brand.md`, `anti-slop.md`, `done.md`,
`tokens.md`, `linear-base.md`, `ideals.md`, `motion.md`, `states.md`.
No other files read. No edits made (this file only).

Evidence limits (bound every score): all four screenshots are dark-only at
wide desktop size — no light-mode frame and no 200%-text frame exists for any
part, so Colour stays capped at 8 exactly as in rounds 6–8. No hover/focus
frame exists; focus/hover judged on code (builders' own comments admit where
the kit exposes no signal). Motion films are the boss's (thinking + launch,
58/60 animating frames each, not files) plus code-token audit. Live evidence:
`live-test.log` shows connect + memory/skills/mcp/jobs/runs/secrets replies
with zero tap errors on Library cells and the Settings row (boss summary);
no live chat turn is in the log, so transcript paths are judged on code +
demo-scene frames. Cover-the-logo: passes on Sidebar (roster blobs + hero),
partially on Messages (header blob + relay divider + orbit, but transcript
bubbles are generic), partially on Memory/Settings (header/Default-wot blob
only — the structural Identity 7 cap from rounds 6–7, unchanged). Re-colour
test (`design/brand.md`): only blobs, floating hero and the relay divider
resist a library recolour; the rest is library-shaped and scored as such.

## Boss eyeball notes — verified / refuted

- **Assistant messages as dark grey left bubbles: verified, deviation.**
  `Item::Assistant` renders `BUBBLE_BOT` fill, radius 18, px16/py12,
  max_w 640, with no face, no name, no run meta (`main.rs:2871-2914`). This
  is not an acceptable Grok-style variant: Grok Bot tints with the bot's own
  colour and carries the face; a neutral grey bubble opposite a white user
  bubble is the generic two-bubble pattern Messages A was locked to replace.
  Rule: `docs/design.md` §3 "Wot reply run vs user pill" (bubble-free,
  face+name once per run); identity Signature C (three authorships, three
  shapes).
- **Empty black below Wots in launch demo: refuted as a layout bug,
  confirmed as an evidence gap.** Chats live in the same scrolling middle
  (`main.rs:3857-3942`, `min_h(0)` scroller at :3943-3955) and the footer is
  pinned after it — geometry is correct in code. The demo seed simply has no
  chat-kind sessions, so the Chats section is absent and the scroller shows
  bare surface. No built frame proves the row-boundary clip, and a first-run
  user with zero chats gets a void with no guidance (see Sidebar fix 3).
- **Settings duplicate title: verified.** Shell header renders the page
  title at 14px (`main.rs:4137-4141`) above the rail, and the pane renders
  its own 24px "Settings" + close (`settings_page.rs:1908-1956`). Both are
  visible in `settings.png` stacked. Same duplication on Memory
  (`memory.png`: small "Memory" over the 24px pane title).
- **Save/Revert grey when clean: correct state, wrong mechanism.** The
  clean look matches the lock (quiet Revert, Save disabled until dirty,
  one fixed 104px slot, `settings_page.rs:1755-1800`), but both controls
  keep their `on_press` handlers unconditionally (:1786, :1872) — they are
  dimmed, not disabled. Rule: `design/tokens.md` disabled states;
  `docs/design.md` §3 pinned footer save bar.
- **Memory core notes push facts below the fold: verified.** Core-notes
  cards render before the segmented filter and list
  (`library.rs:1684-1825` before :1829), each with a 120px editor + Save
  row. In `memory.png` at 800px tall the filter track is visible but no
  fact row is legible. Rule: `design/taste.md` one subject per screen;
  `docs/design.md` §3 Memory rows (header → rows).
- **Composer Stop slot in launch (running): verified correct.**
  `slot_state` derives running → Stop ahead of draft → Send → Mic
  (`main.rs:1780-1788`, :4527-4534); the screenshot shows the Stop square
  in the 36px slot while running with an empty draft.
- **Header `…` only, no pills: verified.** Only the overflow button is
  permanent (`main.rs:4170-4195`); the conditional Resume pill appears
  only while paused, which the lock's transient-stop allowance covers.
- **Library icon-row labels 13px: verified.** `body(13.0, 500.0)` in h52
  cells (`main.rs:3558-3586`), readable in all screenshots; live taps on
  all five cells hit with replies in `live-test.log`.

## Open questions — answered one line each

- **OQ1 (daemon banner text-only, auto-retrying, no manual reconnect):**
  Must-fix [P1][build-fix] — a text-only banner may stay as copy, but ship
  needs a working Retry wired to client re-dial; a dead button would be
  worse, and the current text truncates anyway. Rule: `design/states.md`
  Errors (what + do + control) + Offline; `docs/design.md` §3 daemon banner.
- **OQ2 (relay omits ↩ glyph and time, avatar-only mark):** Accept —
  the 18px face + name is a stronger mark than the ↩ text glyph (glyph
  icons are banned), and the missing time is a protocol debt (no timestamp
  in events, `main.rs:2920-2921`), not a design fail; do not fake a time.
  Rule: `design/anti-slop.md` Visual (no glyph icons); identity Signature C.
- **OQ3 (chat-row delete on selected row only, no Undo):** Must-fix before
  ship [P1] — instant irreversible `delete_chat` with neither confirm nor
  undo breaks the destructive-action rule; minimum ship fix is a confirm
  step [build-fix], proper Undo is protocol debt. Rule: `design/states.md`
  Destructive actions; `docs/design.md` §3 sidebar (delete reveals, always
  offers Undo).
- **OQ4 (header Share dropped, overflow menu has Memory first):** Accept
  as debt — dropping Share is correct (no handler exists; a dead Share
  button is banned slop) and Memory-first matches the locked menu order
  (Memory/Skills/MCP/Persona, `main.rs:3636-3642`); Share returns only with
  a real handler. Rule: `design/anti-slop.md` dead controls; `docs/design.md`
  §3 chat header.
- **OQ5 (Memory Undo re-sends `remember_memory`, no restore op):** Block
  ship for Memory [P0] — the code admits the next list reply drops the row
  again (`library.rs:1207-1214`) while status claims "Restored #id"
  (:1226); a false success is worse than no Undo. Fix by deferring the
  forget op behind the undo window [build-fix] or adding a restore op
  [debt]; until then remove the Undo claim. Rule: `design/psychology.md`
  honesty line; `design/states.md` Success + Destructive (undo).

---

## Messages A — centred notice (built)

Page structure (`launch.png` / `thinking.png`, `main.rs` message_view):
header 56px [blob 28] Launch Bot / Running · @launch-bot + `…` → centred
date words → assistant replies as left grey bubbles (no face/name/meta) →
user replies as right white pills → demo approval card → thinking row
(teal orbit + "Exploring") → queue/error rows in code → composer pill
(field + 36px slot; Stop while running). Relay path in code (not in demo
frames): centred hairline — avatar 18 + name + "messaged you" — hairline,
body below left clamped with Show relay/less (`main.rs:2916-3053`).
Empty state in code: centred 56px floating bot + shadow + name + guide
(:2617-2669), replacing the scroller when the transcript is empty.

Credited as built: M13 derivation **fixed** (slot from real draft/running,
:4527-4534, Stop proven in frame); relay fingerprint ported (hairlines,
own-avatar face, brightest name, muted rest, clamped body + toggle that
works in place); thinking verb at least derived from live state
(streaming → "Writing", running tool → "Running {tool}", :4349-4359);
`tx.animated()` rescue on every drained poll fold (:1601-1606) and
fps30 pacing on orbit rotation/core, streaming caret and tool spin
(:2688, :2710, :2906, :3070) — boss films 58/60 animating frames in both
launch and thinking scenes corroborate. Still open from the lock: M13
focus ring (no `focused` handling anywhere in `main.rs` — the composer
field and slot get no ring), M16 elapsed time (no elapsed is formatted
anywhere; the fallback verb "Exploring" is baked), M25b finished meta
(no "Worked …" line exists in code or frames).

| Category | Variant | Built | Δ |
|---|---|---|---|
| Identity | 9 | 7 | −2 |
| Colour discipline | 8 | 7 | −1 |
| Components | 9 | 7 | −2 |
| Minute detail | 8 | 7 | −1 |
| States | 9 | 8 | −1 |
| Motion proof | 9 | 8 | −1 |
| Copy | 9 | 7 | −2 |

**Overall 7.3 — FAIL** (51/70; bar 60/70, floor met). Identity drops
because the transcript itself no longer identifies the speaker: cover the
header and the grey/white bubble pair could be any chat product — the
relay divider and header blob keep it at 7, not below. Colour drops on
plain-mention blue: `rich_text` colours `@mentions` with `MENTION #5aa9ff`
(`main.rs:61`, :1948-1959), visible on "@Social" in `launch.png` — the
lock demotes plain mentions to body colour, and the Memory port already
shows the correct pattern (`library.rs:709-713` comment). Components drops
on the assistant bubble + missing sender cluster + missing finished meta.
Copy drops on the baked "Exploring" fallback (may be false while writing),
the absent time on relays and the absent "Worked" meta. States/Motion
hold at 8 on real derivation + filmed loops, capped by the missing focus
ring, elapsed time and any Reduce-Motion-on proof.

**Motion inventory — Messages (built):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Thinking orbit + core | rotation 1.4s + scale pulse, both `.fps(30)` (:2688, :2710) | Filmed 58/60 (thinking) |
| Streaming caret | opacity loop `.fps(30)` (:2906) | Paced; code only |
| Tool spin | rotation 0.9s `.fps(30)` (:3070) | Paced; code only |
| Message/relay enter | `enter_rise` + `enter_in_instant`, stagger (:2887-2889, :2969-2971) + poll `tx.animated()` rescue (:1606) | Live-mount fix shipped; film is first-frame demo |
| Composer slot morph | keyed by state, MORPH scale/opacity (:4549-4555) | Derived from real state; Stop framed |
| Empty hero float | ±4px sequence 2.4s + shadow scale `.fps(30)` (:2639-2649) | Code only; no frame |
| Reduce Motion | Rune classes asserted in settings; no chat RM-on crop/film in evidence | [debt] unproven |

Motion proof **8/10**: every inventoried loop is paced and the P0
live-mount rescue is in code, corroborated by boss films; capped because
no RM-on/static proof and no elapsed-time text exists in the built evidence.

### Remaining fixes — Messages

1. **M-B1 [P0][build-fix]** Bubble-free wot reply run: remove the
   `BUBBLE_BOT` bubble from `Item::Assistant`; render face 20px + name
   once per run, lead 15px / body 14px lh1.5, tool rows as timeline rows,
   finished meta ("Worked 14 s · …") from the real run event. Rule:
   `docs/design.md` §3 Wot reply run; identity Signature C.
2. **M-B2 [P0][build-fix]** Plain mentions in body colour in chat paths:
   `rich_text`/markdown mention spans inherit the body colour (as
   `mem_wrap_text` already does). Rule: `docs/design.md` §1 (mentions stay
   body colour); identity §1.5.4; §5.2 three text levels.
3. **M-B3 [P1][build-fix]** Thinking elapsed + honest verb: stamp run
   start on the running transition, format "Verb · Ns" from it, and drop
   the baked "Exploring" fallback or replace it with an honest "Working ·
   Ns". Rule: M16; `design/psychology.md` honesty line; `docs/design.md`
   §3 thinking row.
4. **M-B4 [P1][build-fix]** Composer focus ring + Send colour: neutral
   TEXT ring offset 2px on field and 36px slot (the `TextEdit.focused`
   pattern already used in Settings fields), and Send in the chat wot's
   light colour with near-black label inside its chat (neutral outside).
   Rule: M13; `design/tokens.md` visible focus; `docs/design.md` §3
   composer + Signature B.
5. **M-B5 [P2][build-fix]** Sub-13px sweep on chat paths (queue 12.5,
   error note 11.5, tool labels 11.5/12.5, paused 12.5, draft chips 12.5)
   to ≥13px, and replace the 10px heart-glyph reaction with a drawn icon
   or remove it. Rule: identity §5.2 (no reading text below 13px);
   `design/anti-slop.md` emoji/glyph icons.
6. **M-B6 [P2][debt]** Mic slot is a labelled no-op ("Voice input (soon)",
   no press handler, `main.rs:4568-4571`): honest label mitigates, but
   ship either wires voice or renders it a non-interactive disabled state.
   Rule: `design/anti-slop.md` dead controls.
7. **M-B7 [P2][debt]** Relay time + measured clamps: event timestamps
   belong to the protocol; relay/memory clamps remain char-budget
   stand-ins (204 / 291) until the kit exposes measured width. Rule:
   identity Signature C (time muted); `design/done.md` Craft (all widths).

---

## Memory B — compact hairline rows (built)

Page structure (`memory.png`, `library.rs memory_view`): shell title
"Memory" (main header) → pane header [owner blob 28] "Memory" 24px /
"Launch Bot · private unless marked shared" + search pill + Dream now →
status line + stats line → "Core notes" label → USER.md card (green
"Shared" pill, byte count, 120px editor, Save) → MEMORY.md card (same,
no pill) → segmented filter (All facts selected) → fact rows below the
fold. Fact row anatomy in code is the winner's: kind chip · stars · #id ·
Shared word · #tags, body 14px clamped, footer recalled/learned left +
actions right (`library.rs:1071-1344`).

Credited as built: live data path works (memory reply in live log, taps
hit); fact-row meta order, neutral kind chip, word-form "Shared" in the
row meta (:1131-1137), Show all/less + Undo pinned, skeleton/empty/error/
no-results branches all present in code (:1837-1903); mentions in fact
text stay body colour. Not credited: B17b measured clamp (still the
291-char budget stand-in, honestly commented :685-695 — correct honesty,
still debt), B12 true hover/focus reveal (press-toggle stand-in retained,
:918-923), B20 search ring (admitted unwired, :1546-1549). Regressions vs
the variant frame: core-notes cards inserted above the facts, green
Shared pill, and three sub-13px text sizes on this page (status 12.5
:1665, stats 12.0 :1678, byte counts 11.5 :1730), plus hard-coded hex
(`#101010` editor fill :1761, `#12251a` shared-tag bg :1723).

| Category | Variant | Built | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 6 | −2 |
| Components | 9 | 7 | −2 |
| Minute detail | 8 | 6 | −2 |
| States | 8 | 7 | −1 |
| Motion proof | 8 | 7 | −1 |
| Copy | 8 | 6 | −2 |

**Overall 6.6 — FAIL** (46/70; bar 60/70; Colour/Minute/Copy below the
7 floor). Identity 7 is the structural cap (header blob + floating hero
only) and is unchanged. Colour falls below floor on the explicit banned
item: core-note "Shared" as a green pill (`GREEN_OK` on `#12251a`,
:1719-1724, photographed in `memory.png`) — the lock says Shared is a
word in semibold body text, never green, and the fact rows in the same
file already do it correctly. Minute falls below floor on the sub-13px
sizes + new hex + facts pushed below the fold. Copy falls below floor on
the false "Restored #id." success (OQ5). Components falls on the card
wall preceding the list: the screen's one question is the facts, and at
800px tall none is legible in the built frame. States/Motion hold at 7:
branches exist in code, but the search ring, hover reveal and Undo are
all admitted non-shipped, and no built Memory film is in evidence.

**Motion inventory — Memory (built):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Row enter stagger | `enter_snap` + delay idx*0.03, REFLOW (:1338-1341) | Code only; no built film |
| Filter selection | matched-pill segmented (`memory_segmented`) | Code only |
| Show all/less | REFLOW row height (:1338) | Code pass |
| Reveal share/Forget | press toggle only; actions render conditionally (:1241-1302) | Not hover SNAP opacity [B12] |
| Skeleton pulse | real-shape rows (`memory_skeleton_rows`) | Code only |
| Empty bot float | centred hero group (`memory_empty_state`) | Code only; no frame |
| Search focus | none (admitted :1546-1549) | [B20 debt] |

Motion proof **7/10**: tokens present and honest, but the built page has
no film evidence and its signature interaction (reveal) is a press
stand-in, not the locked hover/focus motion.

### Remaining fixes — Memory

1. **B-B1 [P0][build-fix/debt]** Truthful Undo (OQ5): defer sending
   `forget_memory` until the undo window expires so Undo cancels a real
   pending op [build-fix, desktop-only], or add a protocol restore op
   [debt]; remove the unconditional "Restored #id." status until the
   server confirms. Rule: `design/states.md` Destructive + Success;
   `design/psychology.md` honesty line.
2. **B-B2 [P0][build-fix]** Core-note Shared pill → word only: semibold
   body-text "Shared" exactly as fact rows render it; delete `GREEN_OK` /
   `#12251a`. Rule: `docs/design.md` §3 kind/state chips ("never green");
   §6 banned list.
3. **B-B3 [P0][build-fix]** Facts first: move core notes below the fact
   list (or collapse each card to a one-line summary row that expands to
   the editor), so header → filter → first fact row fit the 800px frame.
   Rule: `design/taste.md` one subject per screen; `docs/design.md` §3
   Memory rows.
4. **B-B4 [P1][build-fix]** Token/size sweep on this page: status/stats/
   byte-count text to ≥13px; editor fill `#101010` → existing surface
   constants; card radius 18 → card role 12. Rule: `design/tokens.md`
   tokens-never-hardcoded + type floor; identity §5.2.
5. **B-B5 [P1][build-fix/debt]** Search focus ring from
   `TextEdit.focused` (pattern exists in Settings) [build-fix]; true
   group hover/focus-within reveal [debt — kit exposes no hover signal,
   press-reveal remains the honest stand-in until it does]. Rule: B20/B12;
   `design/tokens.md` visible focus.
6. **B-B6 [P1][debt]** B17b measured 3-line clamp at real row width incl.
   <800px and 200% text (kit has no measured-width signal; 291-char
   budget holds at the two framed tiers only). Rule: `design/done.md`
   Craft; identity §5.4.
7. **B-B7 [P2][build-fix]** Suppress the shell page-title duplication on
   library pages (small "Memory" over pane "Memory"), and give the fact
   footer its learned-age ("learned" alone carries no time; needs the
   timestamp the protocol does not yet send [debt]). Rule: §5.2 hierarchy;
   `docs/design.md` §3 Memory rows footer meta.

---

## Settings A — rail + grouped segmented (built)

Page structure (`settings.png`, `settings_page.rs view`): shell title
"Settings" over a 200px rail (General selected raised pill; Basics/
Learning/Guard/Compaction/Embeddings with drawn 16px icons) → hairline →
pane: 24px "Settings" + × + settings.json path → "Basics" group label →
hairline card (Default model / Default wot label-above pills with
summaries; Effort segmented Auto/Low/Medium/High; Approval segmented
Ask/Auto/Yolo) → Global prompt card → pinned footer (status left,
Revert + Save right). Rail selection filters the pane to its group (:1885-1987).

Credited as built — the three round-7 build debts substantively landed:
**S23 fixed in code**: dedicated `TextEdit` + committed mirror in State,
placeholder "No cap" in muted colour (never styled as a value), comma
grouping on blur, parse strips grouping, error + one-shot shake only on
blur/save-attempt, crossfade under Reduce Motion via Rune classes
(:241-252, :319-346, :1334-1422). **S26b fixed**: `SWITCH_ON_TRACK
#5a5a5a` / hover `#616161` promoted to named `main.rs` constants
(:69-70), consumed as `super::SWITCH_ON_TRACK` (:973) — values unchanged,
so the round-7 measured contrasts (6.4:1 ON / 15.6:1 OFF) carry.
**S25 partial**: text fields get a real focused border from
`TextEdit.focused` (:1288-1323); disabled dropdown pills exist in the
component (:789-799, plain non-button rendering). Footer is genuinely
pinned (scroll grow + footer shrink siblings, :1990-2007) and framed
clean in the screenshot; segments are matched raised pills; popovers
closed by default with floating menus by code. Not credited: rings on
non-text controls (code admits "that ring debt stays open", :1289-1290),
any disabled pill actually exercised (both Basics pills pass
`enabled: true`), and any built motion film (boss films cover
launch/thinking scenes only).

| Category | Variant | Built | Δ |
|---|---|---|---|
| Identity | 7 | 7 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 9 | 9 | 0 |
| Minute detail | 8 | 7 | −1 |
| States | 8 | 8 | 0 |
| Motion proof | 9 | 8 | −1 |
| Copy | 8 | 9 | +1 |

**Overall 8.0 — FAIL** (56/70; bar 60/70, floor met — closest part).
Identity 7 is structural for global Settings (no signature colour by
design; Default-wot mini-blob in its pill only). Colour holds at 8:
promotion removes the round-7 exception, dark-only evidence still caps
it. Copy rises on S23 exactly as round 7 predicted (the error text can no
longer contradict a valid-looking value; placeholder is honestly muted).
Minute drops on the duplicate title (counted here once, not double-counted
in Components whose pane anatomy is otherwise correct) and on
dimmed-not-disabled footer buttons. Motion drops one point because the
variant's 9 rested on a tap film; the built app ships the same tokens
(switch MORPH, chevron SNAP rotate, save pulse `.fps(30)` :1797) with no
built film in evidence. To pass at 8.5 this part needs every non-Identity,
non-Colour category at 9 — i.e. the fixes below, evidenced.

**Motion inventory — Settings (built):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Switch slide | MORPH track + absolute-x thumb on promoted token (:963-976) | Code pass; built film owed |
| Segment/rail selection | SNAP + press 0.97 | Code pass |
| Dropdown open | floating menu + chevron SNAP rotate (:692-715) | Code pass; closed framed |
| Save cycle | Saving… opacity `.fps(30)` at fixed 104px slot (:1758-1799) | Paced; code only |
| Tokens invalid | shake sequence on `tokens_shake` bump, RM crossfade claimed (:1325-1396) | Trigger correct (blur/save only) |
| Pinned footer | shrink sibling below scroller (:1990-2007) | Framed pinned in screenshot |

Motion proof **8/10**: no inventoried area is dead or unpaced in code;
capped by the absence of built films (switch travel, group enter,
RM on/off) in the evidence given.

### Remaining fixes — Settings

1. **S-B1 [P1][build-fix]** One title: suppress the shell page-title on
   the Settings page (keep the pane's 24px title + close, which matches
   the locked anatomy exactly). Rule: `design/taste.md` one subject;
   identity §5.2 hierarchy; `docs/design.md` §3 settings shell pane header.
2. **S-B2 [P1][build-fix]** Truly disabled clean state: when not dirty,
   Save/Revert render disabled with no press action (guard inside
   `save_flow`/`revert_settings` or omit handlers), keeping the fixed
   104px slot. Rule: `design/tokens.md` disabled states; `docs/design.md`
   §3 pinned footer ("disabled until dirty").
3. **S-B3 [P1][build-fix/debt]** Finish S25: neutral rings on pills/
   segments/switches/rail [debt — kit exposes no focus query for these
   controls, per :1289-1290], and exercise the disabled dropdown state in
   a real screen (or drop the claim). Text-field rings shipped are
   credited. Rule: `design/tokens.md` visible focus on every control.
4. **S-B4 [P2][build-fix]** Built motion proof: film switch travel,
   group enter and tokens shake with RM on/off in the shipped binary
   (tokens and triggers are already correct in code). Rule:
   `design/motion.md` Reduced motion; `design/done.md` Craft.
5. **S-B5 [P2][build-fix]** General/Basics overlap: General currently
   shows the Basics group plus Global prompt, so two rail destinations
   lead to the same card — make General the full single scroll (variant
   shape) or relabel/merge. Rule: `design/taste.md` consistency (same
   word, same destination); `design/states.md` navigation clarity.

---

## Sidebar — current-fixed shell (built)

Page structure (`launch.png` etc., `main.rs` view): fixed top (+ New chat
inverse pill — the shell's one `+` — | search circle, expanding to a field
row) → scrolling middle (`min_h(0)`, hard clip): "Wots" label + New wot,
bot rows (28px faces, neutral selected fill, own-accent running dots),
then "Chats" label + h34 chat rows (own-wot dot, ellipsis title, `@wot`
tag, delete × on the selected row only) → pinned footer (hairline ·
5-cell Library icon row · daemon banner while disconnected · Settings
row · user row). Right pane header: [blob 28] name/status + `…` only.

Credited as built: SB29 retained (13px labels, h52 cells, live taps on
all five cells + Settings row hit with replies in `live-test.log`);
SB30 retained ("MCP" in icon row and overflow menu alike,
`main.rs:3545` / :3640); three-zone pinning is correct in code and the
footer is framed pinned at 800px tall in every screenshot; header carries
no permanent pills; overflow menu is fully wired (Memory/Skills/MCP
navigate, Persona opens wot-admin) with Memory first per lock; avatar
loops + floating hero are in code and the launch film (58/60) covers the
roster. Regressions vs the locked shell: the offline banner is a boxed
pill whose copy truncates mid-phrase at production width in every frame
("Daemon not reachable — auto…"), there is no connected-state line in the
footer (status lives only in the user-row sublabel, and in demo frames it
duplicates/truncates the same message), chat delete has no confirm/Undo (OQ3), and no built frame contains chat rows, so the boundary clip
and delete affordance are code-only claims.

| Category | Variant | Built | Δ |
|---|---|---|---|
| Identity | 9 | 9 | 0 |
| Colour discipline | 8 | 8 | 0 |
| Components | 8 | 8 | 0 |
| Minute detail | 9 | 8 | −1 |
| States | 8 | 7 | −1 |
| Motion proof | 9 | 8 | −1 |
| Copy | 9 | 7 | −2 |

**Overall 7.9 — FAIL** (55/70; bar 60/70, floor met). Identity and Colour
hold: blobs, per-wot dots confined to own rows, neutral selected fills,
semantic amber only for daemon state, zero §1 violations in the shell
paths read. Components holds at 8 (active icon-cell now framed in
`memory.png`, but delete→Undo still absent). Minute drops on the
truncated banner text and the selected-chat 4px inner gap (:3895 vs the
8px icon-to-label rule everywhere else). States drops on the missing
connected banner state and the unproven boundary/delete paths. Copy
drops solely on truncation: the locked words exist in code
(`main.rs:3993`) but never survive the 232px footer at 13px, and the
user-row sublabel repeats a second truncated copy of the same status.
Motion drops one point on the same basis as Settings: loops filmed,
RM-on static hero and live selection/scroll films still owed (SB26b).

**Motion inventory — Sidebar (built):**

| Element / area | Animation in code | Verdict |
|---|---|---|
| Avatar breathe/blink | `avatar()` loops every row, running widens eyes | Filmed in launch 58/60 |
| Floating hero (empty states) | ±4px sequence + shadow scale, `.fps(30)` shadow (:2605-2669) | Code pass; RM static [debt] |
| Row hover/selection | SNAP + hover_fill + press 0.97 | Code pass; live film owed |
| Menu/search enters | `enter_snap` rows, POP menu (:3643-3652, :3805-3813) | Wired; film owed |
| Icon-row cells | hover + press 0.97 SNAP, page switch on press | Live taps hit (log) |
| Banner enter | `enter_rise` + SNAP (:3983-3984) | Offline framed (truncated); connected absent |
| Scroll edge | hard clip, `min_h(0)` scroller, no fade | Code correct; no chat rows in built frames to prove it |

Motion proof **8/10**: loops and pinning proven, every area tokenned;
capped by unproven RM-static hero and live selection/scroll/banner films.

### Remaining fixes — Sidebar

1. **SB-B1 [P1][build-fix]** Daemon banner that fits and recovers (OQ1):
   shorten offline copy to fit one line at 13px in the footer ("Daemon
   not reachable"), add a wired Retry that forces client re-dial, and
   render a plain muted connected line in the footer (dot + "Daemon
   connected") instead of leaving connected state to the user sublabel.
   Rule: `design/states.md` Errors + Offline; `docs/design.md` §3 daemon
   banner (what/why/do, both states).
2. **SB-B2 [P1][build-fix/debt]** Chat delete (OQ3): add a confirm step
   now [build-fix]; deferred-delete Undo window next [build-fix], with
   hover/focus reveal when the kit exposes it [debt — same missing
   hover signal as B12]. Rule: `design/states.md` Destructive actions;
   `docs/design.md` §3 sidebar.
3. **SB-B3 [P2][build-fix]** Empty-chats guidance: always render the
   "Chats" label in the scroller, with a one-line "No chats yet" guide
   when the list is empty, so first-run users do not face a bare void.
   Rule: `design/states.md` Empty states (guide, never a dead end).
4. **SB-B4 [P2][build-fix]** Selected chat row inner gap back to 8px
   (absorb the delete slot in right padding only, as the row already
   does with `pr(28)`), and dedupe the user-row status against the
   banner so connection state reads once. Rule: identity §5.1 (icon-to-
   label 8px everywhere); `design/taste.md` compress dense repeated parts.
5. **SB-B5 [P2][debt]** SB26b remainder: RM-on static-hero film, live
   scroll/selection/menu/banner films, one frame with real chat rows
   proving the boundary clip, height query for full labelled rows at
   ≥1100px (kit limitation, always-compact row stands until then), and
   light-mode + 200%-text frames. Rule: `design/motion.md` Reduced
   motion; `design/done.md` Craft (all heights, 200% text).

---

## Ship verdict per part

- **Messages — FAIL, do not ship.** One build-fix round on the transcript
  shape (M-B1 bubble-free sender runs + M-B2 mention colour, both P0)
  plus elapsed/focus ring (M-B3/M-B4) returns this part to its locked
  8.7 neighbourhood; relay, composer derivation and motion pacing are
  already shipped and credited.
- **Memory — FAIL, blocked.** The lying Undo (B-B1/OQ5) and the green
  Shared pill (B-B2) are ship blockers on honesty and explicit lock rules;
  facts-first ordering (B-B3) is required for the screen's one question
  to be visible at 800px. Measured clamp and hover reveal remain honest
  kit debts and do not block once the P0s land.
- **Settings — FAIL, closest to pass.** S23 and S26b genuinely closed;
  the remaining distance to 8.5 is one title (S-B1), real disabled
  mechanics (S-B2) and evidenced focus/motion proof (S-B3/S-B4). Fix
  those and this part passes without redesign.
- **Sidebar — FAIL, close.** Shell, pinning, icon row and vocabulary are
  ship-shaped today; the banner must fit and offer recovery (SB-B1/OQ1),
  chat delete must stop being instant (SB-B2/OQ3), and one frame with
  real chats must prove the boundary the demo seed cannot.

Cross-screen gate reminder (`docs/design.md` §7): no part ships with a
global saturated accent or wot colour outside its context. The built app
has exactly one such standing violation — blue plain-mention text in chat
(M-B2) — which is a one-line token discipline fix, not a redesign. Colour
holds at 8 everywhere else solely because no light-mode frame exists yet
for any part; light + 200% proof is owed per part above before the colour
cap can lift.
