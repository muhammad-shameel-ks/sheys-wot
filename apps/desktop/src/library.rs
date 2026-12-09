//! Memory + Skills pages: per-wot core notes, archival facts, and skills
//! with their background-learning change log. Thin renderers over
//! `list_memory` / `list_skills` replies; every mutation is followed by a
//! re-list (daemon acks are generic, socket order makes this correct).
use crate::*;
use serde_json::Value;

// ------------------------------------------------------------------- model

#[derive(Clone, Debug, Default)]
pub struct MemoryBlock {
    pub name: String,
    pub text: String,
    pub cap_bytes: u32,
    pub shared: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct MemoryFact {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub tags: Vec<String>,
    pub importance: u8,
    pub updated_at_ms: i64,
    pub use_count: u32,
    pub shared: bool,
    pub superseded_by: Option<i64>,
    pub source: Option<String>,
    pub score: Option<f64>,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct HistoryHit {
    pub session: String,
    pub role: String,
    pub text: String,
    pub ts_ms: i64,
}

pub struct MemoryState {
    pub loaded_bot: String,
    pub status: String,
    pub blocks: Vec<MemoryBlock>,
    /// Editor drafts parallel to `blocks`; rebuilt when the bot changes,
    /// resized (preserving unsaved edits) when blocks load.
    pub block_drafts: Vec<TextEdit>,
    pub drafts_for_bot: String,
    pub facts: Vec<MemoryFact>,
    pub history: Vec<HistoryHit>,
    pub stats_active: u32,
    pub stats_superseded: u32,
    pub stats_messages: u32,
    pub stats_undigested: u32,
    pub query: TextEdit,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            loaded_bot: String::new(),
            status: String::new(),
            blocks: Vec::new(),
            block_drafts: Vec::new(),
            drafts_for_bot: String::new(),
            facts: Vec::new(),
            history: Vec::new(),
            stats_active: 0,
            stats_superseded: 0,
            stats_messages: 0,
            stats_undigested: 0,
            query: TextEdit::new(""),
        }
    }
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub body: String,
    pub scope: String,
    pub updated_at_ms: i64,
    pub loads: u32,
    pub wins: u32,
    pub fails: u32,
    pub last_note: Option<String>,
    pub pinned: bool,
    pub stale: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct SkillChange {
    pub id: i64,
    pub bot: String,
    pub name: String,
    pub scope: String,
    pub kind: String,
    pub reverted: bool,
    pub description: String,
    pub body: String,
    pub reason: String,
    pub diff: String,
    pub created_at_ms: i64,
    pub source: Option<String>,
}

#[derive(Default)]
pub struct SkillsState {
    pub loaded_bot: String,
    pub status: String,
    pub skills: Vec<SkillInfo>,
    pub changes: Vec<SkillChange>,
}

#[derive(Default)]
pub struct LibraryState {
    pub memory: MemoryState,
    pub skills: SkillsState,
}

// -------------------------------------------------------------- json helpers

fn field_u32(v: &Value, key: &str) -> u32 {
    get(v, key).as_u64().unwrap_or(0) as u32
}

fn field_i64(v: &Value, key: &str) -> i64 {
    get(v, key).as_i64().unwrap_or(0)
}

fn field_bool(v: &Value, key: &str) -> bool {
    get(v, key).as_bool().unwrap_or(false)
}

fn field_opt_str(v: &Value, key: &str) -> Option<String> {
    get(v, key).as_str().map(|s| s.to_string())
}

fn field_opt_i64(v: &Value, key: &str) -> Option<i64> {
    get(v, key).as_i64()
}

fn field_opt_f64(v: &Value, key: &str) -> Option<f64> {
    get(v, key).as_f64()
}

fn str_array(v: &Value, key: &str) -> Vec<String> {
    get(v, key)
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn toggle_key(s: &mut State, key: &str) {
    if !s.expanded.remove(key) {
        s.expanded.insert(key.to_string());
    }
}

// ------------------------------------------------------------------ refresh

pub fn refresh_memory(s: &mut State) {
    if !s.connected {
        return;
    }
    let bot = s.library.memory.loaded_bot.clone();
    if bot.is_empty() {
        return;
    }
    let q = s.library.memory.query.text.trim().to_string();
    let query: Option<String> = if q.is_empty() { None } else { Some(q) };
    let _ = send_op(
        s,
        serde_json::json!({ "type": "list_memory", "bot": bot, "query": query }),
    );
}

pub fn refresh_skills(s: &mut State) {
    if !s.connected {
        return;
    }
    let bot = s.library.skills.loaded_bot.clone();
    if bot.is_empty() {
        return;
    }
    let _ = send_op(s, serde_json::json!({ "type": "list_skills", "bot": bot }));
}

fn submit_memory_search(st: &mut State, _tx: &mut Tx) {
    refresh_memory(st);
}

// ----------------------------------------------------------------- on open

pub fn memory_on_open(s: &mut State) {
    s.library.memory.loaded_bot = s.display_bot();
    s.library.memory.drafts_for_bot.clear();
    s.library.memory.block_drafts.clear();
    if !s.connected {
        seed_memory_demo(s);
    } else {
        refresh_memory(s);
    }
}

pub fn skills_on_open(s: &mut State) {
    s.library.skills.loaded_bot = s.display_bot();
    if !s.connected {
        seed_skills_demo(s);
    } else {
        refresh_skills(s);
    }
}

// ----------------------------------------------------------------- handlers

pub fn handle_memory(s: &mut State, msg: &Value) -> bool {
    match get_str(msg, "type").as_str() {
        "memory" => {
            let blocks: Vec<MemoryBlock> = get(msg, "blocks")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|b| MemoryBlock {
                            name: get_str(b, "name"),
                            text: get_str(b, "text"),
                            cap_bytes: field_u32(b, "cap_bytes"),
                            shared: field_bool(b, "shared"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let facts: Vec<MemoryFact> = get(msg, "facts")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|f| MemoryFact {
                            id: field_i64(f, "id"),
                            kind: get_str(f, "kind"),
                            text: get_str(f, "text"),
                            tags: str_array(f, "tags"),
                            importance: field_u32(f, "importance") as u8,
                            updated_at_ms: field_i64(f, "updated_at_ms"),
                            use_count: field_u32(f, "use_count"),
                            shared: field_bool(f, "shared"),
                            superseded_by: field_opt_i64(f, "superseded_by"),
                            source: field_opt_str(f, "source"),
                            score: field_opt_f64(f, "score"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let history: Vec<HistoryHit> = get(msg, "history")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|h| HistoryHit {
                            session: get_str(h, "session"),
                            role: get_str(h, "role"),
                            text: get_str(h, "text"),
                            ts_ms: field_i64(h, "ts_ms"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let stats = get(msg, "stats").clone();

            let m = &mut s.library.memory;
            // Drafts: rebuild for a new bot, resize preserving edits otherwise.
            if m.drafts_for_bot != m.loaded_bot || m.block_drafts.is_empty() {
                let bot = m.loaded_bot.clone();
                m.block_drafts = blocks
                    .iter()
                    .map(|b| TextEdit::new(b.text.clone()))
                    .collect();
                m.drafts_for_bot = bot;
            } else {
                while m.block_drafts.len() < blocks.len() {
                    let i = m.block_drafts.len();
                    m.block_drafts.push(TextEdit::new(blocks[i].text.clone()));
                }
                m.block_drafts.truncate(blocks.len());
            }
            m.blocks = blocks;
            m.facts = facts;
            m.history = history;
            m.stats_active = field_u32(&stats, "active");
            m.stats_superseded = field_u32(&stats, "superseded");
            m.stats_messages = field_u32(&stats, "messages");
            m.stats_undigested = field_u32(&stats, "undigested");
            true
        }
        "dreamed" => {
            let report = get(msg, "report").clone();
            s.library.memory.status = format!(
                "Dreamed: +{} added, {} superseded, {} forgotten, {} skills changed, {} digested, {} rejected",
                field_u32(&report, "added"),
                field_u32(&report, "superseded"),
                field_u32(&report, "forgotten"),
                field_u32(&report, "skills_changed"),
                field_u32(&report, "digested"),
                field_u32(&report, "rejected"),
            );
            refresh_memory(s);
            true
        }
        _ => false,
    }
}

pub fn handle_skills(s: &mut State, msg: &Value) -> bool {
    match get_str(msg, "type").as_str() {
        "skills" => {
            let skills: Vec<SkillInfo> = get(msg, "skills")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|k| SkillInfo {
                            name: get_str(k, "name"),
                            description: get_str(k, "description"),
                            body: get_str(k, "body"),
                            scope: get_str(k, "scope"),
                            updated_at_ms: field_i64(k, "updated_at_ms"),
                            loads: field_u32(k, "loads"),
                            wins: field_u32(k, "wins"),
                            fails: field_u32(k, "fails"),
                            last_note: field_opt_str(k, "last_note"),
                            pinned: field_bool(k, "pinned"),
                            stale: field_bool(k, "stale"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let changes: Vec<SkillChange> = get(msg, "changes")
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .map(|ch| SkillChange {
                            id: field_i64(ch, "id"),
                            bot: get_str(ch, "bot"),
                            name: get_str(ch, "name"),
                            scope: get_str(ch, "scope"),
                            kind: get_str(ch, "kind"),
                            reverted: field_bool(ch, "reverted"),
                            description: get_str(ch, "description"),
                            body: get_str(ch, "body"),
                            reason: get_str(ch, "reason"),
                            diff: get_str(ch, "diff"),
                            created_at_ms: field_i64(ch, "created_at_ms"),
                            source: field_opt_str(ch, "source"),
                        })
                        .collect()
                })
                .unwrap_or_default();
            s.library.skills.skills = skills;
            s.library.skills.changes = changes;
            true
        }
        "tidied" => {
            let archived = str_array(msg, "archived");
            let reverted = str_array(msg, "reverted");
            let stale = field_u32(msg, "stale");
            let mut status = format!("Tidied: archived {}, stale {}", archived.len(), stale);
            if !reverted.is_empty() {
                status.push_str(&format!(", {} background edits undone", reverted.len()));
            }
            status.push('.');
            s.library.skills.status = status;
            refresh_skills(s);
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- demo seeds

fn seed_memory_demo(s: &mut State) {
    if s.library.memory.loaded_bot.is_empty() {
        let b = s.display_bot();
        s.library.memory.loaded_bot = b;
    }
    let user_text = "Name: Armand. Timezone: Europe/Paris.\nPrefers morning launches and short, direct updates.";
    let memory_text = "Working on the Pendel Arc launch.\nReviewers care about honest numbers — never round them up.";
    let m = &mut s.library.memory;
    m.blocks = vec![
        MemoryBlock {
            name: "user".into(),
            text: user_text.into(),
            cap_bytes: 8192,
            shared: true,
        },
        MemoryBlock {
            name: "memory".into(),
            text: memory_text.into(),
            cap_bytes: 8192,
            shared: false,
        },
    ];
    m.block_drafts = vec![TextEdit::new(user_text), TextEdit::new(memory_text)];
    m.drafts_for_bot = m.loaded_bot.clone();
    m.facts = vec![
        MemoryFact {
            id: 11,
            kind: "preference".into(),
            text: "Prefers short, direct updates with the numbers up front.".into(),
            tags: vec!["style".into()],
            importance: 4,
            updated_at_ms: 1,
            use_count: 7,
            shared: false,
            superseded_by: None,
            source: Some("dream".into()),
            score: None,
        },
        MemoryFact {
            id: 12,
            kind: "fact".into(),
            text: "Pendel Arc launched on Thursday; launch emails get the most opens at 9 AM."
                .into(),
            tags: vec!["launch".into()],
            importance: 5,
            updated_at_ms: 1,
            use_count: 12,
            shared: true,
            superseded_by: None,
            source: Some("demo-launch".into()),
            score: None,
        },
        MemoryFact {
            id: 9,
            kind: "episode".into(),
            text: "The first launch email draft was too long and had to be cut in half.".into(),
            tags: vec!["launch".into()],
            importance: 2,
            updated_at_ms: 1,
            use_count: 1,
            shared: false,
            superseded_by: Some(12),
            source: None,
            score: None,
        },
    ];
    m.history = vec![HistoryHit {
        session: "demo-launch".into(),
        role: "user".into(),
        text: "schedule it for 9 AM since that's when the last launch email got the most opens"
            .into(),
        ts_ms: 1,
    }];
    m.query.clear();
    m.stats_active = 12;
    m.stats_superseded = 3;
    m.stats_messages = 480;
    m.stats_undigested = 6;
    m.status = "Demo data — wotd not connected.".into();
}

fn seed_skills_demo(s: &mut State) {
    if s.library.skills.loaded_bot.is_empty() {
        let b = s.display_bot();
        s.library.skills.loaded_bot = b;
    }
    let bot = s.library.skills.loaded_bot.clone();
    let launch_body = "1. Check the last launch's open stats.\n2. Pick the best hour.\n3. Schedule and confirm with the user.";
    s.library.skills.skills = vec![
        SkillInfo {
            name: "launch-email".into(),
            description: "Schedule launch emails at the hour that historically got the most opens.".into(),
            body: launch_body.into(),
            scope: "shared".into(),
            updated_at_ms: 1,
            loads: 14,
            wins: 9,
            fails: 1,
            last_note: Some("Subject line was too long on the mobile preview.".into()),
            pinned: true,
            stale: false,
        },
        SkillInfo {
            name: "weekly-digest".into(),
            description: "Summarize the week's numbers into a short digest for the team.".into(),
            body: "Pull churn, signups and revenue, then write three bullets: what moved, why, what next.".into(),
            scope: "wot".into(),
            updated_at_ms: 1,
            loads: 3,
            wins: 0,
            fails: 0,
            last_note: None,
            pinned: false,
            stale: true,
        },
    ];
    s.library.skills.changes = vec![
        SkillChange {
            id: 41,
            bot: bot.clone(),
            name: "launch-email".into(),
            scope: "shared".into(),
            kind: "create".into(),
            reverted: false,
            description: "New skill: schedule launch emails at the best hour.".into(),
            body: launch_body.into(),
            reason: "Worked out a reusable launch-email procedure during the Pendel Arc launch."
                .into(),
            diff: String::new(),
            created_at_ms: 1,
            source: Some("review".into()),
        },
        SkillChange {
            id: 40,
            bot,
            name: "weekly-digest".into(),
            scope: "wot".into(),
            kind: "update".into(),
            reverted: true,
            description: "Tighten the digest format.".into(),
            body: "Pull churn, signups and revenue, then write three bullets.".into(),
            reason: "Background review shortened the digest, but it dropped the revenue line."
                .into(),
            diff:
                "- Write a full paragraph per metric\n+ Three bullets: what moved, why, what next"
                    .into(),
            created_at_ms: 1,
            source: Some("dream".into()),
        },
    ];
    s.library.skills.status = "Demo data — wotd not connected.".into();
}

// ------------------------------------------------------------- view helpers

fn section_label(key: &str, label: &str) -> El {
    text(label.to_string())
        .key(key.to_string())
        .font(body(11.0, 600.0))
        .color(c(MUTED))
}

fn static_tag(key: &str, label: &str, fg: &str, bg: &str) -> El {
    el().key(key.to_string())
        .h(20.0)
        .px(8.0)
        .center()
        .radius(10.0)
        .fill(c(bg))
        .border(1.0, c(BORDER2))
        .child(text(label.to_string()).font(body(10.5, 600.0)).color(c(fg)))
}

fn effective_bot(loaded: &str, s: &State) -> String {
    if loaded.is_empty() {
        s.display_bot()
    } else {
        loaded.to_string()
    }
}

fn bot_chips(s: &State, prefix: &str, active: &str, memory: bool) -> El {
    let mut r = row()
        .key(format!("{prefix}-bots"))
        .w_full()
        .gap(8.0)
        .center_y();
    for b in &s.bots {
        let id = b.id.clone();
        let is_memory = memory;
        r = r.child(mini_pill(
            &format!("{prefix}-bot/{}", b.id),
            &prettify(&b.id),
            active == b.id,
            move |st: &mut State| {
                if is_memory {
                    st.library.memory.loaded_bot = id.clone();
                    st.library.memory.drafts_for_bot.clear();
                    st.library.memory.block_drafts.clear();
                    refresh_memory(st);
                } else {
                    st.library.skills.loaded_bot = id.clone();
                    refresh_skills(st);
                }
            },
        ));
    }
    if s.bots.is_empty() && !active.is_empty() {
        r = r.child(mini_pill(
            &format!("{prefix}-bot/current"),
            &prettify(active),
            true,
            |_st: &mut State| {},
        ));
    }
    r
}

fn block_title(block: &MemoryBlock, bot: &str) -> String {
    let file = format!("{}.md", block.name.to_uppercase());
    match block.name.as_str() {
        "user" => format!("{file} — shared with every wot"),
        "memory" => {
            if block.shared {
                format!("{file} — shared with every wot")
            } else {
                format!("{file} — private to @{bot}")
            }
        }
        _ => {
            if block.shared {
                format!("{file} — shared with every wot")
            } else {
                format!("{file} — private to @{bot}")
            }
        }
    }
}

fn fact_source_label(source: &Option<String>) -> String {
    match source.as_deref() {
        Some("dream") => "dreamed".to_string(),
        Some(_) => "learned in a chat".to_string(),
        None => String::new(),
    }
}

fn change_source_label(ch: &SkillChange) -> String {
    match ch.source.as_deref() {
        Some("dream") => "dream".to_string(),
        Some("review") => "background review".to_string(),
        Some("housekeeping") => "housekeeping".to_string(),
        _ => format!("@{}", ch.bot),
    }
}

// ---------------------------------------------------------------- memory view

fn fact_card(s: &State, f: &MemoryFact, idx: usize) -> El {
    let fid = f.id;
    let superseded = f.superseded_by.is_some();
    let expanded = s.expanded.contains(&format!("mem/{}", f.id));
    let armed = s.expanded.contains(&format!("forget/{}", f.id));
    let body_color = if superseded { TEXT3 } else { TEXT };
    let meta_color = if superseded { MUTED } else { TEXT3 };

    let mut top = row()
        .key(format!("fact-top/{}", f.id))
        .w_full()
        .gap(8.0)
        .center_y();
    top = top.child(static_tag(
        &format!("fact-kind/{}", f.id),
        &f.kind,
        TEXT2,
        SURFACE2,
    ));
    let (stars, star_color) = if f.importance == 0 {
        ("☆☆☆☆☆".to_string(), MUTED)
    } else {
        let n = (f.importance.min(5)) as usize;
        (format!("{}{}", "★".repeat(n), "☆".repeat(5 - n)), AMBER)
    };
    top = top
        .child(
            text(stars)
                .key(format!("fact-stars/{}", f.id))
                .font(body(12.0, 400.0))
                .color(c(star_color)),
        )
        .child(
            text(format!("#{}", f.id))
                .key(format!("fact-id/{}", f.id))
                .font(body(11.5, 400.0))
                .color(c(MUTED)),
        );
    if superseded {
        top = top.child(static_tag(
            &format!("fact-superseded/{}", f.id),
            "superseded",
            AMBER,
            "#2a1f08",
        ));
    }
    if f.shared {
        top = top.child(static_tag(
            &format!("fact-shared/{}", f.id),
            "Shared",
            GREEN_OK,
            "#12251a",
        ));
    }

    let mut meta_parts: Vec<String> = Vec::new();
    if !f.tags.is_empty() {
        meta_parts.push(
            f.tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    meta_parts.push(format!("used \u{d7}{}", f.use_count));
    let source = fact_source_label(&f.source);
    if !source.is_empty() {
        meta_parts.push(source);
    }
    meta_parts.push(if f.shared { "Shared" } else { "Private" }.to_string());
    if let Some(score) = f.score {
        meta_parts.push(format!("score {score:.3}"));
    }

    let mut card = col()
        .key(format!("fact/{}", f.id))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(top)
        .child(
            text(f.text.clone())
                .key(format!("fact-text/{}", f.id))
                .font(body(13.5, 400.0))
                .color(c(body_color))
                .w_full(),
        )
        .child(
            text(meta_parts.join(" · "))
                .key(format!("fact-meta/{}", f.id))
                .font(body(11.5, 400.0))
                .color(c(meta_color))
                .w_full(),
        );

    if expanded {
        let mut detail: Vec<String> = Vec::new();
        if let Some(by) = f.superseded_by {
            detail.push(format!("Replaced by #{by}"));
        }
        if let Some(src) = &f.source {
            detail.push(format!("Source: {src}"));
        }
        if let Some(score) = f.score {
            detail.push(format!("Relevance {score:.3}"));
        }
        detail.push(format!("Used \u{d7}{}", f.use_count));
        card = card.child(
            text(detail.join(" · "))
                .key(format!("fact-detail/{}", f.id))
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .w_full()
                .transition(enter_snap())
                .enter_in_instant(),
        );
    }

    if !superseded {
        let was_shared = f.shared;
        let actions = if armed {
            let cancel_key = format!("forget/{fid}");
            let confirm_key = format!("forget/{fid}");
            row()
                .key(format!("fact-armed/{fid}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text("Forget this memory? It stops being recalled.")
                        .key(format!("fact-armed-text/{fid}"))
                        .font(body(12.0, 400.0))
                        .color(c(RED))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                )
                .child(mini_pill(
                    &format!("fact-forget-confirm/{fid}"),
                    "Confirm forget",
                    false,
                    move |st: &mut State| {
                        st.expanded.remove(&confirm_key);
                        let bot = st.library.memory.loaded_bot.clone();
                        if bot.is_empty() {
                            return;
                        }
                        if st.connected {
                            let _ = send_op(
                                st,
                                serde_json::json!({
                                    "type": "forget_memory", "bot": bot, "id": fid
                                }),
                            );
                        } else {
                            st.library.memory.facts.retain(|x| x.id != fid);
                        }
                        st.library.memory.status = format!("Forgot #{fid}.");
                        refresh_memory(st);
                    },
                ))
                .child(mini_pill(
                    &format!("fact-forget-cancel/{fid}"),
                    "Cancel",
                    false,
                    move |st: &mut State| {
                        st.expanded.remove(&cancel_key);
                    },
                ))
        } else {
            let arm_key = format!("forget/{fid}");
            row()
                .key(format!("fact-actions/{fid}"))
                .w_full()
                .gap(8.0)
                .center_y()
                .child(mini_pill(
                    &format!("fact-share/{fid}"),
                    if was_shared { "Make private" } else { "Share" },
                    false,
                    move |st: &mut State| {
                        let bot = st.library.memory.loaded_bot.clone();
                        if bot.is_empty() {
                            return;
                        }
                        if st.connected {
                            let _ = send_op(
                                st,
                                serde_json::json!({
                                    "type": "move_memory",
                                    "bot": bot,
                                    "id": fid,
                                    "shared": !was_shared,
                                }),
                            );
                        } else if let Some(x) =
                            st.library.memory.facts.iter_mut().find(|x| x.id == fid)
                        {
                            x.shared = !was_shared;
                        }
                        st.library.memory.status = if was_shared {
                            format!("#{fid} is now private.")
                        } else {
                            format!("#{fid} is now shared with every wot.")
                        };
                        refresh_memory(st);
                    },
                ))
                .child(mini_pill(
                    &format!("fact-forget/{fid}"),
                    "Forget",
                    false,
                    move |st: &mut State| {
                        toggle_key(st, &arm_key);
                    },
                ))
        };
        card = card.child(actions);
    }

    let toggle = format!("mem/{fid}");
    card.on_press(move |st: &mut State| {
        toggle_key(st, &toggle);
    })
}

pub fn memory_view(s: &State) -> El {
    let m = &s.library.memory;
    let bot = effective_bot(&m.loaded_bot, s);

    let mut page = col()
        .key("memory-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);

    page = page.child(
        row()
            .key("memory-head")
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                text(format!("@{bot} · Memory"))
                    .key("memory-title")
                    .font(body(20.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(pill_button(
                "memory-dream".into(),
                "Dream now".into(),
                false,
                move |st: &mut State| {
                    let b = st.library.memory.loaded_bot.clone();
                    if b.is_empty() {
                        return;
                    }
                    if st.connected {
                        let _ = send_op(st, serde_json::json!({ "type": "dream", "bot": b }));
                        st.library.memory.status =
                            "Dreaming — reading recent conversations…".into();
                    } else {
                        st.library.memory.status = "Demo — connect wotd to dream.".into();
                    }
                },
            )),
    );

    page = page.child(bot_chips(s, "memory", &bot, true));

    let field = text_input(&m.query, body(13.5, 400.0))
        .key("memory-search")
        .label("Search memories")
        .placeholder("Search memories…", c(TEXT3))
        .color(c(TEXT))
        .align_y(Align::Center)
        .grow(1.0)
        .h(36.0)
        .px(12.0)
        .radius(18.0)
        .fill(c("#1a1a1a"))
        .border(1.0, c(BORDER2))
        .motion(motion::SNAP)
        .on_edit(|st: &mut State| &mut st.library.memory.query)
        .on_submit(submit_memory_search);
    let mut search_row = row()
        .key("memory-search-row")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(field)
        .child(mini_pill(
            "memory-search-btn",
            "Search",
            false,
            |st: &mut State| refresh_memory(st),
        ));
    if !m.query.text.trim().is_empty() {
        search_row = search_row.child(mini_pill(
            "memory-search-clear",
            "Clear",
            false,
            |st: &mut State| {
                st.library.memory.query.clear();
                refresh_memory(st);
            },
        ));
    }
    page = page.child(search_row);

    if !m.status.is_empty() {
        page = page.child(
            text(m.status.clone())
                .key("memory-status")
                .font(body(12.5, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }

    if m.stats_messages > 0 || m.stats_active > 0 || !m.facts.is_empty() {
        page = page.child(
            text(format!(
                "{} memories · {} superseded · {} messages indexed · {} not yet digested",
                m.stats_active, m.stats_superseded, m.stats_messages, m.stats_undigested
            ))
            .key("memory-stats")
            .font(body(12.0, 400.0))
            .color(c(TEXT3))
            .w_full(),
        );
    }

    // ---- core notes
    page = page.child(section_label("memory-notes-head", "Core notes"));
    if m.blocks.is_empty() {
        page = page.child(
            text("No core notes loaded yet.")
                .key("memory-blocks-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    }
    for (idx, block) in m.blocks.iter().enumerate() {
        let title = block_title(block, &bot);
        let file = format!("{}.md", block.name.to_uppercase());
        let draft_len = m
            .block_drafts
            .get(idx)
            .map(|d| d.text.len())
            .unwrap_or(block.text.len());
        let mut head = row()
            .key(format!("block-head/{}", block.name))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(title)
                    .key(format!("block-title/{}", block.name))
                    .font(body(14.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            );
        if block.shared {
            head = head.child(static_tag(
                &format!("block-shared/{}", block.name),
                "Shared",
                GREEN_OK,
                "#12251a",
            ));
        }
        if block.cap_bytes > 0 {
            head = head.child(
                text(format!("{draft_len} / {} bytes", block.cap_bytes))
                    .key(format!("block-count/{}", block.name))
                    .font(body(11.5, 400.0))
                    .color(c(TEXT3)),
            );
        }

        let mut card = col()
            .key(format!("block/{}", block.name))
            .w_full()
            .radius(18.0)
            .fill(c(SURFACE))
            .border(1.0, c(BORDER2))
            .px(16.0)
            .py(14.0)
            .gap(10.0)
            .motion(motion::SNAP)
            .transition(enter_snap())
            .enter_in_instant()
            .enter_delay(idx as f32 * 0.03)
            .child(head);

        if idx < m.block_drafts.len() {
            let field = text_input(&m.block_drafts[idx], body(13.0, 400.0))
                .key(format!("block-input/{}", block.name))
                .label(format!("Core note {}", block.name))
                .placeholder("Core note…", c(TEXT3))
                .color(c(TEXT))
                .w_full()
                .h(120.0)
                .px(12.0)
                .py(10.0)
                .radius(12.0)
                .fill(c("#101010"))
                .border(1.0, c(BORDER2))
                .motion(motion::SNAP)
                .on_edit(move |st: &mut State| &mut st.library.memory.block_drafts[idx]);
            card = card.child(field);
        } else {
            card = card.child(
                text(block.text.clone())
                    .key(format!("block-text/{}", block.name))
                    .font(body(13.0, 400.0))
                    .color(c(TEXT2))
                    .w_full(),
            );
        }

        let name_save = block.name.clone();
        let file_save = file;
        card = card.child(
            row()
                .key(format!("block-actions/{}", block.name))
                .gap(8.0)
                .center_y()
                .child(pill_button(
                    format!("block-save/{}", block.name),
                    "Save".into(),
                    false,
                    move |st: &mut State| {
                        let b = st.library.memory.loaded_bot.clone();
                        if b.is_empty() {
                            return;
                        }
                        let draft = st
                            .library
                            .memory
                            .block_drafts
                            .get(idx)
                            .map(|d| d.text.clone())
                            .unwrap_or_default();
                        if st.connected {
                            let _ = send_op(
                                st,
                                serde_json::json!({
                                    "type": "set_memory_block",
                                    "bot": b,
                                    "block": name_save.clone(),
                                    "text": draft,
                                }),
                            );
                        } else if let Some(bl) = st
                            .library
                            .memory
                            .blocks
                            .iter_mut()
                            .find(|x| x.name == name_save)
                        {
                            bl.text = draft;
                        }
                        st.library.memory.status =
                            format!("{file_save} saved. New sessions will use it.");
                        refresh_memory(st);
                    },
                )),
        );
        page = page.child(card);
    }

    // ---- facts
    page = page.child(section_label("memory-facts-head", "Memories"));
    if m.facts.is_empty() {
        let hint = if m.query.text.trim().is_empty() {
            "No memories yet."
        } else {
            "No matching memories."
        };
        page = page.child(
            text(hint.to_string())
                .key("memory-facts-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    }
    for (idx, f) in m.facts.iter().enumerate() {
        page = page.child(fact_card(s, f, idx));
    }

    // ---- history hits (only returned by the daemon for a query)
    if !m.history.is_empty() {
        page = page.child(section_label("memory-past-head", "From past chats"));
        for (idx, h) in m.history.iter().enumerate() {
            page = page.child(
                col()
                    .key(format!("history/{}/{idx}", h.session))
                    .w_full()
                    .radius(12.0)
                    .fill(c(SURFACE))
                    .border(1.0, c(BORDER2))
                    .px(14.0)
                    .py(11.0)
                    .gap(6.0)
                    .motion(motion::SNAP)
                    .transition(enter_snap())
                    .enter_in_instant()
                    .enter_delay(idx as f32 * 0.03)
                    .child(
                        row()
                            .key(format!("history-head/{}/{idx}", h.session))
                            .w_full()
                            .gap(8.0)
                            .center_y()
                            .child(static_tag(
                                &format!("history-role/{idx}"),
                                &h.role,
                                TEXT2,
                                SURFACE2,
                            ))
                            .child(
                                text(h.session.clone())
                                    .key(format!("history-session/{idx}"))
                                    .font(body(11.5, 400.0))
                                    .color(c(MUTED))
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0)
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(h.text.clone())
                            .key(format!("history-text/{idx}"))
                            .font(body(12.5, 400.0))
                            .color(c(TEXT2))
                            .w_full()
                            .truncate(),
                    ),
            );
        }
    }

    page
}

// ----------------------------------------------------------------- skills view

fn skill_card(s: &State, sk: &SkillInfo, idx: usize) -> El {
    let is_shared = sk.scope == "shared";
    let expanded = s.expanded.contains(&format!("skill/{}", sk.name));
    let armed = s.expanded.contains(&format!("delskill/{}", sk.name));
    let name = sk.name.clone();

    let mut head = row()
        .key(format!("skill-head/{}", sk.name))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(sk.name.clone())
                .key(format!("skill-name/{}", sk.name))
                .font(body(15.0, 600.0))
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if is_shared {
        head = head.child(static_tag(
            &format!("skill-shared/{}", sk.name),
            "Shared",
            GREEN_OK,
            "#12251a",
        ));
    } else {
        head = head.child(static_tag(
            &format!("skill-scope/{}", sk.name),
            "Private",
            TEXT2,
            SURFACE2,
        ));
    }
    if sk.pinned {
        head = head.child(static_tag(
            &format!("skill-pinned/{}", sk.name),
            "Pinned",
            AMBER,
            "#2a1f08",
        ));
    }
    if sk.stale {
        head = head.child(static_tag(
            &format!("skill-stale/{}", sk.name),
            "Stale",
            TEXT3,
            SURFACE2,
        ));
    }

    let mut card = col()
        .key(format!("skill/{}", sk.name))
        .w_full()
        .radius(18.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(16.0)
        .py(14.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(head)
        .child(
            text(sk.description.clone())
                .key(format!("skill-desc/{}", sk.name))
                .font(body(13.0, 400.0))
                .color(c(TEXT2))
                .w_full(),
        )
        .child(
            text(format!(
                "loads {} · wins {} · fails {}",
                sk.loads, sk.wins, sk.fails
            ))
            .key(format!("skill-stats/{}", sk.name))
            .font(body(12.0, 400.0))
            .color(c(TEXT3))
            .w_full(),
        );

    if let Some(note) = &sk.last_note {
        card = card.child(
            text(format!("Last note: {note}"))
                .key(format!("skill-note/{}", sk.name))
                .font(body(12.0, 400.0))
                .color(c(MUTED))
                .w_full(),
        );
    }

    if expanded && !sk.body.is_empty() {
        card = card.child(
            text(sk.body.clone())
                .key(format!("skill-body/{}", sk.name))
                .font(body(12.5, 400.0))
                .color(c(TEXT2))
                .w_full()
                .transition(enter_snap())
                .enter_in_instant(),
        );
    }

    // actions
    let pinned = sk.pinned;
    let nm_pin = name.clone();
    let nm_share = name.clone();
    let nm_del = name.clone();
    let mut actions = row()
        .key(format!("skill-actions/{}", sk.name))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(mini_pill(
            &format!("skill-pin/{}", sk.name),
            if pinned { "Unpin" } else { "Pin" },
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "pin_skill",
                            "bot": bot,
                            "name": nm_pin.clone(),
                            "pinned": !pinned,
                        }),
                    );
                } else if let Some(x) = st
                    .library
                    .skills
                    .skills
                    .iter_mut()
                    .find(|x| x.name == nm_pin)
                {
                    x.pinned = !pinned;
                }
                st.library.skills.status = if pinned {
                    format!("{} is unpinned.", nm_pin)
                } else {
                    format!("{} is pinned.", nm_pin)
                };
                refresh_skills(st);
            },
        ))
        .child(mini_pill(
            &format!("skill-share/{}", sk.name),
            if is_shared { "Make private" } else { "Share" },
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "move_skill",
                            "bot": bot,
                            "name": nm_share.clone(),
                            "shared": !is_shared,
                        }),
                    );
                } else if let Some(x) = st
                    .library
                    .skills
                    .skills
                    .iter_mut()
                    .find(|x| x.name == nm_share)
                {
                    x.scope = if is_shared { "wot" } else { "shared" }.into();
                }
                st.library.skills.status = if is_shared {
                    format!("{nm_share} is now private.")
                } else {
                    format!("{nm_share} is now shared with every wot.")
                };
                refresh_skills(st);
            },
        ));

    if armed {
        let del_key = format!("delskill/{nm_del}");
        let del_key2 = del_key.clone();
        let del_name_key = format!("skill-del-cancel/{nm_del}");
        actions = actions
            .child(
                text(format!("Delete {nm_del}? Kept under skills/.removed/."))
                    .key(format!("skill-del-text/{nm_del}"))
                    .font(body(12.0, 400.0))
                    .color(c(RED))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(mini_pill(
                &format!("skill-del-confirm/{nm_del}"),
                "Confirm delete",
                false,
                move |st: &mut State| {
                    st.expanded.remove(&del_key);
                    let bot = st.library.skills.loaded_bot.clone();
                    if bot.is_empty() {
                        return;
                    }
                    if st.connected {
                        let _ = send_op(
                            st,
                            serde_json::json!({
                                "type": "delete_skill",
                                "bot": bot,
                                "name": nm_del.clone(),
                            }),
                        );
                    } else {
                        st.library
                            .skills
                            .skills
                            .retain(|x| x.name != nm_del.as_str());
                    }
                    st.library.skills.status = format!("Deleted {nm_del}.");
                    refresh_skills(st);
                },
            ))
            .child(mini_pill(
                &del_name_key,
                "Cancel",
                false,
                move |st: &mut State| {
                    st.expanded.remove(&del_key2);
                },
            ));
    } else {
        let arm_key = format!("delskill/{nm_del}");
        actions = actions.child(mini_pill(
            &format!("skill-delete/{nm_del}"),
            "Delete",
            false,
            move |st: &mut State| {
                toggle_key(st, &arm_key);
            },
        ));
    }
    card = card.child(actions);

    let toggle = format!("skill/{name}");
    card.on_press(move |st: &mut State| {
        toggle_key(st, &toggle);
    })
}

fn change_card(s: &State, ch: &SkillChange, idx: usize) -> El {
    let expanded = s.expanded.contains(&format!("change/{}", ch.id));
    let fg = if ch.reverted { MUTED } else { TEXT };
    let sub_fg = if ch.reverted { MUTED } else { TEXT3 };

    let mut head = row()
        .key(format!("change-head/{}", ch.id))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(static_tag(
            &format!("change-kind/{}", ch.id),
            &ch.kind,
            TEXT2,
            SURFACE2,
        ))
        .child(
            text(ch.name.clone())
                .key(format!("change-name/{}", ch.id))
                .font(body(13.5, 600.0))
                .color(c(fg))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if ch.reverted {
        head = head.child(static_tag(
            &format!("change-reverted/{}", ch.id),
            "Reverted",
            MUTED,
            SURFACE2,
        ));
    }
    if ch.scope == "shared" {
        head = head.child(static_tag(
            &format!("change-shared/{}", ch.id),
            "Shared",
            GREEN_OK,
            "#12251a",
        ));
    }
    head = head.child(
        text(change_source_label(ch))
            .key(format!("change-source/{}", ch.id))
            .font(body(11.5, 400.0))
            .color(c(sub_fg)),
    );
    if !ch.reverted {
        let cid = ch.id;
        let cname = ch.name.clone();
        head = head.child(mini_pill(
            &format!("change-revert/{cid}"),
            "Revert",
            false,
            move |st: &mut State| {
                let bot = st.library.skills.loaded_bot.clone();
                if bot.is_empty() {
                    return;
                }
                if st.connected {
                    let _ = send_op(
                        st,
                        serde_json::json!({
                            "type": "revert_skill_change",
                            "bot": bot,
                            "id": cid,
                        }),
                    );
                } else if let Some(x) = st.library.skills.changes.iter_mut().find(|x| x.id == cid) {
                    x.reverted = true;
                }
                st.library.skills.status = format!("Reverted #{cid} ({cname}).");
                refresh_skills(st);
            },
        ));
    }

    let mut card = col()
        .key(format!("change/{}", ch.id))
        .w_full()
        .radius(12.0)
        .fill(c(SURFACE))
        .border(1.0, c(BORDER2))
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .motion(motion::SNAP)
        .transition(enter_snap())
        .enter_in_instant()
        .enter_delay(idx as f32 * 0.03)
        .child(head);

    if !ch.reason.is_empty() {
        card = card.child(
            text(ch.reason.clone())
                .key(format!("change-reason/{}", ch.id))
                .font(body(12.5, 400.0))
                .color(c(sub_fg))
                .w_full()
                .truncate(),
        );
    }

    if expanded {
        if !ch.description.is_empty() {
            card = card.child(
                text(ch.description.clone())
                    .key(format!("change-desc/{}", ch.id))
                    .font(body(12.5, 400.0))
                    .color(c(TEXT2))
                    .w_full()
                    .transition(enter_snap())
                    .enter_in_instant(),
            );
        }
        let body_txt = if !ch.diff.is_empty() {
            ch.diff.clone()
        } else {
            ch.body.clone()
        };
        if !body_txt.is_empty() {
            card = card.child(
                text(body_txt)
                    .key(format!("change-body/{}", ch.id))
                    .font(body(11.5, 400.0).mono())
                    .color(c(TEXT3))
                    .w_full()
                    .transition(enter_snap())
                    .enter_in_instant(),
            );
        }
    }

    let toggle = format!("change/{}", ch.id);
    card.on_press(move |st: &mut State| {
        toggle_key(st, &toggle);
    })
}

pub fn skills_view(s: &State) -> El {
    let k = &s.library.skills;
    let bot = effective_bot(&k.loaded_bot, s);

    let mut page = col()
        .key("skills-page")
        .w_full()
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(14.0);

    page = page.child(
        row()
            .key("skills-head")
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                text(format!("@{bot} · Skills"))
                    .key("skills-title")
                    .font(body(20.0, 600.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(pill_button(
                "skills-tidy".into(),
                "Tidy now".into(),
                false,
                move |st: &mut State| {
                    let b = st.library.skills.loaded_bot.clone();
                    if b.is_empty() {
                        return;
                    }
                    if st.connected {
                        let _ = send_op(st, serde_json::json!({ "type": "tidy_skills", "bot": b }));
                        st.library.skills.status = "Tidying skills…".into();
                    } else {
                        st.library.skills.status = "Demo — connect wotd to tidy.".into();
                    }
                },
            )),
    );

    page = page.child(bot_chips(s, "skills", &bot, false));

    if !k.status.is_empty() {
        page = page.child(
            text(k.status.clone())
                .key("skills-status")
                .font(body(12.5, 400.0))
                .color(c(TEXT2))
                .w_full(),
        );
    }

    page = page.child(section_label("skills-head-label", "Skills"));
    if k.skills.is_empty() {
        page = page.child(
            text("No skills yet. A wot writes one after working out a reusable procedure.")
                .key("skills-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    }
    for (idx, sk) in k.skills.iter().enumerate() {
        page = page.child(skill_card(s, sk, idx));
    }

    page = page.child(section_label("skills-changes-head", "Background learning"));
    page = page.child(
        text(
            "Changes background passes made to skills. Revert one to restore the previous version.",
        )
        .key("skills-changes-explainer")
        .font(body(12.5, 400.0))
        .color(c(TEXT3))
        .w_full(),
    );
    if k.changes.is_empty() {
        page = page.child(
            text("No changes yet.")
                .key("skills-changes-empty")
                .font(body(13.0, 400.0))
                .color(c(TEXT3))
                .w_full(),
        );
    }
    for (idx, ch) in k.changes.iter().enumerate() {
        page = page.child(change_card(s, ch, idx));
    }

    page
}

// ---------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn handle_memory_parses_reply() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "memory",
            "req_id": "r1",
            "blocks": [
                { "name": "user", "text": "Armand, Europe/Paris.", "cap_bytes": 8192, "shared": true },
                { "name": "memory", "text": "Working on Pendel Arc.", "cap_bytes": 8192, "shared": false }
            ],
            "facts": [
                {
                    "id": 7, "kind": "preference", "text": "Prefers short updates.",
                    "tags": ["style"], "importance": 4, "updated_at_ms": 1,
                    "use_count": 3, "shared": false, "superseded_by": null,
                    "source": "dream", "score": null
                }
            ],
            "history": [],
            "stats": { "active": 12, "superseded": 3, "messages": 480, "undigested": 6 }
        });
        assert!(handle_memory(&mut s, &msg));
        let m = &s.library.memory;
        assert_eq!(m.blocks.len(), 2);
        assert_eq!(m.blocks[0].name, "user");
        assert!(m.blocks[0].shared);
        assert_eq!(m.block_drafts.len(), 2);
        assert_eq!(m.block_drafts[0].text, "Armand, Europe/Paris.");
        assert_eq!(m.facts.len(), 1);
        assert_eq!(m.facts[0].id, 7);
        assert_eq!(m.facts[0].kind, "preference");
        assert_eq!(m.stats_active, 12);
        assert_eq!(m.stats_undigested, 6);
    }

    #[test]
    fn handle_memory_dreamed_sets_status() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "dreamed",
            "req_id": "r2",
            "report": {
                "added": 2, "superseded": 1, "forgotten": 0,
                "skills_changed": 1, "digested": 40, "rejected": 3
            }
        });
        assert!(handle_memory(&mut s, &msg));
        assert_eq!(
            s.library.memory.status,
            "Dreamed: +2 added, 1 superseded, 0 forgotten, 1 skills changed, 40 digested, 3 rejected"
        );
    }

    #[test]
    fn handle_skills_parses_reply() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "skills",
            "req_id": "r3",
            "skills": [
                {
                    "name": "launch-email", "description": "Schedule launch emails.",
                    "body": "Pick the best hour.", "scope": "shared",
                    "updated_at_ms": 1, "loads": 14, "wins": 9, "fails": 1,
                    "last_note": null, "pinned": true, "stale": false
                }
            ],
            "changes": [
                {
                    "id": 41, "bot": "launch-bot", "name": "launch-email",
                    "scope": "shared", "kind": "create", "reverted": false,
                    "description": "New skill.", "body": "Pick the best hour.",
                    "reason": "Reusable procedure.", "diff": "",
                    "created_at_ms": 1, "source": "review"
                }
            ]
        });
        assert!(handle_skills(&mut s, &msg));
        let k = &s.library.skills;
        assert_eq!(k.skills.len(), 1);
        assert_eq!(k.skills[0].name, "launch-email");
        assert!(k.skills[0].pinned);
        assert_eq!(k.changes.len(), 1);
        assert_eq!(k.changes[0].id, 41);
        assert!(!k.changes[0].reverted);
    }

    #[test]
    fn handle_skills_tidied_sets_status() {
        let mut s = crate::demo_state();
        let msg = json!({
            "type": "tidied",
            "req_id": "r4",
            "stale": 2,
            "archived": ["old-skill"],
            "reverted": []
        });
        assert!(handle_skills(&mut s, &msg));
        assert_eq!(s.library.skills.status, "Tidied: archived 1, stale 2.");
    }
}
