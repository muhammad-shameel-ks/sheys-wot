# Desktop code audit — apps/desktop (main.rs / library.rs / settings_page.rs only)

Scope note: only the three named files were searched/read. Mechanism notes are labelled
"Guess" where the Rune framework semantics (outside the allowed files) decide the outcome.

## 1) Long text overflows card/box on the right

- Memory fact body: `library.rs:735-739` — plain `text(f.text.clone())...w_full()` inside the
  card (`library.rs:720-728`, `w_full()` + px14). Same pattern for meta `library.rs:742-746`,
  expanded detail `library.rs:762-766`, skill cards `library.rs:1283-1316`.
- Chat user bubble: `main.rs:2085-2089` — plain `text(txt)...w_full()` (not `rich_text`/`markdown`),
  inside `col().max_w(640.0)` at `main.rs:2026-2032`, in a `w_full().justify_end()` row `main.rs:2122-2126`.
- Assistant bubble: `main.rs:2136-2148` — `max_w(640.0)` col > `markdown::render_markdown(txt)`,
  row `w_full().justify_start()` `main.rs:2160-2164`. The wrapping word-span path is
  `rich_text` `main.rs:1860-1873` (per-word spans, `flex_wrap` row at 1866) — user bubbles don't use it.
- Page measure cap exists only for non-chat pages: `main.rs:3381-3389` (`page-width`, `max_w(980.0)`,
  comment admits "long page texts wrap instead of measuring at intrinsic single-line width").
  Chat stream has no cap: `main.rs:3260-3267` (`stream-inner`, `w_full`, px24).
- Guess: `text()` with `w_full()` in these columns still measures at intrinsic single-line width,
  so long lines run past the card/bubble right edge instead of wrapping; only the flex_wrap
  word-span rows (`main.rs:1866`) wrap reliably.

## 2) Two (actually three) "+" buttons

- Sidebar top: key `new-chat-btn`, glyph "+", handler `new_chat(st)` — `main.rs:2783-2785`.
- Composer bar: key `composer-plus`, glyph "+", label "New chat", handler `new_chat(st)` — `main.rs:3452-3454`, placed first in composer row `main.rs:3511`.
- Third plus (different job): key `new-wot-btn`, glyph "+", label "New wot", handler `wot_admin::open_new(st)` — `main.rs:2838-2846` (in the "Wots" header row).
- `new_chat` itself at `main.rs:1591`. The duplicate visible pair = sidebar `new-chat-btn` + composer `composer-plus`, both calling `new_chat`.

## 3) Custom animations not working live

Wired (not demo-only):
- Motion tokens/transitions: `enter_rise` `main.rs:82-87`, `enter_card` `main.rs:90-95`,
  `enter_snap` `main.rs:98-102` (`motion::pair::SETTLE/MORPH/SNAP`), press motion e.g. `main.rs:1905-1906`.
- Thinking indicator: `thinking_row` `main.rs:1937-1991` — `LoopSpec::rotation(1.4)` orbit `main.rs:1948`,
  core `LoopSpec::scale` `main.rs:1970`, verb fade transition `main.rs:1989`. Called for live runs too:
  `main.rs:3286-3303` when `status == "running"` (independent of `s.demo`).
- Editing morph: `begin_edit` wired via bubble `on_press` `main.rs:2094`; bubble swaps fill `#2c2c2c`
  and radius 28->16 when editing `main.rs:2025-2028`, with `.motion(motion::MORPH)` `main.rs:2033`.
- Matched-selection flights: tiles `main.rs:2569-2570`, bot rows `main.rs:2601-2602`, nav `main.rs:2678-2679`.
- Demo scenes exist (`demo_state` `main.rs:518`, `schedule_demo_reply` `main.rs:1704`, poll demo branch
  `main.rs:1498-1503`) but reuse the same view code.

Guess — what stops them live: nearly every transitioned element also calls `.enter_in_instant()`
(e.g. thinking `main.rs:1981`, user bubble `main.rs:2035`, assistant `main.rs:2145`, cards `main.rs:2428`).
If `enter_in_instant` means "mount at final state / skip the enter animation", presence transitions
never play live (only loops like the orbit might). Second guess: enter delays keyed on list index
(`main.rs:2036`, `(idx % 5) * 0.03`) plus full-tree rebuilds each `view()` make mount/unmount detection
flaky. Not verifiable from the three allowed files.

## 4) Agent/wot messages render as user messages

- Snapshot fold: `main.rs:1004-1013` — `role == "user"` => `Item::User`, else `Item::Assistant`.
  No sender/from field is read (no `From @` handling found in main.rs).
- Live delta: `main.rs:1092-1107` — event `"user_message"` => `Item::User`. A bot-to-bot delivery
  arriving as a user_message therefore becomes a user item verbatim.
- Rendering side is set purely by variant in `message_view`:
  - `Item::User`: `main.rs:2025` fill `#f5f5f5` (editing `#2c2c2c`), dark text `main.rs:2088`,
    row `justify_end()` `main.rs:2122-2126` — right-aligned user bubble.
  - `Item::Assistant`: fill `BUBBLE_BOT` `main.rs:2139`, row `justify_start()` `main.rs:2160-2164`.
- Guess: the daemon logs another wot's delivered message as a normal user turn (role/event type
  `user_message`), and the desktop has no second sender field to branch on, so it falls into the
  right-aligned user bubble.

## 5) Memory/Skills/MCP/Persona pills in chat header

- `main.rs:3034-3067`: `left_head` row gets `mini_pill("header-memory", "Memory", ...)` `main.rs:3040-3047`,
  `"header-skills"/"Skills"` `main.rs:3048-3055`, `"header-mcp"/"MCP"` `main.rs:3056-3058`,
  `"header-persona"/"Persona"` `main.rs:3059-3066` — only when `s.page == Page::Chat` and a session exists.
  Handlers set `st.page` (Memory/Skills/Mcp) or `wot_admin::open_edit` (Persona).
- Assembled into header at `main.rs:3146-3161` (`left_head` | `head_pill` | right wrap).
- `mini_pill` definition: `main.rs:2631-2651`.

## 6) Settings hidden, sidebar not scrollable

- Sidebar is a fixed-height column with NO scroll spec: `main.rs:2759-2768`
  (`col().key("sidebar").w(260.0).h_full().shrink()...`). Contrast chat stream
  `.scroll(ScrollSpec{stick_bottom:true})` `main.rs:3366` and page scroll `main.rs:3377-3379`.
- Children stack unboundedly in one column: top buttons `main.rs:2786-2795`, bots list
  `main.rs:2855-2859`, chats list `main.rs:2861-2923` (34pt rows, `main.rs:2878`), nav section
  `main.rs:2925` (Library + Workspace rows, `main.rs:2701-2728`), then spacer
  `el().key("side-grow").grow(1.0)` `main.rs:2926`, then Settings `nav_row(..., Page::Settings, ...)`
  `main.rs:2927`, then user row `main.rs:2952+`.
- Guess: `side-grow` absorbs slack only while content underflows. Once bots+chats+nav exceed
  `h_full`, there is no scroll container to shrink into, so Settings and the user row are pushed
  past the bottom (clipped) — exactly the reported symptom as chat history grows.

## 7) Settings page slop

Structure: one monolithic `view()` `settings_page.rs:579-1070`; 7 uniform cards via
`card_shell` `settings_page.rs:493-506` (SURFACE fill, radius 18, BORDER2, px18/py16/gap12, enter_snap):
1. Defaults `settings_page.rs:622` 2. Default wot `:690` 3. Background learning `:778`
4. Guard `:797` 5. Compaction `:835` (biggest: 5 controls `:837-952`) 6. Embeddings `:956` 7. Global prompt `:1018`.
Plus intro/path/status block `:588-613` and Save row `:1034-1068`.

Slop causes (mechanism):
- Every card identical (`card_shell`, uppercase muted `section_label` `settings_page.rs:508-513`),
  stacked with `gap(18.0)` `settings_page.rs:587` — no hierarchy, collapse, or grouping; one very long scroll.
- Every field repeats the same labelled pattern (`labelled`/`labelled_row` `:515-560`) with a sentence of
  help text (`:526-529`), and inputs repeat verbatim: fill `#101010`, h38, radius10, BORDER3
  (e.g. `:638-640`, `:827-829`, `:888-890`, `:972-974`).
- Accent colour is almost absent: only bot dots use `ACCENTS[...]` `:745`, the "default" pill uses
  `MENTION` `:769`, and Saved uses green `:1052,1064`. Everything else is monochrome segmented
  `mini_pill`s (`segmented` `:563-575`) — flat, uniformly weighted rows.
- Guess: 7 same-weight bordered boxes + verbose help under every control + repeated identical inputs
  read as generated "slop" rather than a designed settings hierarchy.
