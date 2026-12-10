# How Linear solves sidebar, settings, and calm hierarchy — and what to copy into sheys-wot

Scope: Linear (linear.app) as shipped, read through its official docs/changelog and the
screenshots in those docs. Agreed direction for this app: Grok-style chat as the home
surface, Linear as the app shell. Local reference rules read first:
`design/INDEX.md`, `design/linear-base.md`, `design/ideals.md` (shey skill).

Caveat on evidence: Linear publishes behaviour (docs) and screenshots, not a CSS spec.
Items marked **[observed]** are read from the shipped-app screenshots in the official
docs, not quoted text. Items marked **[recommended]** are our mapping, not Linear's.

## 1) Sidebar structure

Official description of the sidebar order (Enablement guide):

- **Inbox** — updates that need attention
- **My Issues** — work assigned to you
- **Workspace** — shared projects, initiatives, views
- **Your teams** — issues/cycles/projects/triage per team you belong to
- **Favorites** — pages you visit most, pinned by you

That is fixed, learnable position order: personal queue first, shared workspace second,
teams third, personal shortcuts in Favorites. Users stop reading labels and navigate by
position (see Sources: Navigating Linear).

Top of the sidebar **[observed in shipped screenshots + docs text]**:

- **Workspace switcher, top-left corner.** Clicking the workspace name opens the menu
  that contains switch-workspace and **Settings**. Docs quote: "Click your workspace
  name in the upper-left corner and select Settings" (Workspaces docs). Switching is
  also `O` then `W` (Workspaces docs). To add/join: same menu → hover "Switch workspace"
  → "Create or join a workspace".
- **New Issue button, upper-left, next to search.** Docs quote: "Click the Create new
  issue icon in the upper left of the app" (`C` shortcut; `Option/Alt + C` from a
  template) and "Select the button with the magnifying glass from the sidebar next to
  the New Issue button" (Search docs). Changelog: "We moved the 'New issue' button to
  the sidebar". It is a persistent create affordance, not a per-view header button.
- **Search icon beside New Issue** opens workspace search (`/` also works). Clock/recent
  button in the top bar opens recently viewed issues (`O` then `I`).

Personalisation (Dec 2024 changelog, "Personalized sidebar"):

- Items can be **reordered by drag-and-drop**, hidden, or tucked behind a **More** menu.
- Right-click an item or "Customize sidebar" changes it.
- Unread indicator is user-chosen: **count or dot** — a calm-hierarchy detail: one
  quiet badge style, not a rainbow of pills.
- Favorites appear in the sidebar **once you add your first favorite, above Your teams**
  (Favorites docs). Sections are collapsible groups.
- Teams you visit but don't belong to land in a temporary **Exploring** section instead
  of permanently cluttering the sidebar (Teams docs). Retired teams are removed from
  the sidebar to reduce clutter (Teams docs).
- The whole sidebar can be **fully collapsed** to focus (`[`, or click the sidebar
  border, or command menu "Collapse") — Changelog, Jan 2023. It is a soft sidebar:
  low-contrast, not a traffic system; real navigation also happens via `Cmd/Ctrl K`
  command menu and `G`-then-letter sequences (`G I` Inbox, `G M` My Issues, `G S`
  Settings per shortcuts references).

**Pinned vs scrolling — the fix for our bug:**

- Linear's sidebar is a column with a fixed header block (workspace switcher + New
  Issue/search) and a **scrolling middle** (Favorites / Workspace / Your teams grow
  without limit), and utility actions (profile/help/settings entry points) stay at the
  bottom of the shipped UI **[observed in the Enablement-guide sidebar screenshot and
  docs screenshots linked below]**.
- The general sidebar pattern it follows: header fixed, nav list `overflow-y: auto`,
  footer pinned with `flex-shrink: 0` so it "remains visible regardless of scroll
  position" (UX Patterns for Developers, Sidebar pattern — a pattern library, not
  Linear, cited only for the layout mechanic).
- **[Recommended for sheys-wot]** Three zones, hard-coded as layout, not content:
  1. *Fixed top (never scrolls):* wot/workspace switcher row + **New chat** button +
     search icon (Linear's New Issue + magnifier row).
  2. *Scrolling middle (`flex: 1; min-height: 0; overflow-y: auto`):* Favorites, then
     Chats, then Wots/Workspace groups. Chat history lives here and can grow forever
     without ever pushing Settings out — this is exactly the reported bug.
  3. *Pinned bottom (`flex-shrink: 0`, hairline top border):* **Settings row** (gear +
     label, always visible), help/shortcuts (`?`), and daemon/user status. One row,
     quiet colours. Settings is *also* reachable from the switcher menu and `Cmd+,` /
     `G S`, but the pinned row is the guarantee.

## 2) Settings page

What Linear actually ships (Dec 2024 redesign, "New Linear settings"):

- Settings has its **own shell with a left settings nav**, grouped into four named
  sections (quote from changelog):
  - **Account** — personal settings, notifications, preferences
  - **Features** — workspace-level feature configuration (Initiatives, Customer
    requests, SLAs…)
  - **Administration** — workspace settings (admins only)
  - **Your teams** — your teams and their settings
- So: **not a single endless scroll, and not a card wall.** One section = one page in
  the content pane; the left nav switches pages. Within a page, settings are grouped
  by topic heading with plain label + control rows (Preferences docs group them as
  General / Interface and theme / Desktop application / Automations and workflows) —
  **[observed]** in the Preferences screenshot: heading, then rows of
  label-on-left / control-on-right on the flat surface, no per-setting cards.
- Team settings were consolidated the same way: one team settings view summarises what
  is enabled and counts (templates, members, cycle schedule); "Select the specific
  setting to view and update the full configuration" (changelog). Summary first,
  detail on click.
- Data-heavy admin lists (members, teams) became **tables** you can filter/sort by
  column, not cards (changelog, "Improved admin tools").
- Notifications are organised **by channel** (desktop, mobile, email, Slack), each a
  streamlined list of toggles (changelog).
- Linear's own rationale (Now post, "Settings are not a design failure"): settings are
  a deliberate teaching surface — tutorials/tips live inside settings pages so users
  learn features by browsing them; small repetitive annoyances become small
  preferences rather than product-direction changes. I.e. settings should read calm
  and explanatory, not like a dashboard.

**[Recommended] sheys-wot settings shell** (mirrors the four Linear groups):

- Left nav, grouped with small section labels; content pane is one flat page per
  entry; rows are label + short helper text left, one control right (switch/select/
  text field); hairlines between groups, **no cards, no coloured tiles, one accent
  colour only on the primary action / on-state switch** (our switch ideal already
  specifies exactly this: vivid accent track, neutral grey off track).
- Groups:
  - **Account** — Preferences (default wot, default model/effort, approval mode
    defaults), Appearance (theme, font size), Notifications/passive learning toggles.
  - **Your wots** (Linear's "Your teams") — one entry per wot; its page summarises
    (workspace, memory size, skill count, MCP servers, secrets shared) and links to
    detail pages. **Memory, Skills, MCP live here** (see §5).
  - **Features** — Jobs (schedules), Background tasks, Compaction/Guard settings.
  - **Administration** — **Secrets vault** (names, hosts, shared/private, autonomous
    flag — never values), Daemon (socket, web port, data dir, restart), Data/export.
- A settings search field at the top of the left nav is a Linear-consistent addition
  (`Cmd K` command menu also covers "go to <setting>").

## 3) Keeping secondary tools out of the main header

Linear's rule, stated by structure across docs:

- **The view header is thin.** Per-view tools live at the **top-right of the view** as
  small icon buttons that open popovers, never as permanent labelled pills in the
  header:
  - **Display options** button, top-right (`Shift V`): layout (list/board), grouping,
    ordering, and which properties show on each row/card. Docs explicitly separate
    this from filters: "filters will refine the list… display options show all issues
    in the list but hide or show data on the issue item" (Display options docs).
  - **Filters** via `F` or the filter menu; applied filters live in the URL and appear
    as quiet filter chips only *while active*, in the toolbar row — not pre-emptively
    rendered as feature advertisements (Filters docs).
  - **In-view search** (`Cmd/Ctrl F`) appears top-right next to Display Options only
    when invoked, and `Esc` clears it (Search docs).
  - **Save view** icon appears next to Display Options *only after at least one filter
    is applied* (Custom Views docs: "The icon appears next to the Display Options icon
    after you've added at least one filter"). Tools materialise when relevant.
- **Bulk/selection actions are transient:** select issues (`X`) and "common bulk
  actions appear in a toolbar at the bottom of the view" (Issues docs). Nothing sits
  in the header waiting to be used.
- **Detail/facets go right, on demand:** the right-hand details sidebar (`Cmd/Ctrl I`)
  holds properties; on custom views the right sidebar holds quick-filter facets
  (assignees, labels, projects) with hover affordances (Custom Views docs, "View
  sidebars"). Peek (`Space`) previews without navigating (Custom Views docs).
- **Everything else is the command menu** (`Cmd/Ctrl K`): pages, actions, "Show display
  options", favourites — reachable by name without any visible chrome (Navigating
  Linear; Search docs).

**[Recommended] for sheys-wot chat:** the chat header carries only: back/collapse
affordance, chat title (one line), wot identity (small avatar+name), star (favourite),
and a `…` overflow menu. **Memory / Skills / MCP move out of the header entirely** into
(a) the `…` menu ("Memory", "Skills", "MCP servers" for this wot), (b) the right
context panel toggle (`Cmd/Ctrl I` analogue: wot panel with tabs Memory/Skills/MCP/Jobs
for the active wot), and (c) the command menu. A small quiet count may appear in the
right panel tab, never as header pills. Contextual facts that genuinely belong to the
chat (queued messages, paused-needs-approval, guardian verdicts) stay as inline
timeline notes, per our existing UI contract — not header chrome.

## 4) List/card text wrapping and truncation

Linear publishes no numeric truncation spec in docs. What is documented + observed:

- **Density is controlled by property visibility, not wrapping.** Display options let
  each user choose which properties appear on rows/cards (ID, status, assignee,
  priority, labels, dates…); hidden properties simply don't render (Display options
  docs). Rows stay scannable because the user removed fields, not because text was
  squeezed.
- **Board cards are deliberately incomplete:** "Descriptions are not shown on cards.
  If an issue has many properties, not all properties may have space to be displayed
  on the card. Use `Space`… to peek for more detail, or open the issue" (Board layout
  docs FAQ). Overflow is acceptable because peek/open reveals the full text.
- **[Observed in shipped screenshots]** Dense list rows are single-line with the
  title truncating (ellipsis) while meta (status icon, labels, assignee, date) stays
  pinned right; board card titles wrap within the card.
- Group headers stay **sticky** while scrolling so users always know which group a row
  belongs to (Display options docs: "The grouping header will remain sticky as you
  scroll down").

**[Recommended] rules for sheys-wot** (adopted pattern, ours):

- Sidebar chat/session rows: **1 line, ellipsis** (`overflow hidden; white-space
  nowrap; text-overflow ellipsis; min-width: 0` on the flex text item so the ellipsis
  actually engages), wot tag/count pinned right. Full title in tooltip/`title` and
  visible on the open chat. Never wrap sidebar rows — wrapping is what makes a
  history list eat the viewport (compounds the Settings-push-out bug).
- Chat header title: 1 line ellipsis with `min-width: 0`; star/menu never pushed off.
- Content cards (runs, jobs, skill cards): title wraps to **2 lines then ellipsis**
  (line-clamp), body/meta single-line ellipsis; full text via peek/expand/open.
  One-line helpers in settings rows wrap freely (settings pages can scroll).
- Long unbroken strings (paths, ids, URLs) get `overflow-wrap: anywhere` instead of
  ellipsising mid-token where the user needs the exact value (mono, per local
  linear-base rule: "Mono only for data: ids, branch names…").
- Hierarchy by weight/grey at 13–14px (text-1/2/3), titles ~24px on pages — per local
  `design/linear-base.md`, consistent with observed Linear list rows.

## 5) Where Memory, Skills, MCP, Jobs, Secrets, Settings live (Linear-style IA)

Principle copied from Linear: **primary work in the sidebar, per-team configuration in
settings under "Your teams", workspace features under "Features", dangerous/global
things under "Administration", and transient tools in popovers/panels/command menu.**
Frequent destination → sidebar; configure occasionally → settings page; act in context
→ overflow menu / right panel / command menu.

- **Chats (home):** sidebar scrolling middle, grouped (Favorites on top, then
  recency groups, collapsible). Chat opens in the content pane; header stays clean
  (§3). New chat = the pinned "New Issue" analogue (top row button + `C`-like
  shortcut).
- **Jobs:** a **primary sidebar section** (Linear's Workspace section analogue), because
  jobs/runs need monitoring without entering settings. Collapsed group "Automation":
  Jobs list; a running job shows a single quiet dot/count (Linear's count-or-dot
  choice), not a coloured badge wall. Job detail (runs list, last-30, notes) is a
  content page, Linear project-page style.
- **Memory, Skills, MCP:** **not sidebar primaries, not chat-header pills.** They are
  per-wot configuration → Settings → **Your wots → <wot>** (Memory / Skills / MCP
  pages; summary-first like Linear team settings, detail on click), *plus* contextual
  entry points: the chat `…` menu and the right-hand wot panel (`Cmd/Ctrl I`) tabs,
  and the command menu. Rationale: opened to adjust/inspect occasionally, used
  implicitly by the wot every turn — advertising them in the header taxes every chat
  for an occasional task. Inside a skill/memory page, follow Linear's table rule:
  data-rich rows you can filter/sort, not a card wall.
- **Secrets:** Settings → **Administration → Secrets** only. Infrequent, sensitive,
  host-allowlist management; never a sidebar item, never a header pill. The moment a
  secret is actually needed mid-chat, the existing `secret_requested` inline card is
  the Linear-style transient affordance (materialises when relevant, like Save-view).
  List shows name/shared/hosts/autonomous — never values (vault rules unchanged).
- **Settings:** pinned bottom sidebar row (always visible, §1) + workspace/wot
  switcher menu (Linear's top-left Settings entry) + `Cmd+,`/`G S`. Three paths, one
  of which cannot be scrolled away.
- **Wots themselves:** the switcher row at top (workspace analogue: current wot,
  click to switch, "make default"), and a collapsible "Your wots" sidebar group below
  Chats for multi-wot navigation (Linear's "Your teams"), each expanding to its
  sessions/runs. Non-default wot visits shouldn't permanently clutter: collapsing
  groups + hiding infrequent items behind More (Linear's personalised-sidebar rules)
  keep it calm as wot count grows.

Resulting sidebar (top→bottom):

```
[ Wot switcher ▾ ]        [ + New chat ] [ ⌕ Search ]   ← fixed
Chats            (default home)
★ Favorites                ← scrolls
Chats (recency groups)     ← scrolls; grows forever, harmlessly
Your wots ▸                ← scrolls, collapsible
Automation ▸ Jobs/Runs     ← scrolls, collapsible
─────────────────────────  ← hairline
⚙ Settings      ? Help  ● daemon   ← pinned, flex-shrink: 0
```

## Sources

- Navigating Linear (sidebar order, command menu, shortcuts): https://linear.app/enablement/guides/navigating-linear
- Workspaces (switcher top-left, Settings from workspace name, `O W`): https://linear.app/docs/workspaces
- Personalized sidebar & new settings pages (reorder/hide/More, count-or-dot, Account/Features/Administration/Your teams, team settings summary, table admin lists, notifications by channel): https://linear.app/changelog/2024-12-18-personalized-sidebar
- Settings are not a design failure (settings as teaching surface): https://linear.app/now/settings-are-not-a-design-failure
- Preferences (grouped settings pages: General / Interface and theme / Desktop / Automations): https://linear.app/docs/account-preferences
- Issues (New Issue upper-left, `C`; bulk toolbar at bottom; selection): https://linear.app/docs/creating-issues
- Search (sidebar search button next to New Issue; in-view search top-right, `Esc` clears): https://linear.app/docs/search
- Filters (`F`, filters in URL, active-only chips): https://linear.app/docs/filters
- Display options (top-right button, `Shift V`; properties vs filters; sticky group headers): https://linear.app/docs/display-options
- Board layout (cards omit descriptions/some properties; peek with `Space`): https://linear.app/docs/board-layout
- Custom Views (Save-view icon appears only after a filter; right view sidebar facets; peek): https://linear.app/docs/custom-views
- Favorites (section appears above Your teams after first favourite): https://linear.app/docs/favorites
- Collapsible sidebar (`[` to collapse): https://linear.app/changelog/unpublished-collapsible-sidebar
- Teams (Exploring section for non-member teams; retired teams removed from sidebar): https://linear.app/docs/teams
- Sidebar pattern, layout mechanic only (pinned footer "remains visible regardless of scroll position"): https://uxpatterns.dev/patterns/navigation/sidebar
- Local shey references read: `design/linear-base.md` (surface tiers, 13–14px hierarchy, mono-for-data), `design/ideals.md` (one accent switch/button roles)
