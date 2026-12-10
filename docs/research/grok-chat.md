# Grok chat vs Grok Bot UI — layout research for sheys-wot

Two different products. Do not merge them:

1. **Grok consumer chat** — `grok.com` chat (signed-in screenshots below).
2. **Grok Bot / agent UI** — the separate persistent-agent app (bot roster, blob avatars, approval cards). xAI's own framing: "Bots are persistent agents… Chats are the conversational interface for working with a Bot" ([Designing Grok Bot, x.ai](https://x.ai/news/designing-grok-bot)).

> Evidence note: consumer-chat claims come from real signed-in screenshots (SaaSUI archive, Nov 2026) and a June 2026 composer teardown. Grok Bot claims come from official docs (`docs.x.ai/grok-bot`) and xAI's design post. **No usable public source was found for Grok Bot's exact bubble alignment or pill-composer geometry** — its docs describe behaviour and cards in text, and the design post's screenshots carry no alt text. Where that applies, it is said plainly below rather than guessed.

---

## 1. Grok consumer chat (grok.com)

### Sidebar

- Top of the left sidebar: collapse-toggle and search icons, then a filled **"＋ New chat"** pill directly under them — new chat is the first, most-prominent action, above everything else ([SaaSUI Grok screens](https://www.saasui.design/application/grok)).
- Below it, in order: **Library**; a "Grok Bot" section with **"＋ Create a bot"**; a "Projects" section with **"＋ New Project"**; then a **Chats** history list (plain text rows, active chat highlighted) that scrolls independently under those fixed actions (same screenshots).
- Bottom of the sidebar: promo/upgrade pill and the account/profile area — settings are reached from the profile/menu end, not the top (same screenshots; Settings screens listed under Account/Appearance/Behavior in the archive).
- Search is also a command palette: "Search or type an action" with tabs (All, Imagine, Apps, Automations, Files), quick actions (New Chat, New Project, New Automation, Open settings) and recent chats ([SaaSUI Grok screens](https://www.saasui.design/application/grok)).

### Message attribution (user vs assistant)

- **User message: right-aligned soft pill/grey bubble** at the right edge of the centred column ("Compare 3 popular SaaS dashboard layouts in a table") ([SaaSUI chat screen](https://www.saasui.design/pattern/chat/grok)).
- **Assistant message: left-aligned, no bubble, no avatar/name row** — full-width text starting at the column's left edge (same screenshot).
- Above the assistant text sits a collapsed reasoning step, **"Thought for 20s ›"** — expandable, timed, shown *before* the answer (same screenshot).
- After the answer: follow-up suggestion chips and quiet copy/feedback actions ([SaaSUI chat screen](https://www.saasui.design/pattern/chat/grok)).
- **Other-bot / third-party messages do not exist in consumer chat.** The only bot surface is the sidebar's "Create a bot" entry into the separate Bot product (screenshot above). There is no centred system-divider style to copy from here — see Grok Bot §2 for inter-bot messages.

### Composer

- One pill at the bottom centre. **Exactly one `+`** on the left; its menu holds Upload a file, Projects, Skills, Add connector, Files. The `+` becomes `×` while open ([SaaSUI attach-menu screen](https://www.saasui.design/application/grok); [AI UX Playground teardown, Jun 2026](https://aiuxplayground.com/teardowns/grok/composer)).
- Right rail: model tier text (**Fast ▾** — Fast/Build/Auto/Expert/Heavy), then mic, then waveform (voice conversation). Send appears as a filled black arrow only once there is text; the trailing slot swaps Mic → Send → Cancel(stop) by state ([AI UX Playground teardown](https://aiuxplayground.com/teardowns/grok/composer); [assistant-ui Grok clone](https://www.assistant-ui.com/examples/grok) — a replica, treat as secondary).
- Attachments and armed skills render as chips *inside* the pill; image shows as a small thumbnail with × and does not break the pill shape ([AI UX Playground teardown](https://aiuxplayground.com/teardowns/grok/composer)).
- Empty state: centred wordmark + pill, no starter chips, no tool pills — "just type" ([AI UX Playground teardown](https://aiuxplayground.com/teardowns/grok/composer)).
- Known Grok mistakes to avoid: mic and waveform icons look identical until tapped; skills labelled by file extension ("docx") not by job; promo pill + connectors banner stack fights the composer ([AI UX Playground teardown](https://aiuxplayground.com/teardowns/grok/composer)).

### New chat / new bot / settings

- New chat: sidebar pill at top (above), plus Cmd/Ctrl+K palette action ([SaaSUI screens](https://www.saasui.design/application/grok)).
- New bot: **only** the "＋ Create a bot" row under its own sidebar section — visually separated from New chat so the two `+` actions never read as duplicates ([SaaSUI home screen](https://www.saasui.design/application/grok)).
- Settings: account menu → Settings dialog with Account, Appearance (incl. Reduce motion toggle), Behavior, Connect Apps, Skills, Automations, Data Controls ([SaaSUI settings screens](https://www.saasui.design/application/grok)). Signed-out grok.com shows a top-right gear/"Settings" button instead ([grok.com, visited live](https://grok.com)).

### Thinking / streaming

- "Thought for 20s ›" collapsed step above the streaming answer (above). Per shey `design/states.md`: show changing text for 5–10s waits, don't leave a bare spinner; per `design/motion.md`: one signature motion, respect reduced motion (Grok exposes a Reduce-motion setting, above).

---

## 2. Grok Bot / agent UI (blob-bot product)

### Sidebar

- The sidebar is a **roster of Bots, not a chat-history list**: "Chats are disposable… pushed down the sidebar… So the main objects in Grok Bot are Bots, not conversations" ([Designing Grok Bot, x.ai](https://x.ai/news/designing-grok-bot)).
- Each roster row answers "who is this / what are they doing / how much do I need to know": avatar (recognisable peripherally), name, last-message preview + time, and state — the sidebar distinguishes **Needs attention** (question/approval/handoff), **Unread activity**, and working/typing ([Designing Grok Bot](https://x.ai/news/designing-grok-bot); [Settings & notifications, docs.x.ai](https://docs.x.ai/grok-bot/settings-and-notifications)).
- Roster organisation: **Pin** bots to the top, group into **sections**, **Hide from sidebar** (hidden bots stay active; restored via "Hidden Bots" at the sidebar bottom) ([Create and manage Bots, docs.x.ai](https://docs.x.ai/grok-bot/bots)).
- Search: Cmd/Ctrl+K palette switches bots/groups, finds prior messages/files/settings; Cmd/Ctrl+Shift+F searches bots; sidebar collapses to icons (Cmd/Ctrl+B), numbers 1–9 jump to bots ([Message and collaborate, docs.x.ai](https://docs.x.ai/grok-bot/chat-and-collaboration)).
- "Connect apps" lives in the sidebar, deliberately outside Settings ([Settings & notifications](https://docs.x.ai/grok-bot/settings-and-notifications)).

### Message attribution (user vs bot vs other bot)

- **User vs bot:** the transcript is one heterogeneous timeline — "conversation, system events, interactive objects, and visualizations share one timeline" — and each Bot has its own persistent identity (name, avatar, label shown at the top of its chat) ([Designing Grok Bot](https://x.ai/news/designing-grok-bot); [bots.md](https://docs.x.ai/grok-bot/bots)). **Exact bubble alignment/colour for Bot messages could not be verified from a public source**; docs say only that an "Accent" setting colours "your 1:1 Bot messages and cards with each Bot's color (Bot color, the default) or… Black" ([Settings & notifications](https://docs.x.ai/grok-bot/settings-and-notifications)) — i.e. Bot messages are tinted per-bot, which is the opposite of sheys-wot's current bug (agent text in a white user bubble).
- **Other bot / handoffs:** bot-to-bot handoffs are *visible in the conversation* as inline events, and system creations appear as cards — e.g. "6 messages with Kenny, Tyler and Jenny", "Created Routine — Morning Briefing", all in the same transcript ([Designing Grok Bot](https://x.ai/news/designing-grok-bot)). Directly: "A Bot can send an asynchronous message to another Bot… You can see the handoff in the conversation" ([chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration)). This is the closest real pattern to sheys-wot's "x messaged you": an inline, labelled event in the thread, not a right-aligned user bubble.
- **Group chats** (2–6 bots): `@Bot` directs a message, Reply directs an answer, bots post and hand off in-thread; bot-to-bot messages sent outside the group show in those bots' own chats, not the group ([chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration)).
- **Approval cards** sit in the transcript in place of a message: proposed operation + inputs, warnings ("This can't be undone"), buttons Allow once / Always allow / Deny; background-raised cards expire after 30 min and show "Expired" ([Approvals, security & privacy, docs.x.ai](https://docs.x.ai/grok-bot/approvals-security-and-privacy)). Draft cards show "Needs approval" with editable body + Send/Discard ([chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration)).

### Composer

- Pill composer with: attach local files/images, **Start voice input** (dictation, Cmd/Ctrl+D), **Start voice chat** (waveform button, shown *only when the composer is empty*), `@` mentions of bots/groups/routines/apps, reply-to-message, reactions, and sending a new instruction while work is in progress (which redirects the turn; "Stop now" ends it) ([chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration)).
- Errors/notices appear *above* the composer under "Notifications", dismissible ([Settings & notifications](https://docs.x.ai/grok-bot/settings-and-notifications)).
- **Not found:** no public source describes Bot composer's exact button layout, plus-menu contents, or pill geometry. The "one `+`" evidence comes from consumer chat (§1), not Bot.

### New bot / new chat / settings

- **New Bot:** the **`+` button at the top of the sidebar** (on a team it opens a menu → "Create a Bot"), or Cmd/Ctrl+N; dialog asks name + avatar shape/colour, then opens that bot's chat ([bots.md](https://docs.x.ai/grok-bot/bots)).
- **New chat:** Cmd/Ctrl+Shift+N via "New chat" in group-chat creation, or Cmd/Ctrl+K → "New group chat" ([chat-and-collaboration](https://docs.x.ai/grok-bot/chat-and-collaboration)). In Bot-land, a new *bot* — not a new chat — is the primary create action.
- **Settings:** account menu (bottom/sidebar end) → Settings, or Cmd/Ctrl+,; panes General/Computer/Vault/Usage & billing/Updates. Per-bot settings are *not* a settings page for personal bots — click the bot's name at the top of the chat (conversation details); behaviour is changed by telling the bot in chat ([Settings & notifications](https://docs.x.ai/grok-bot/settings-and-notifications); [bots.md](https://docs.x.ai/grok-bot/bots)).

### Thinking / working states

- The bot's **avatar itself carries state** — Idle / Working / Waiting / Blocked / Thinking / Done differ by motion, so identity and status are one glyph, not avatar + spinner badge. Hovering shows the current action in words ("Searching the web") because research showed users want reassurance the bot is working and on-track, not three dots ([Designing Grok Bot](https://x.ai/news/designing-grok-bot)). Matches shey `design/motion.md` (signature animation for thinking; calm/reduced-motion variant) and `design/states.md` (changing text over bare spinner for long waits).

---

## Comparison & what to borrow for sheys-wot (Grok mix + Linear)

| | Grok consumer chat | Grok Bot UI | Borrow for sheys-wot |
|---|---|---|---|
| Sidebar organising object | Chat sessions (history list) | Persistent bots (roster) | **Both, sectioned** (Bot): pinned wot roster on top, sections, chats below — like consumer's labelled sections. Linear-style density/quiet rows. |
| New chat | Filled pill at sidebar top | Secondary; new *bot* is primary (`+` top of sidebar, Cmd/Ctrl+N) | Consumer's top pill for quick chat; Bot's distinct `+` row for new wot, in its own section — two creates, two places, never two identical `+`s side by side. |
| User message | Right-aligned grey pill | Not publicly verified | Consumer chat (right pill, user only). |
| Wot message | Left, no bubble, no avatar | Per-bot tinted messages/cards (alignment unverified) | Consumer's no-bubble left text **plus** Bot's per-wot identity: small wot icon/avatar at left, name once per run — never a right-side bubble. |
| Other-bot / system event | Doesn't exist | Inline labelled event/card in the one timeline; handoffs visible | **Bot**: centred/left inline divider card "⟡ <wot> messaged you" with avatar + time, expandable to the relayed text. Solves the white-bubble bug directly. |
| Composer | One pill, one `+` (upload/skills/connectors inside *-menu), model tier right, Mic→Send→Stop in one trailing slot | Pill w/ attach, dictation, voice-chat-only-when-empty, `@` mentions, mid-turn redirect | Consumer chat's one-`+` pill; move Memory/Skills/MCP out of the header into that `+` menu (as chips inside the pill once armed). One trailing slot: Mic ⇄ Send ⇄ Stop. |
| Thinking/streaming | "Thought for 20s ›" collapsed step | Avatar motion = state; hover reveals current action | Bot avatar-motion for wot state + consumer's collapsible timed step for long turns (shey states.md: changing text, reduced-motion fallback). |
| Approvals | n/a | In-transcript cards, expiry labels, who-can-answer in groups | **Bot**: approval/secret cards inline in transcript (already sheys-wot's model), with action + inputs on the card. |
| Settings access | Profile end of sidebar → dialog | Account menu → Settings (Cmd/Ctrl+,); per-bot via name at chat top | Linear/Bot: quiet profile row pinned at sidebar bottom; per-wot settings behind the wot name in the chat header — keeps header pills empty. |
| Search | Cmd/Ctrl+K palette w/ quick actions | Cmd/Ctrl+K palette; Shift+F for bots; 1–9 jump to bots | Both: one palette (chats, wots, actions), keyboard-first (Linear). |

## Recommendation

Build sheys-wot's chat as **Grok Bot's roster-and-transcript model dressed in Grok consumer chat's calm pill composer, on Linear's quiet sidebar density**:

- Sidebar: wot roster (pinned/sections, avatar always visible) → Chats section → profile/settings row pinned at the bottom. New-chat pill at top; new-wot `+` only inside the wots section. *(Bot + consumer chat)*
- Messages: user = right grey pill; wot = left, bubble-free, small wot avatar + name per run; other-wot/system = inline labelled divider card "x messaged you", never a user bubble. *(consumer chat + Bot)*
- Composer: single pill, single `+` opening a menu (attach, Memory, Skills, MCP, …) with armed items as chips inside the pill; model/effort on the right; one trailing Mic/Send/Stop slot; header carries only wot name + status. *(consumer chat)*
- States: thinking shown by the wot avatar's motion plus a collapsible "Thought · 12s" step and hover/expand current-action text. *(Bot + consumer chat; shey motion/states)*

## Sources

- Grok consumer chat screenshots (sidebar, bubbles, Thought step, composer, settings, palette): https://www.saasui.design/application/grok and https://www.saasui.design/pattern/chat/grok
- Grok composer teardown (one `+`, chips inside pill, Mic/Send swap, mistakes to avoid): https://aiuxplayground.com/teardowns/grok/composer
- Grok consumer chat, live signed-out check (gear button, "Add files, skills, and connectors"): https://grok.com
- assistant-ui Grok clone (secondary; replica, not xAI): https://www.assistant-ui.com/examples/grok
- Designing Grok Bot (roster, avatar state motion, heterogeneous transcript, handoff & routine cards): https://x.ai/news/designing-grok-bot
- Grok Bot docs — bots, roster, new-bot `+`: https://docs.x.ai/grok-bot/bots
- Grok Bot docs — messaging, group chats, handoffs, composer actions, shortcuts: https://docs.x.ai/grok-bot/chat-and-collaboration
- Grok Bot docs — approval/draft cards: https://docs.x.ai/grok-bot/approvals-security-and-privacy
- Grok Bot docs — settings placement, per-bot tint, sidebar attention states: https://docs.x.ai/grok-bot/settings-and-notifications
- shey design rules applied: `design/motion.md`, `design/states.md` (via `design/INDEX.md`)
