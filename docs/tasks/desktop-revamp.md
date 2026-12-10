# Desktop revamp — designer brief (4 parallel parts)

Goal: explore rival layouts as runnable scenes, then pick winners for the real UI.
Each designer builds only their own file; the scene wiring in `main.rs` is frozen.

## Parts, scenes, owned files

| Part | Scenes | Your only file |
|---|---|---|
| Messages | `variant-messages-a` `variant-messages-b` `variant-messages-c` | `apps/desktop/src/variant_messages.rs` |
| Sidebar | `variant-sidebar-a` `variant-sidebar-b` | `apps/desktop/src/variant_sidebar.rs` |
| Memory | `variant-memory-a` `variant-memory-b` | `apps/desktop/src/variant_memory.rs` |
| Settings | `variant-settings-a` `variant-settings-b` | `apps/desktop/src/variant_settings.rs` |

## Frozen contract — do not rename, do not edit `main.rs`

```rust
pub fn variant_messages(s: &State, which: u8) -> El  // which: 1, 2, 3
pub fn variant_sidebar(s: &State, which: u8) -> El   // which: 1, 2
pub fn variant_memory(s: &State, which: u8) -> El    // which: 1, 2
pub fn variant_settings(s: &State, which: u8) -> El  // which: 1, 2
```

Your function returns the **whole root element** for its scene (dispatch in
`view()` replaces the normal screen). Demo data is on `State` (`s.bots`,
`s.sessions`, `s.cur()`); tokens (`c()`, `body()`, `TEXT`, `SURFACE`, …) and
`enter_rise()/enter_card()/enter_snap()` come from `super::*` in `main.rs`.
Run a scene with the desktop binary: `--scene <name>` (add `--snap` to capture, `--script video` to film it). Check: `cargo check --manifest-path apps/desktop/Cargo.toml`.

Motion tokens in `main.rs`: `motion::INSTANT/SNAP/POP/MORPH/SETTLE/REFLOW` and pairs `motion::pair::SNAP/POP/MORPH/SETTLE`. Use these; no new animation system.

## Read first

- `docs/research/desktop-code-audit.md` — the seven bugs you are designing against.
- `docs/research/grok-chat.md` — what to borrow (sidebar order, one `+`, wot messages).
- `docs/research/linear-app.md` — shell, settings IA, wrapping rules.
- `docs/research/shey-philosophy.md` — headings + §2 pass (accent, tiers, motion budgets).

## Hard rules (all parts)

- No text past its box: wrap or truncate, never overflow the right edge.
- One `+` only, and only in the sidebar variant; no `+` in messages/memory/settings.
- A wot's message is never a user (right-aligned) bubble.
- Settings pinned visible at the sidebar bottom in the sidebar variant.
- One accent colour per variant; everything else neutral tiers.
- No new dependency. Touch only your file; no `main.rs` edits.

## Done when (per part)

- Messages: a/b/c each show user, wot, and other-wot messages distinguishably,
  a composer, and `--scene variant-messages-* --snap` renders all three.
- Sidebar: a/b each show wots + chats in a scrollable middle, exactly one `+`,
  Settings pinned visible regardless of list length; both scenes snap.
- Memory: a/b show facts/skills as scannable rows/cards with no overflowing text;
  both scenes snap. No values/secrets shown.
- Settings: a/b group controls with hierarchy (no uniform card wall), one accent
  on the primary action only; both scenes snap.
- All: `cargo check --manifest-path apps/desktop/Cargo.toml` passes; list open
  design questions in your reply instead of asking mid-work.

## Winners (round 1, user picked)

- Messages: variant A — centred notice, "bob messaged you" divider
  (`apps/desktop/src/variant_messages.rs`, `which == 1`;
  `docs/review/variant-messages-a.png`).
- Memory: variant B — compact hairline rows, clamped longest
  (`apps/desktop/src/variant_memory.rs`, `which == 2`;
  `docs/review/variant-memory-b.png`).
- Settings: variant A — grouped rows, one scroll
  (`apps/desktop/src/variant_settings.rs`, `which == 1`;
  `docs/review/variant-settings-a.png`).
- Sidebar: KEEP CURRENT sidebar — both round-1 sidebar variants rejected.
  Round-2 fixes for the current shell (scroll/pinned Settings, one `+`,
  header overflow menu) are in `docs/tasks/round2-review.md`.
