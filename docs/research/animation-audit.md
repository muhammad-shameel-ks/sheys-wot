# Animation audit — why custom animations look dead live (scout, read-only)

Scope: `apps/desktop/src/main.rs`, `variant_{messages,sidebar,memory,settings}.rs`,
`docs/research/desktop-code-audit.md`, `docs/tasks/round2-review.md` (motion items),
Rune checkout `~/.cargo/git/checkouts/rune-c9b805e9ed8a3730/6603d73` (newest by mtime;
`7e4730f` checked too — `enter_in_instant` wording identical, fn at its `el/motion.rs:277`).
Which rev the app pins: **not found** in the allowed files (no Cargo.toml/Cargo.lock read).

**Headline correction:** the prior audit's guess is inverted. `desktop-code-audit.md:44-47`
and `variant_messages.rs:18-21,212-213` claim `enter_in_instant()` "mounts elements at their
final state and kills the enter transition". Rune source says the opposite for `Tx::instant`
commits — and that it still lands instantly in unprompted/first-frame commits, which is where
daemon/live mounts actually happen. Blanket-removing the flag (the audit's implied fix) would
change almost nothing live.

## 1) `enter_in_instant` counts (executable calls, `rg -c`)

| file | calls | lines |
|---|---|---|
| `main.rs` | **15** | 1998, 2052, 2130, 2162, 2246, 2278, 2327, 2445, 2536, 2852, 3052, 3356, 3437, 3502, 3524 |
| `variant_messages.rs` | **0** (4 comment mentions: 19, 21, 213, 289) | — |
| `variant_sidebar.rs` | **0** | — |
| `variant_memory.rs` | **1** | 302 |
| `variant_settings.rs` | **0** | — |

Rune definition, `6603d73/crates/rune/src/el/motion.rs:559-579`:
> "Play this element's entrance [`transition`] even in a [`Tx::instant`] commit, while its
> layout still snaps immediately and removals in an instant commit still unmount at once.
> First frames, [`Tx::settle`], concealing commits, unprompted commits, ancestor
> `instant_changes`, virtual-list remounts and off-screen mounts still land immediately;
> Reduce Motion applies to the entrance transition as usual."

Runtime cut logic, `6603d73/crates/rune/src/runtime/commit/apply.rs:274`:
`cut_for_enter = if nodes[i].enter_in_instant { first || concealing || tx.commit.lands() || (tx.unprompted && !live_growing) } else if live_growing { … } else { cut }`
(`lands()` = Settle/SettleAnimated, `el/tx/commit.rs:63-65`.)

## 2) How enter transitions are defined; does the flag cancel them?

Helpers `main.rs:86-106`: `enter_rise` = offset(0,8)+opacity+scale(0.98) on
`motion::pair::SETTLE` (`:90`); `enter_card` = scale(0.96)+offset(0,14)+opacity on `MORPH`
(`:98`); `enter_snap` = offset(0,6)+opacity on `SNAP` (`:105`). Pair tokens
(`rune-motion/src/tokens.rs:15-28`): SNAP 0.25s/0 bounce, SETTLE 0.3/0, MORPH 0.3/0.16.

**No — by design it does not cancel the transition** (`el/motion.rs:559-565` above). It is
inert in animated/input commits, *enables* the entrance in `Tx::instant` commits, and still
lands at once on first frame / settle / concealing / **unprompted** commits. The generic
no-flag branch (`apply.rs:275`, `cut`) also lands unprompted mounts at once
(`el/motion.rs:488-495`: "an entrance or exit plays only in a commit an input in this window
caused… A handler that means the motion anyway calls `Tx::animated`"). So flag-vs-no-flag is
*not* the live difference for daemon-driven mounts; `tx.animated()` is.

Poll wiring `main.rs:1566-1569`: `if changed { tx.animated() }` — `Tx::animated`
(`el/tx.rs:533-536`) sets `asked_motion=true`, which defeats the unprompted check
(`runtime/frame.rs:486`). `apply_message` returns true for `delta` (`main.rs:1494`),
`snapshot` (`:1483`), `bots`/`sessions`/`session_created` (`:1440,1446,1479`); false only for
`ack`/`_` (`:1507-1508`) and whatever the page handlers (`:1500-1506`, outside scope) return.
**Guess:** any mount folded through a false-returning path lands instantly despite the flag
— check the page handlers in build phase.

## 3) Thinking orbit

`thinking_row` `main.rs:1954-2008`, inserted live when `status=="running"` (`:3318,3335`):
`orbit-rot` child `.looping(LoopSpec::rotation(1.4))` (`:1965` — 1.4 s period,
`rune-motion/src/looping.rs:56-58`), 3 static dots at angles −π/2, π/6, 2π/3 (`:1956-1975`),
core `.looping(LoopSpec::scale(1.4, 0.0, 0.85, 1.12))` (`:1987`). The row itself carries
`transition(opacity+scale(0.92), SETTLE) + enter_in_instant + enter_delay(0.12)` (`:1993-1999`).

Loops are renderer-owned on the shared render clock (`el/motion.rs:702-706`;
`looping.rs:1` "Visibility is a renderer decision, not a second clock") and "loops keep
moving" even in unprompted commits (`el/motion.rs:493-494`). **`poll`/`tx.animated()` does
not drive loop phase** — it only affects commit cause for entrances/layout. The flag on the
parent row therefore cannot freeze the child rotation loop. A still snap shows the 3 dots at
whatever phase the single captured frame sits at: it proves layout, never motion.

Why it might still look dead live (**guesses, labelled**):
- **G1 Reduce Motion:** scale loops "hold `low`" under RM (`looping.rs:52`) — core pulse and
  avatar breathing freeze by design on an RM-on machine. Rotation-under-RM behaviour: **not
  found** in the sections read.
- **G2 Frame scheduling:** only *paced* loops (`LoopSpec::fps(..)`, `looping.rs:77-80,402`)
  "wake on their own timer"; default display-rate loops rely on the display link producing
  frames. If nothing else redraws and the window is idle/occluded, a display-rate loop may
  sit still. Build-phase test: `.rotation(1.4).fps(30)` variant in a `--video` capture.
- **G3 Pivot:** rotation pivot for the absolutely-positioned `orbit-rot` (`:1961-1965`)
  not verified in Rune sections read; wrong pivot = dots sweep a corner arc, not a circle.

## 4) Editing morph (user-message edit)

Path: bubble `on_press → begin_edit` (`main.rs:2111`, `1767-1781` sets `s.editing`).
Same element key in both states (`:2044`, the item key), so this is a *property* morph, not
a remount: radius 28→16 (`:2045`), fill `#f5f5f5→#2c2c2c` (`:2042`), `.motion(motion::MORPH)`
(`:2050`, 0.3s/0.16-bounce token). Children swap: text (`:2102-2107`) ↔ `edit/{key}` field +
Save/Cancel row (`:2056-2100`; row has `enter_snap`, `:2096`, no flag).
The bubble's own `enter_in_instant` (`:2052`) governs *mount* only — removing it will not
fix or break the morph. **Guess:** if the morph is dead live, suspects are (a) radius/fill
lanes not following `.motion(MORPH)` in the commit kind the press produces, or (b) the
text-input focus commit landing instant (`el/motion.rs:480-482`: typing/focus commits set
`Tx::instant`) and cutting the child swap. Note `--scene editing` (`main.rs:3592-3594`)
calls `begin_edit` at setup, pre-first-frame — the morph can never play in that scene/snap.

## 5) Caret, avatar, approval entrance — wired or dead?

- **Streaming caret (main): wired.** `main.rs:2146-2147` gate on `streaming_turn`,
  `stream-caret` with `.looping(LoopSpec::opacity(1.06, 0.0, 0.15, 1.0))` (`:2168-2173`).
  **Variant A specimen: dead by absence** — `variant_messages.rs:890-894` caret has size/fill
  but no `.looping(...)`.
- **Avatar blink/breathe: wired.** Breathe `LoopSpec::scale(3.2…, 0.99, 1.015)` on the avatar
  root (`main.rs:436,526`); blink = repeating `Sequence` (`:420-422`) on both eyes via
  `.sequence(blink)` (`:522`), eyes also `.motion(motion::SNAP)` (`:521`). Subtle by design
  (scale range ±1.5%, blink squint ~0.15s every ~3.9s) — easy to miss live; RM freezes the
  scale loop per `looping.rs:52` (**guess** for blink sequence under RM: not found).
- **Approval card entrance: wired.** `main.rs:2439-2446`: `.motion(MORPH)` +
  `enter_card()` (`:94-99`) + `transition_opacity_motion` 0.16s ease-out (`:2441-2444`) +
  `enter_in_instant` + `enter_delay(idx*0.05)`. Live arrivals fold via `delta` →
  `apply_message` true (`:1494`) → `tx.animated()` (`:1568`), so the entrance should play;
  snapshot/first-frame arrivals land instantly by design (`apply.rs:274`). Same pattern:
  secret card `enter_card` at `main.rs:2535-2536`.

## 6) Exact fix list (ranked)

**P0**
1. **Do not blanket-remove `enter_in_instant`** — the audit guess (`desktop-code-audit.md:44-47`)
   is inverted vs `el/motion.rs:559-565`. Keep it on daemon-mounted cards/bubbles
   (`main.rs:1998` thinking, `:2052`/`:2162` bubbles, `:2445` approval, `:3356` paused card);
   it additionally saves entrances in handler `Tx::instant` commits. Keep instant-by-design:
   first-frame mounts (Rune handles, `apply.rs:274`).
2. **Guarantee the animated rescue:** make every poll fold that can mount animated elements
   return true / call `tx.animated()` — today conditional on `changed` (`main.rs:1566-1569`)
   and on handler returns (`:1500-1508`). This, not the flag, decides live entrances.
3. **Orbit freeze:** test RM-off first; if still frozen, pace it — `LoopSpec::rotation(1.4).fps(30)`
   (self-waking timer, `looping.rs:77-80`) — and verify pivot (G3). Same pacing candidate for
   caret/avatar if video shows frozen loops. (**Guess** until filmed — see §7.)

**P1**
4. Variant A caret: add `.looping(LoopSpec::opacity(…))` like `main.rs:2173` (`variant_messages.rs:890-894`).
5. Correct the inverted comments `variant_messages.rs:18-21,212-213,289` (docs-only; removal
   there is a no-op for daemon commits — and in `--scene` first frames both variants land instantly).
6. `variant_memory.rs:302` flag: leave or remove — no live effect either way (see P0-1).
7. Editing morph (only if filmed dead): investigate radius/fill lanes under `.motion(MORPH)`
   (`main.rs:2050`) and the focus-commit instant cut — do **not** touch `:2052`.

No clear Rune API misuse found in the sections read: `transition_opacity_motion` with
`Curve::tween` is the documented use (`el/motion.rs:524-557`); `.sequence(repeating)` and
`.looping` usages match their docs.

## 7) Proof method for build phase

Scenes that exist today (`main.rs:3585-3638`): `launch, thinking, editing, approval, paused,
settings, memory, skills, mcp, jobs, secrets, persona, variant-messages-a|b|c,
variant-sidebar-a|b, variant-memory-a|b, variant-settings-a|b`.
Flags are Rune's, not the app's (`rune/src/tooling/args.rs`): `--video FILE` streams frames
to ffmpeg (`:62-63`), `--frames N` (`:30,331`), `--snap FILE` (`:11`), `--settle` runs
settling passes before capture (`:86-90` — with `--snap` it shows end state only),
`--script FILE.json` events are `{"t":…, "type":"mark","name":…}` etc.
(`tooling/headless_run.rs:109-145`; exact JSON key for pointer-press events **not found** in
sections read — confirm in build phase). Binary name: **not found** in allowed files
(`AppSpec::new("wot",…)` `main.rs:3643` is the app name) — substitute the built desktop binary.

```sh
<bin> --scene thinking --video /tmp/thinking.mp4            # orbit: extract t=0.2/0.7/1.2s, crop orbit box, diff
<bin> --scene launch   --video /tmp/launch.mp4              # entrances WON'T play (first frame) — baseline control
<bin> --scene editing  --snap /tmp/editing-end.png --settle # end-state only; morph needs a live press via --script (unverified key)
<bin> --scene approval --video /tmp/approval.mp4            # seeded card (main.rs:585) first-frame — control, not entrance proof
```
Compare frames: `ffmpeg -i /tmp/thinking.mp4 -vf "select='eq(n\,12)+eq(n\,42)+eq(n\,72)'" -vsync vfr f%02d.png`
then pixel-diff the orbit crops (ImageMagick `compare -metric AE` or `ssim`); identical crops
across ≥1 rotation period (1.4s) = frozen. Repeat with `--prefer reduce-motion` on/off to test
G1. Entrance proof requires a *post-first-frame* mount: live daemon delta, or a scripted press
for editing — a `--snap` can never prove motion.
