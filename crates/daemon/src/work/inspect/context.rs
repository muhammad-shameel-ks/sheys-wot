//! What fills a session's context window (read-only).

use std::collections::{BTreeMap, HashMap, VecDeque};

use wot_core::compact;
use wot_core::llm::{ChatMessage, ToolSpec};
use wot_core::settings::Settings;
use wot_core::tools::Tool;
use wot_protocol::{
    BotId, ContextPart, ContextStep, ContextUsage, KIND_WORK, SessionEvent, SessionId,
};

use crate::Daemon;
use crate::daemon::OpError;

const MAX_STEPS: usize = 100;

pub(crate) fn context_usage(daemon: &Daemon, session: SessionId) -> Result<ContextUsage, OpError> {
    let store = daemon.journal.store();
    let (bot, _) = store.session_info(&session)?; // NotFound for an unknown session
    let kind = store.session_kind(&session)?;
    let settings = daemon.settings_snapshot();
    let model = settings.model_or_fallback();
    let window = settings
        .compaction
        .as_ref()
        .and_then(|c| c.window)
        .filter(|w| *w > 0)
        .unwrap_or_else(|| compact::context_window(&model));
    let is_work = kind.as_deref() == Some(KIND_WORK);
    let compact_at = if is_work {
        None
    } else {
        let cfg = settings.compaction_for(&model);
        if cfg.enabled {
            let threshold = cfg.threshold();
            (threshold > 0).then_some(threshold)
        } else {
            None
        }
    };
    let events = store.events_since(&session, 0)?;
    let active_events = wot_core::state::active_view(&events);
    let active = active_events.as_ref();
    let limits = Limits { window, compact_at };
    if is_work {
        Ok(build_work(active, limits))
    } else {
        Ok(build_wot(
            daemon,
            &bot,
            &session,
            kind.as_deref(),
            &settings,
            active,
            limits,
        ))
    }
}

#[derive(Clone, Copy)]
struct Limits {
    window: u64,
    compact_at: Option<u64>,
}

#[derive(Clone)]
struct Part {
    label: String,
    setup: bool,
    tokens: u64,
}

#[derive(Default)]
struct Parts {
    map: BTreeMap<String, Part>,
}

impl Parts {
    fn add(&mut self, key: &str, label: &str, setup: bool, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let key = if key.trim().is_empty() { "other" } else { key };
        let entry = self.map.entry(key.to_owned()).or_insert_with(|| Part {
            label: label.to_owned(),
            setup,
            tokens: 0,
        });
        entry.tokens = entry.tokens.saturating_add(tokens);
    }

    fn add_tool(&mut self, name: &str, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let key = if name.trim().is_empty() {
            "other"
        } else {
            name
        };
        let label = if key == "other" {
            "Other".to_owned()
        } else {
            tool_label(key)
        };
        self.add(key, &label, false, tokens);
    }

    fn raw_sum(&self) -> u64 {
        self.map.values().map(|p| p.tokens).sum()
    }

    fn largest_key(&self) -> String {
        self.map
            .iter()
            .max_by_key(|(_, p)| p.tokens)
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| "other".to_owned())
    }
}

fn tool_label(name: &str) -> String {
    match name {
        "bash" => "Shell".into(),
        "read" => "Read".into(),
        "write" => "Write".into(),
        "edit" => "Edit".into(),
        "grep" | "glob" => "Search".into(),
        "websearch" => "Web search".into(),
        "fetch" => "Fetch".into(),
        "task" | "delegate" => "Sub-agents".into(),
        _ => name.to_owned(),
    }
}

fn build_wot(
    daemon: &Daemon,
    bot: &BotId,
    session: &SessionId,
    kind: Option<&str>,
    settings: &Settings,
    active: &[(u64, SessionEvent)],
    limits: Limits,
) -> ContextUsage {
    let sections = daemon.prompt_sections(bot, session);
    let mut parts = Parts::default();
    let persona_tokens =
        compact::estimate_tokens(sections.persona.len() + sections.workspace.len());
    let skills_tokens = compact::estimate_tokens(sections.skills.len());
    let memory_tokens = compact::estimate_tokens(sections.memory.len());
    let expected_system = compact::estimate_tokens(sections.full.len()) + 4;
    let system_base = compact::estimate_tokens(sections.system.len());
    let system_tokens = system_base.max(
        expected_system.saturating_sub(
            persona_tokens
                .saturating_add(skills_tokens)
                .saturating_add(memory_tokens),
        ),
    );
    parts.add("system", "System", true, system_tokens);
    parts.add("persona", "Persona", true, persona_tokens);
    parts.add("skills", "Skills", true, skills_tokens);
    parts.add("memory", "Memory", true, memory_tokens);

    let (builtin, mcp) = tool_specs(daemon, bot, session, kind, settings);
    let builtin_tokens: u64 = builtin.iter().map(spec_tokens).sum();
    let mcp_tokens: u64 = mcp.iter().map(spec_tokens).sum();
    parts.add("tools", "Tools", true, builtin_tokens);
    parts.add("mcp", "MCP", true, mcp_tokens);

    let messages = wot_core::history::build_messages(&sections.full, active);
    classify_messages(&mut parts, active, &messages);

    let reset = active.iter().rposition(|(_, e)| {
        matches!(
            e,
            SessionEvent::Compacted { .. } | SessionEvent::Shaken { .. }
        )
    });
    let from = reset.map_or(0, |i| i + 1);
    let reported = active[from..].iter().rev().find_map(|(_, e)| match e {
        SessionEvent::Usage { spend, .. } if spend.input_tokens > 0 => Some(spend.input_tokens),
        _ => None,
    });
    let (used, estimated) = match reported {
        Some(input) => (input, false),
        None => (parts.raw_sum(), true),
    };
    let (steps, cache_hit) = build_steps(active, &parts.largest_key());
    let final_parts = finalize_parts(parts, used);
    ContextUsage {
        used,
        window: Some(limits.window),
        compact_at: limits.compact_at,
        cache_hit,
        estimated,
        parts: final_parts,
        steps,
    }
}

fn build_work(active: &[(u64, SessionEvent)], limits: Limits) -> ContextUsage {
    let messages = wot_core::history::build_messages("", active);
    let mut parts = Parts::default();
    classify_messages(&mut parts, active, &messages);
    let raw_sum = parts.raw_sum();
    let reported = active.iter().rev().find_map(|(_, e)| match e {
        SessionEvent::Usage { spend, .. } if spend.input_tokens > 0 => Some(spend.input_tokens),
        _ => None,
    });
    let (used, estimated, final_parts) = match reported {
        Some(target) => {
            if raw_sum < target {
                parts.add("other", "Other", true, target - raw_sum);
            }
            (target, false, finalize_parts(parts, target))
        }
        None => (raw_sum, true, finalize_parts(parts, raw_sum)),
    };
    let fallback = final_parts
        .first()
        .map(|p| p.key.clone())
        .unwrap_or_else(|| "other".to_owned());
    let (steps, cache_hit) = build_steps(active, &fallback);
    ContextUsage {
        used,
        window: Some(limits.window),
        compact_at: limits.compact_at,
        cache_hit,
        estimated,
        parts: final_parts,
        steps,
    }
}

fn classify_messages(parts: &mut Parts, active: &[(u64, SessionEvent)], messages: &[ChatMessage]) {
    let has_summary = active
        .iter()
        .rev()
        .any(|(_, e)| matches!(e, SessionEvent::Compacted { .. }));
    let mut idx = 0usize;
    if messages.first().is_some_and(|m| m.role == "system") {
        idx = 1;
    }
    if has_summary && idx < messages.len() {
        parts.add(
            "summary",
            "Summary",
            false,
            compact::message_tokens(&messages[idx]),
        );
        idx += 1;
    }
    let mut call_tools: HashMap<String, String> = HashMap::new();
    for message in &messages[idx..] {
        match message.role {
            "user" => {
                parts.add(
                    "messages",
                    "Messages",
                    false,
                    compact::message_tokens(message),
                );
            }
            "assistant" => {
                let mt = compact::message_tokens(message);
                match &message.tool_calls {
                    None => parts.add("replies", "Replies", false, mt),
                    Some(calls) if calls.is_empty() => parts.add("replies", "Replies", false, mt),
                    Some(calls) => {
                        let mut calls_sum = 0u64;
                        for call in calls {
                            let tokens = compact::estimate_tokens(
                                call.function.name.len() + call.function.arguments.len(),
                            );
                            calls_sum = calls_sum.saturating_add(tokens);
                            call_tools.insert(call.id.clone(), call.function.name.clone());
                            parts.add_tool(&call.function.name, tokens);
                        }
                        let overhead = mt.saturating_sub(calls_sum);
                        if overhead > 0 {
                            let has_text =
                                message.content.as_deref().is_some_and(|c| !c.is_empty());
                            if has_text || calls.is_empty() {
                                parts.add("replies", "Replies", false, overhead);
                            } else {
                                parts.add_tool(&calls[0].function.name, overhead);
                            }
                        }
                    }
                }
            }
            "tool" => {
                let tokens = compact::message_tokens(message);
                let name = message
                    .tool_call_id
                    .as_deref()
                    .and_then(|id| call_tools.get(id))
                    .cloned();
                match name {
                    Some(name) => parts.add_tool(&name, tokens),
                    None => parts.add("other", "Other", false, tokens),
                }
            }
            _ => {}
        }
    }
    let media: u64 = wot_core::attachments::active_attachments(active)
        .iter()
        .map(|a| wot_core::attachments::media_tokens_estimate(a))
        .sum();
    parts.add("messages", "Messages", false, media);
}

fn tool_specs(
    daemon: &Daemon,
    bot: &BotId,
    _session: &SessionId,
    kind: Option<&str>,
    settings: &Settings,
) -> (Vec<ToolSpec>, Vec<ToolSpec>) {
    use wot_core::mcp::manage::McpManageTool;
    use wot_core::tools::ToolRegistry;
    use wot_core::tools::background::TaskTool;
    use wot_core::tools::delegate::DelegateTool;
    use wot_core::tools::http::HttpTool;
    use wot_core::tools::job::JobTool;
    use wot_core::tools::memory::MemoryTool;
    use wot_core::tools::remote::RemoteTool;
    use wot_core::tools::secret::SecretTool;
    use wot_core::tools::sessions::SessionsTool;
    use wot_core::tools::skill::SkillTool;
    use wot_core::tools::todo::TodoTool;
    use wot_core::tools::websearch::WebSearchTool;
    use wot_core::tools::wots::WotsTool;

    let unattended = matches!(kind, Some("sub" | "job"));
    let is_default = daemon.default_bot() == bot.0;
    let mut tools = ToolRegistry::standard();
    tools = tools.with(Box::new(MemoryTool)).with(Box::new(SkillTool));
    if !unattended {
        tools = tools
            .with(Box::new(JobTool))
            .with(Box::new(TaskTool))
            .with(Box::new(DelegateTool));
    }
    let manage = !unattended && is_default;
    tools = tools.with(Box::new(WotsTool {
        allow_create: manage,
        allow_delete: manage,
        allow_edit: manage,
    }));
    if !unattended && is_default {
        tools = tools.with(Box::new(RemoteTool));
    }
    if !unattended {
        tools = tools.with(Box::new(TodoTool));
    }
    tools = tools.with(Box::new(SessionsTool));
    if !unattended {
        tools = tools.with(Box::new(McpManageTool {
            hub: daemon.mcp.clone(),
            bot: bot.0.clone(),
        }));
    }
    tools = tools.with(Box::new(SecretTool)).with(Box::new(HttpTool));
    if let Some(config) = settings.web_search_config() {
        tools = tools.with(Box::new(WebSearchTool::new(config)));
    }
    let builtin = (*tools.specs()).clone();
    let workspace = daemon.bots.dir(&bot.0);
    let mcp = daemon
        .mcp
        .snapshot_arc(&bot.0)
        .iter()
        .map(|def| {
            wot_core::mcp::tool::McpTool::new(
                def.clone(),
                daemon.mcp.clone(),
                bot.0.clone(),
                workspace.clone(),
            )
            .spec()
        })
        .collect();
    (builtin, mcp)
}

fn spec_tokens(spec: &ToolSpec) -> u64 {
    let wire = serde_json::json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.parameters,
        }
    });
    compact::estimate_tokens(wire.to_string().len())
}

fn add_map(map: &mut BTreeMap<String, u64>, key: &str, tokens: u64) {
    if tokens == 0 {
        return;
    }
    let key = if key.trim().is_empty() { "other" } else { key };
    let entry = map.entry(key.to_owned()).or_default();
    *entry = entry.saturating_add(tokens);
}

fn attribute_event(
    event: &SessionEvent,
    tool_names: &mut HashMap<String, String>,
    added: &mut BTreeMap<String, u64>,
) {
    use SessionEvent as E;
    match event {
        E::UserMessage {
            text, attachments, ..
        } => {
            let chars = wot_core::attachments::with_note(text, attachments).len();
            let tokens = compact::estimate_tokens(chars)
                .saturating_add(4)
                .saturating_add(wot_core::attachments::media_tokens_estimate(attachments));
            add_map(added, "messages", tokens);
        }
        E::SteerReceived { text, .. } => {
            add_map(added, "messages", compact::estimate_tokens(text.len()) + 4);
        }
        E::MemoryRecalled { text, .. } | E::SkillsChanged { text, .. } => {
            add_map(added, "messages", compact::estimate_tokens(text.len()));
        }
        E::ToolCallFinished { call, output, .. } => {
            let name = tool_names
                .get(&call.0)
                .cloned()
                .unwrap_or_else(|| "other".to_owned());
            let tokens = compact::estimate_tokens(output.len()) + 4;
            add_map(added, &name, tokens);
        }
        _ => {}
    }
}

fn build_steps(
    active: &[(u64, SessionEvent)],
    fallback_key: &str,
) -> (Vec<ContextStep>, Option<f32>) {
    let mut steps: VecDeque<ContextStep> = VecDeque::new();
    // Tokens of the prompt for the current call; next holds this response (assistant text and
    // tool-call arguments), which only becomes input at the following call.
    let mut current: BTreeMap<String, u64> = BTreeMap::new();
    let mut next: BTreeMap<String, u64> = BTreeMap::new();
    let mut tool_names: HashMap<String, String> = HashMap::new();
    let mut prev_total: Option<u64> = None;
    let mut cache_hit: Option<f32> = None;
    for (_, event) in active {
        match event {
            SessionEvent::Usage { spend, .. } => {
                let total = spend.input_tokens;
                let step_added = prev_total.map_or(total, |prev| total.saturating_sub(prev));
                let key = current
                    .iter()
                    .filter(|(_, tokens)| **tokens > 0)
                    .max_by_key(|(_, tokens)| **tokens)
                    .map(|(key, _)| key.clone())
                    .unwrap_or_else(|| fallback_key.to_owned());
                if total > 0 {
                    cache_hit = Some(
                        ((spend.cached_tokens as f32 / total as f32) * 100.0).clamp(0.0, 100.0),
                    );
                }
                if steps.len() == MAX_STEPS {
                    steps.pop_front();
                }
                steps.push_back(ContextStep {
                    added: step_added,
                    total,
                    cached: spend.cached_tokens,
                    key,
                });
                prev_total = Some(total);
                current = std::mem::take(&mut next);
            }
            SessionEvent::AssistantTextDelta { text, .. } => {
                add_map(&mut next, "replies", compact::estimate_tokens(text.len()));
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                tool_names.insert(call.0.clone(), tool.clone());
                let args_len = match args {
                    serde_json::Value::String(raw) => raw.len(),
                    value => value.to_string().len(),
                };
                let tokens = compact::estimate_tokens(tool.len() + args_len) + 4;
                let key = if tool.trim().is_empty() {
                    "other"
                } else {
                    tool
                };
                add_map(&mut next, key, tokens);
            }
            other => attribute_event(other, &mut tool_names, &mut current),
        }
    }
    (steps.into_iter().collect(), cache_hit)
}

fn finalize_parts(parts: Parts, used: u64) -> Vec<ContextPart> {
    struct Entry {
        key: String,
        label: String,
        setup: bool,
        tokens: u64,
    }
    let raw_sum = parts.raw_sum();
    if raw_sum == 0 {
        if used > 0 {
            return vec![ContextPart {
                key: "other".into(),
                label: "Other".into(),
                setup: true,
                tokens: used,
            }];
        }
        return Vec::new();
    }
    let mut entries: Vec<Entry> = parts
        .map
        .into_iter()
        .map(|(key, p)| Entry {
            key,
            label: p.label,
            setup: p.setup,
            tokens: p.tokens,
        })
        .collect();
    if raw_sum != used {
        let mut scaled: Vec<(u64, u64, u64)> = Vec::with_capacity(entries.len());
        let mut total = 0u64;
        for entry in &entries {
            let numerator = (entry.tokens as u128) * (used as u128);
            let base = (numerator / raw_sum as u128) as u64;
            let remainder = (numerator % raw_sum as u128) as u64;
            total = total.saturating_add(base);
            scaled.push((base, remainder, entry.tokens));
        }
        let leftover = used.saturating_sub(total) as usize;
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by(|&a, &b| {
            scaled[b]
                .1
                .cmp(&scaled[a].1)
                .then_with(|| scaled[b].2.cmp(&scaled[a].2))
                .then_with(|| entries[a].key.cmp(&entries[b].key))
        });
        for &i in order.iter().take(leftover) {
            scaled[i].0 = scaled[i].0.saturating_add(1);
        }
        for (i, entry) in entries.iter_mut().enumerate() {
            entry.tokens = scaled[i].0;
        }
    }
    let mut out: Vec<ContextPart> = entries
        .into_iter()
        .filter(|e| e.tokens > 0)
        .map(|e| ContextPart {
            key: e.key,
            label: e.label,
            setup: e.setup,
            tokens: e.tokens,
        })
        .collect();
    out.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.key.cmp(&b.key)));
    out
}
