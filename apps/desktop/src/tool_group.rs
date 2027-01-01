//! Grouped tool activity: natural-language summary, step rows and the
//! expanded group body (interleaved assistant text, steps, vertical rail).
//!
//! Pure derivations (tool meta, summary wording, grouping ranges) live at
//! the top and are unit tested; the view builders at the bottom read the
//! poll-precomputed `ToolCache` (meta/summary/groups) so no arguments are
//! parsed and no transcript is rescanned per frame.

use crate::{R_CONTROL, R_INNER};
use std::collections::{HashMap, HashSet};

use rune::tok::motion;
use rune::{
    Color, Easing, El, LoopSpec, Spring, SpringPair, TextStyle, Transition, col, el, memo, row,
    text,
};

use crate::{
    BORDER2, Item, RED, SURFACE, SURFACE2, Session, State, TEXT, TEXT2, TEXT3, body, c,
    cached_executing_tool_index, fnv_mix, fnv_str, host_of_url, icons, lower_words, markdown, pane,
    prettify, tool_args_of, tool_detail, tool_name_of, window_rel_idx,
};

/// Maximum clauses in a group summary. Anything beyond folds into
/// "used N other tools" so the line stays one readable sentence.
pub(crate) const SUMMARY_PART_MAX: usize = 5;
const STEP_ARG_MAX: usize = 120;
const SHEEN_BAND: f32 = 96.0;
const SHEEN_SPEED: f32 = 150.0;

const COUNT_SPRING: Spring = motion::SNAP;
const COUNT_SPRING_PAIR: SpringPair = motion::pair::SNAP;

/// Tool kind: one drawn step icon and one summary category per kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ToolKind {
    Command,
    Read,
    Edit,
    Create,
    Search,
    WebSearch,
    Fetch,
    Memory,
    Skill,
    SubAgent,
    Job,
    Secret,
    Mcp,
    Other,
}

impl ToolKind {
    pub(crate) fn icon(self) -> icons::Icon {
        match self {
            Self::Command => icons::Icon::Terminal,
            Self::Read => icons::Icon::FileText,
            Self::Edit => icons::Icon::Pencil,
            Self::Create => icons::Icon::FilePlus,
            Self::Search => icons::Icon::Search,
            Self::WebSearch => icons::Icon::Globe,
            Self::Fetch => icons::Icon::CloudDownload,
            Self::Memory => icons::Icon::Brain,
            Self::Skill => icons::Icon::Sparkles,
            Self::SubAgent => icons::Icon::Bot,
            Self::Job => icons::Icon::Clock,
            Self::Secret => icons::Icon::KeyRound,
            Self::Mcp => icons::Icon::Plug,
            Self::Other => icons::Icon::Layers,
        }
    }

    fn summary_kind(self) -> SummaryKind {
        match self {
            Self::Command => SummaryKind::Commands,
            Self::Read => SummaryKind::ReadFiles,
            Self::Edit => SummaryKind::EditedFiles,
            Self::Create => SummaryKind::CreatedFiles,
            Self::Search => SummaryKind::Searches,
            Self::WebSearch => SummaryKind::WebSearch,
            Self::Fetch => SummaryKind::FetchedPages,
            Self::Memory => SummaryKind::Memory,
            Self::Skill => SummaryKind::Skills,
            Self::SubAgent => SummaryKind::SubAgents,
            Self::Mcp => SummaryKind::Mcp,
            Self::Job | Self::Secret | Self::Other => SummaryKind::Other,
        }
    }
}

/// Fold-time/poll-cached metadata for one tool call: its kind (icon +
/// summary bucket), human step name and main argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ToolMeta {
    pub kind: ToolKind,
    pub name: String,
    pub arg: String,
    /// File path (for distinct-file counts in the summary) when known.
    pub file: Option<String>,
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(ch) => ch.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        one.to_string()
    } else {
        many.to_string()
    }
}

/// Comma-grouped decimal count (`1000` → `1,000`).
pub(crate) fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let first = digits.len() % 3;
    if first > 0 {
        out.push_str(&digits[..first]);
    }
    let mut i = first;
    while i < digits.len() {
        if !out.is_empty() {
            out.push(',');
        }
        out.push_str(&digits[i..i + 3]);
        i += 3;
    }
    out
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bounded_arg(text: &str) -> String {
    let collapsed = collapse_spaces(text);
    if collapsed.chars().count() > STEP_ARG_MAX {
        collapsed.chars().take(STEP_ARG_MAX).collect()
    } else {
        collapsed
    }
}

fn mcp_step_name(tool: &str) -> String {
    let namespaced = tool.strip_prefix("mcp__").unwrap_or(tool);
    let mut parts = namespaced.split("__").filter(|part| !part.is_empty());
    let server = parts.next().unwrap_or("");
    let rest: Vec<String> = parts
        .map(lower_words)
        .filter(|part| !part.is_empty())
        .collect();
    let mut out = prettify(server);
    for part in rest {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&part);
    }
    capitalize_first(&out)
}

fn first_string_arg(parsed: &Option<serde_json::Value>, fields: &[&str]) -> Option<String> {
    let value = parsed.as_ref()?;
    match value {
        serde_json::Value::Object(map) => {
            for field in fields {
                if let Some(serde_json::Value::String(s)) = map.get(*field) {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
            None
        }
        serde_json::Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

fn any_string_arg(parsed: &Option<serde_json::Value>) -> Option<String> {
    match parsed.as_ref()? {
        serde_json::Value::Object(map) => map.values().find_map(|v| match v {
            serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            _ => None,
        }),
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// Derive tool kind, step name and main argument from a folded tool label
/// (`"{tool} {args}"`). Pure; called once per call at poll cache build.
pub(crate) fn tool_meta(label: &str) -> ToolMeta {
    let tool = tool_name_of(label);
    let args = tool_args_of(label);
    let trimmed = args.trim();
    let parsed: Option<serde_json::Value> = if trimmed.is_empty() {
        None
    } else {
        serde_json::from_str(trimmed).ok()
    };
    let bare: Option<String> = match &parsed {
        Some(serde_json::Value::String(s)) => {
            let s = s.trim();
            (!s.is_empty()).then(|| s.to_string())
        }
        Some(_) => None,
        None if !trimmed.is_empty() && !trimmed.starts_with('{') && !trimmed.starts_with('[') => {
            Some(trimmed.to_string())
        }
        None => None,
    };
    let field = |fields: &[&str]| first_string_arg(&parsed, fields);
    let path = field(&["path", "file", "filename", "file_path", "filepath"]).or_else(|| {
        bare.as_deref()
            .filter(|t| !t.chars().any(char::is_whitespace))
            .map(str::to_string)
    });
    let action = field(&["action", "op", "mode"]).unwrap_or_default();
    let kind = match tool {
        "bash" | "shell" => ToolKind::Command,
        "read" => ToolKind::Read,
        "write" => ToolKind::Create,
        "edit" | "patch" => ToolKind::Edit,
        "glob" | "grep" | "search" | "find" | "search_files" | "find_files" | "list" | "ls" => {
            ToolKind::Search
        }
        "websearch" | "web_search" | "websearch_tool" => ToolKind::WebSearch,
        "http" | "fetch" | "web_fetch" | "webfetch" => ToolKind::Fetch,
        "memory" => ToolKind::Memory,
        "skill" => ToolKind::Skill,
        "delegate" | "subagent" | "agent" => ToolKind::SubAgent,
        "job" => ToolKind::Job,
        "secret" | "secret_request" | "request_secret" => ToolKind::Secret,
        _ if tool.starts_with("mcp__") => ToolKind::Mcp,
        _ => ToolKind::Other,
    };
    let name = match tool {
        "" => "Tool".to_string(),
        "bash" | "shell" => "Shell".to_string(),
        "read" => "Read".to_string(),
        "write" => "Write".to_string(),
        "edit" | "patch" => "Edit".to_string(),
        "glob" | "grep" | "search" | "find" | "search_files" | "find_files" | "list" | "ls" => {
            "Search".to_string()
        }
        "websearch" | "web_search" | "websearch_tool" => "Web search".to_string(),
        "http" | "fetch" | "web_fetch" | "webfetch" => "Fetch".to_string(),
        "memory" => "Memory".to_string(),
        "skill" => "Skill".to_string(),
        "delegate" | "subagent" | "agent" => "Delegate".to_string(),
        "job" => "Job".to_string(),
        "secret" | "secret_request" | "request_secret" => "Secret".to_string(),
        "task" => "Background task".to_string(),
        "todo" => "Todo".to_string(),
        "react" => "Reaction".to_string(),
        "remote" => "Remote".to_string(),
        "wots" => "Wots".to_string(),
        "sessions" => "Sessions".to_string(),
        _ if tool.contains("__") => mcp_step_name(tool),
        _ => capitalize_first(&lower_words(tool)),
    };
    let arg = match kind {
        ToolKind::Command => {
            let command = field(&["command", "cmd", "script"])
                .or_else(|| bare.clone())
                .unwrap_or_default();
            let first_line = command.lines().next().unwrap_or("");
            bounded_arg(first_line)
        }
        ToolKind::Read | ToolKind::Edit | ToolKind::Create => {
            path.as_deref().map(bounded_arg).unwrap_or_default()
        }
        ToolKind::Search => field(&["pattern", "query", "glob", "path", "q"])
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::WebSearch => field(&["query", "q"])
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::Fetch => {
            let raw = field(&["url", "host", "endpoint"])
                .or_else(|| bare.clone())
                .unwrap_or_default();
            let host = host_of_url(&raw);
            let shown = if raw.contains("://") {
                raw
            } else {
                host.unwrap_or(raw)
            };
            bounded_arg(&shown)
        }
        ToolKind::Memory => field(&["query", "text", "name", "block"])
            .or_else(|| (!action.is_empty()).then(|| action.clone()))
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::Skill => field(&["name", "skill", "skill_name"])
            .or_else(|| (!action.is_empty()).then(|| action.clone()))
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::SubAgent => field(&["name", "task", "bot", "to", "agent", "target"])
            .or_else(|| (!action.is_empty()).then(|| action.clone()))
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::Job => field(&["name", "job", "title", "task"])
            .or_else(|| (!action.is_empty()).then(|| action.clone()))
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::Secret => field(&["name"])
            .or_else(|| (!action.is_empty()).then(|| action.clone()))
            .or_else(|| bare.clone())
            .map(|v| bounded_arg(&v))
            .unwrap_or_default(),
        ToolKind::Mcp => field(&[
            "query", "q", "path", "file", "url", "name", "id", "command", "text", "message",
            "prompt",
        ])
        .or_else(|| any_string_arg(&parsed))
        .or_else(|| bare.clone())
        .map(|v| bounded_arg(&v))
        .unwrap_or_default(),
        ToolKind::Other => {
            let raw = match tool {
                "react" => field(&["emoji"]),
                "todo" => parsed.as_ref().and_then(|v| {
                    v.get("todos")
                        .and_then(|t| t.as_array())
                        .and_then(|a| a.first())
                        .and_then(|t| t.get("text"))
                        .and_then(|t| t.as_str())
                        .map(str::to_string)
                }),
                "task" => field(&["id"]).or_else(|| (!action.is_empty()).then(|| action.clone())),
                "wots" | "sessions" => field(&["name", "query", "pattern", "session", "id"])
                    .or_else(|| (!action.is_empty()).then(|| action.clone())),
                _ => (!action.is_empty())
                    .then(|| action.clone())
                    .or_else(|| any_string_arg(&parsed)),
            };
            raw.or_else(|| bare.clone())
                .map(|v| bounded_arg(&v))
                .unwrap_or_default()
        }
    };
    let file = matches!(kind, ToolKind::Read | ToolKind::Edit)
        .then(|| path.clone())
        .flatten()
        .filter(|p| !p.trim().is_empty());
    ToolMeta {
        kind,
        name,
        arg,
        file,
    }
}

// ------------------------------------------------------------- summary

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SummaryKind {
    Commands,
    ReadFiles,
    EditedFiles,
    CreatedFiles,
    Searches,
    WebSearch,
    FetchedPages,
    Memory,
    Skills,
    SubAgents,
    Mcp,
    Other,
}

impl SummaryKind {
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::ReadFiles => "read",
            Self::EditedFiles => "edited",
            Self::CreatedFiles => "created",
            Self::Searches => "searched",
            Self::WebSearch => "web",
            Self::FetchedPages => "fetched",
            Self::Memory => "memory",
            Self::Skills => "skills",
            Self::SubAgents => "subagents",
            Self::Mcp => "mcp",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SummaryPart {
    pub kind: SummaryKind,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupSummary {
    pub parts: Vec<SummaryPart>,
    pub failed: usize,
    pub text: String,
}

/// One step feeding the summary.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SummaryStep<'a> {
    pub kind: ToolKind,
    pub file: Option<&'a str>,
    pub ok: Option<bool>,
}

fn summary_clause(kind: SummaryKind, count: u64) -> String {
    let n = format_count(count);
    match kind {
        SummaryKind::Commands => {
            format!("ran {n} {}", plural(count, "command", "commands"))
        }
        SummaryKind::ReadFiles => format!("read {n} {}", plural(count, "file", "files")),
        SummaryKind::EditedFiles => format!("edited {n} {}", plural(count, "file", "files")),
        SummaryKind::CreatedFiles => format!("created {n} {}", plural(count, "file", "files")),
        SummaryKind::Searches => format!("searched {n} {}", plural(count, "time", "times")),
        SummaryKind::WebSearch => "searched the web".to_string(),
        SummaryKind::FetchedPages => format!("fetched {n} {}", plural(count, "page", "pages")),
        SummaryKind::Memory => "used memory".to_string(),
        SummaryKind::Skills => format!("loaded {n} {}", plural(count, "skill", "skills")),
        SummaryKind::SubAgents => {
            format!("started {n} {}", plural(count, "sub-agent", "sub-agents"))
        }
        SummaryKind::Mcp => format!("used {n} {}", plural(count, "MCP tool", "MCP tools")),
        SummaryKind::Other => format!("used {n} {}", plural(count, "other tool", "other tools")),
    }
}

/// Count steps by category in first-appearance order, with natural joining,
/// pluralisation, distinct-file counting for read/edit and a sensible cap
/// folding overflow into "used N other tools".
pub(crate) fn summarize<'a>(steps: impl IntoIterator<Item = SummaryStep<'a>>) -> GroupSummary {
    let mut order: Vec<SummaryKind> = Vec::new();
    let mut counts: HashMap<SummaryKind, u64> = HashMap::new();
    let mut files: HashMap<SummaryKind, HashSet<String>> = HashMap::new();
    let mut failed = 0usize;
    for step in steps {
        if step.ok == Some(false) {
            failed += 1;
        }
        let sk = step.kind.summary_kind();
        if !counts.contains_key(&sk) {
            order.push(sk);
        }
        match sk {
            SummaryKind::ReadFiles | SummaryKind::EditedFiles => {
                let known = step
                    .file
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                    .map(str::to_string);
                match known {
                    Some(path) => {
                        if files.entry(sk).or_default().insert(path) {
                            *counts.entry(sk).or_insert(0) += 1;
                        }
                    }
                    None => *counts.entry(sk).or_insert(0) += 1,
                }
            }
            _ => *counts.entry(sk).or_insert(0) += 1,
        }
    }
    let mut parts: Vec<SummaryPart> = order
        .iter()
        .map(|&kind| SummaryPart {
            kind,
            count: counts.get(&kind).copied().unwrap_or(0),
        })
        .collect();
    if parts.len() > SUMMARY_PART_MAX {
        let keep = SUMMARY_PART_MAX - 1;
        let folded: u64 = parts[keep..].iter().map(|p| p.count).sum();
        parts.truncate(keep);
        if let Some(other) = parts.iter_mut().find(|p| p.kind == SummaryKind::Other) {
            other.count += folded;
        } else {
            parts.push(SummaryPart {
                kind: SummaryKind::Other,
                count: folded,
            });
        }
    }
    let clauses: Vec<String> = parts
        .iter()
        .map(|p| summary_clause(p.kind, p.count))
        .collect();
    let mut joined = String::new();
    let n = clauses.len();
    for (i, clause) in clauses.iter().enumerate() {
        if i > 0 {
            if i + 1 == n {
                joined.push_str(if n == 2 { " and " } else { ", and " });
            } else {
                joined.push_str(", ");
            }
        }
        joined.push_str(clause);
    }
    GroupSummary {
        parts,
        failed,
        text: capitalize_first(&joined),
    }
}

/// Convenience wrapper for tests/builders from raw tool labels.
#[cfg(test)]
pub(crate) fn summarize_labels(labels: &[&str], failed: usize) -> GroupSummary {
    let metas: Vec<ToolMeta> = labels.iter().map(|label| tool_meta(label)).collect();
    let mut summary = summarize(metas.iter().enumerate().map(|(i, m)| SummaryStep {
        kind: m.kind,
        file: m.file.as_deref(),
        ok: if i < failed { Some(false) } else { None },
    }));
    summary.failed = failed;
    summary
}

/// Previous rendered summary for one group (for live increase detection).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SummaryShown {
    pub seq: u64,
    pub parts: Vec<SummaryPart>,
    /// The count roll in progress: the parts it started from and its start on
    /// the poll clock. A fast tool finishes (and re-renders the row) within a
    /// few ms, so the roll must outlive the render that started it.
    pub roll: Option<(Vec<SummaryPart>, f64)>,
}

/// How long a render keeps the rolling digits mounted: the slide plus a few frames.
const ROLL_HOLD_SECS: f64 = motion::SNAP.duration as f64 + 0.05;

// ------------------------------------------------------------- grouping

#[derive(Clone, Debug)]
pub(crate) struct GroupInfo {
    /// First item (always a tool) of the full group, possibly before the
    /// transcript window start; its key keys the group stably.
    pub full_start: usize,
    /// First visible item rendered for this group.
    pub render_start: usize,
    /// Exclusive end (after the last tool of the group).
    pub end: usize,
    pub first_key: String,
    pub summary: GroupSummary,
}

/// Compute the visible activity groups for `ses` (cache and fallback).
/// A group may start before `visible_from`: the key still comes from the
/// full group's first tool, while summary and steps only cover the loaded
/// window.
pub(crate) fn window_groups(
    ses: &Session,
    approval_calls: &HashSet<String>,
    meta: &HashMap<String, ToolMeta>,
) -> HashMap<usize, GroupInfo> {
    let vis = crate::window_from(ses);
    let items = &ses.items;
    let mut groups = HashMap::new();
    if vis >= items.len() {
        return groups;
    }
    let first_in_group = matches!(&items[vis], Item::Assistant { .. })
        || crate::tool_is_groupable(&items[vis], approval_calls);
    let mut scan_start = vis;
    if first_in_group {
        while scan_start > 0 {
            let prev = &items[scan_start - 1];
            match prev {
                Item::Assistant { .. } => scan_start -= 1,
                Item::Tool { .. } if crate::tool_is_groupable(prev, approval_calls) => {
                    scan_start -= 1
                }
                _ => break,
            }
        }
    }
    for (a, b) in crate::tool_activity_ranges(&items[scan_start..], approval_calls) {
        let full_start = scan_start + a;
        let end = scan_start + b;
        if end <= vis {
            continue;
        }
        let render_start = full_start.max(vis);
        let first_key = items[full_start].key().to_string();
        let mut metas: Vec<ToolMeta> = Vec::new();
        let mut oks: Vec<Option<bool>> = Vec::new();
        for it in &items[render_start..end] {
            if let Item::Tool {
                call, label, ok, ..
            } = it
            {
                let m = meta.get(call).cloned().unwrap_or_else(|| tool_meta(label));
                metas.push(m);
                oks.push(*ok);
            }
        }
        let summary = summarize(
            metas
                .iter()
                .zip(oks.iter().copied())
                .map(|(m, ok)| SummaryStep {
                    kind: m.kind,
                    file: m.file.as_deref(),
                    ok,
                }),
        );
        groups.insert(
            render_start,
            GroupInfo {
                full_start,
                render_start,
                end,
                first_key,
                summary,
            },
        );
    }
    groups
}

/// First tool key of the trailing group run ending at the last item (used
/// by the live fold to tag count animations).
pub(crate) fn trailing_group_first_key(
    items: &[Item],
    approval_calls: &HashSet<String>,
) -> Option<String> {
    let mut first = None;
    for item in items.iter().rev() {
        match item {
            Item::Assistant { .. } => continue,
            Item::Tool { key, .. } if crate::tool_is_groupable(item, approval_calls) => {
                first = Some(key.clone());
            }
            _ => break,
        }
    }
    first
}

// ------------------------------------------------------------- rendering

fn tool_meta_for<'a>(ses: &'a Session, call: &str, label: &str) -> std::borrow::Cow<'a, ToolMeta> {
    if let Some(meta) = ses
        .tool_cache
        .as_ref()
        .and_then(|c| c.meta_by_call.get(call))
    {
        std::borrow::Cow::Borrowed(meta)
    } else {
        std::borrow::Cow::Owned(tool_meta(label))
    }
}

/// One expanded tool step: muted kind icon, human step name and dimmed,
/// truncated main argument, plus a small red mark when it failed.
pub(crate) fn tool_step_view(s: &State, ses: &Session, item: &Item, idx: usize) -> El {
    let (key, call, label, ok, output, diff, guardian) = match item {
        Item::Tool {
            key,
            call,
            label,
            ok,
            output,
            diff,
            guardian,
            ..
        } => (key, call, label, ok, output, diff, guardian),
        _ => return el().key("tool-step-empty").size(16.0, 16.0).shrink(),
    };
    let meta = tool_meta_for(ses, call, label);
    let expanded = s.expanded.contains(key);
    let stale = ok.is_none() && !crate::tool_pending_live(ses, idx);
    let failed = *ok == Some(false);
    let label_text = if meta.arg.is_empty() {
        meta.name.clone()
    } else {
        format!("{} {}", meta.name, meta.arg)
    };
    let accessible = if failed {
        format!("{label_text}, failed")
    } else {
        label_text.clone()
    };
    let mut header = row()
        .key(format!("tool-step/{call}"))
        .role("button")
        .label(accessible)
        .w_full()
        .h(24.0 * crate::theme::text_scale())
        .gap(8.0)
        .center_y()
        .preserve_focus_on_press(true)
        .on_press({
            let toggle = key.clone();
            pane::press(move |st: &mut State| {
                crate::toggle_expanded_key(st, &toggle);
            })
        })
        .child(
            el().key(format!("tool-glyph/{call}"))
                .size(16.0, 16.0)
                .shrink_by(0.0)
                .center()
                .child(icons::icon(
                    &format!("tool-kind/{call}"),
                    meta.kind.icon(),
                    16.0,
                    c(TEXT3),
                )),
        )
        .child(
            text(meta.name.clone())
                .key(format!("tool-step-name/{call}"))
                .font(body(13.5, 500.0))
                .color(c(TEXT2))
                .max_w(280.0 * crate::theme::text_scale())
                .truncate()
                // After `truncate`, which makes it shrinkable: only the argument gives way.
                .shrink_by(0.0),
        );
    if !meta.arg.is_empty() {
        header = header.child(
            text(meta.arg.clone())
                .key(format!("tool-step-arg/{call}"))
                .font(body(13.5, 400.0))
                .color(c(TEXT3))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }
    if failed {
        header = header.child(
            el().key(format!("tool-fail/{call}"))
                .size(12.0, 12.0)
                .shrink()
                .center()
                .help("Failed")
                .a11y_hidden()
                .child(icons::icon(
                    &format!("tool-fail-icon/{call}"),
                    icons::Icon::X,
                    12.0,
                    c(RED),
                )),
        );
    }
    header = header.child(el().key(format!("tool-step-spacer/{call}")).grow(1.0));
    let mut step = col()
        .key(key.clone())
        .w_full()
        .motion(motion::REFLOW)
        .transition(crate::enter_snap())
        .enter_in_instant()
        .enter_delay((window_rel_idx(ses, idx) % 5) as f32 * 0.03)
        .child(header);
    if expanded {
        let tool_name = tool_name_of(label);
        let status_line = match *ok {
            None if stale => "Stopped",
            None => "Running",
            Some(true) => "Done",
            Some(false) => "Failed",
        };
        let view = tool_detail::ToolView {
            key,
            call,
            tool: tool_name,
            args: tool_args_of(label),
            ok: if stale { Some(false) } else { *ok },
            output,
            diff,
        };
        let mut status_row = row()
            .key(format!("tool-chip-row/{call}"))
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                el().key(format!("tool-chip/{call}"))
                    .px(8.0)
                    .py(3.0)
                    .center()
                    .radius(R_INNER)
                    .fill(c(SURFACE2))
                    .shrink()
                    .child(
                        text(meta.name.clone())
                            .font(body(12.5, 600.0))
                            .color(c(TEXT2)),
                    ),
            )
            .child(
                text(status_line.to_string())
                    .key(format!("tool-status/{call}"))
                    .font(body(12.5, 500.0))
                    .color(tool_detail::status_colour(if stale { None } else { *ok })),
            );
        if let Some(extra) = tool_detail::status_extra(&view) {
            status_row = status_row.child(
                text(format!("· {extra}"))
                    .key(format!("tool-status-extra/{call}"))
                    .font(body(12.5, 400.0).mono())
                    .color(c(TEXT3))
                    .shrink(),
            );
        }
        let mut detail = col()
            .key(format!("tool-detail/{call}"))
            .w_full()
            .pl(24.0)
            .mt(6.0)
            .mb(4.0)
            .gap(8.0)
            .motion(motion::REFLOW)
            .transition(crate::enter_snap())
            .enter_in_instant()
            .child(status_row);
        for block in tool_detail::detail_blocks(s, &view) {
            detail = detail.child(block);
        }
        if let Some(verdict) = guardian {
            detail = detail.child(
                text(verdict.clone())
                    .key(format!("guardian/{call}"))
                    .font(body(13.0, 500.0))
                    .color(c(crate::AMBER)),
            );
        }
        step = step.child(detail);
    }
    step
}

fn tool_group_text_view(
    s: &State,
    ses: &Session,
    item: &Item,
    idx: usize,
    first_key: &str,
) -> Option<El> {
    let Item::Assistant { key, text, .. } = item else {
        return None;
    };
    let unique = format!("group-{idx}-{key}");
    let parsed = s.md_parsed(&unique, text);
    let prefix = format!("tool-group-text/{first_key}/{idx}");
    Some(col().key(prefix.clone()).w_full().mt(4.0).mb(4.0).child(
        markdown::render_markdown_parsed(&parsed, &crate::chat_md(s, Some(ses), &prefix)),
    ))
}

#[derive(Clone)]
enum SummaryPieceSpec {
    Word { role: &'static str, text: String },
    Number { role: &'static str, value: u64 },
}

fn summary_separator(parts: &[SummaryPart], i: usize) -> Option<&'static str> {
    if i == 0 {
        return None;
    }
    let n = parts.len();
    if i + 1 == n {
        Some(if n == 2 { " and " } else { ", and " })
    } else {
        Some(", ")
    }
}

fn clause_specs(kind: SummaryKind, count: u64, capitalise: bool) -> Vec<SummaryPieceSpec> {
    let verb = |v: &str| {
        let s = format!("{v} ");
        if capitalise { capitalize_first(&s) } else { s }
    };
    let single = |text: &str| {
        vec![SummaryPieceSpec::Word {
            role: "whole",
            text: if capitalise {
                capitalize_first(text)
            } else {
                text.to_string()
            },
        }]
    };
    match kind {
        SummaryKind::Commands => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("ran"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "command", "commands")),
            },
        ],
        SummaryKind::ReadFiles => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("read"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "file", "files")),
            },
        ],
        SummaryKind::EditedFiles => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("edited"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "file", "files")),
            },
        ],
        SummaryKind::CreatedFiles => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("created"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "file", "files")),
            },
        ],
        SummaryKind::Searches => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("searched"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "time", "times")),
            },
        ],
        SummaryKind::WebSearch => single("searched the web"),
        SummaryKind::FetchedPages => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("fetched"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "page", "pages")),
            },
        ],
        SummaryKind::Memory => single("used memory"),
        SummaryKind::Skills => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("loaded"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "skill", "skills")),
            },
        ],
        SummaryKind::SubAgents => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("started"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "sub-agent", "sub-agents")),
            },
        ],
        SummaryKind::Mcp => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("used"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "MCP tool", "MCP tools")),
            },
        ],
        SummaryKind::Other => vec![
            SummaryPieceSpec::Word {
                role: "verb",
                text: verb("used"),
            },
            SummaryPieceSpec::Number {
                role: "n",
                value: count,
            },
            SummaryPieceSpec::Word {
                role: "unit",
                text: format!(" {}", plural(count, "other tool", "other tools")),
            },
        ],
    }
}

fn digit_at(value: u64, place: usize) -> Option<char> {
    let digits: Vec<char> = value.to_string().chars().collect();
    if place >= digits.len() {
        None
    } else {
        Some(digits[digits.len() - 1 - place])
    }
}

#[allow(clippy::too_many_arguments)]
fn digit_slot(
    key_prefix: &str,
    place: usize,
    digit: char,
    old_digit: Option<char>,
    font: &TextStyle,
    color: Color,
    opacity: f32,
    animate_digits: bool,
    anim_seq: u64,
) -> El {
    let num_font = (*font).features("'tnum' 1");
    let size = font.size;
    let changed = animate_digits && old_digit != Some(digit);
    let mut slot = el()
        .key(format!("{key_prefix}/d{place}"))
        .shrink()
        .transition(Transition::none());
    if changed {
        let fade = (size * 0.16).max(2.0);
        slot = slot.clip_fade_linear(0.0, fade, 0.0, fade);
    }
    let sizer = text("0".to_string())
        .key(format!("{key_prefix}/d{place}/s"))
        .font(num_font)
        .opacity(0.0)
        .a11y_hidden()
        .transition(Transition::none());
    slot = slot.child(sizer);
    let period = f64::from(motion::SNAP.duration);
    if changed {
        // Explicit outgoing and incoming glyphs: old slides up and out while
        // the new one rises from below, clipped to the line box. Finite
        // one-shot slides (no continuous loop) and no transition state to
        // carry over from static first renders.
        if let Some(old) = old_digit {
            let out = text(old.to_string())
                .key(format!("{key_prefix}/d{place}/out-{anim_seq}-{old}"))
                .font(num_font)
                .color(color)
                .opacity(opacity)
                .absolute(0.0, 0.0)
                .w_full()
                .a11y_hidden()
                .transition(Transition::none())
                .looping(
                    LoopSpec::slide(period, [0.0, 0.0], [0.0, -1.0])
                        .easing(Easing::ENTER)
                        .fps(60.0),
                )
                .loop_times(1);
            slot = slot.child(out);
        }
        let inc = text(digit.to_string())
            .key(format!("{key_prefix}/d{place}/in-{anim_seq}-{digit}"))
            .font(num_font)
            .color(color)
            .opacity(opacity)
            .absolute(0.0, 0.0)
            .w_full()
            .a11y_hidden()
            .transition(Transition::none())
            .looping(
                LoopSpec::slide(period, [0.0, 1.0], [0.0, 0.0])
                    .easing(Easing::ENTER)
                    .fps(60.0),
            )
            .loop_times(1);
        slot = slot.child(inc);
    } else {
        let cur = text(digit.to_string())
            .key(format!("{key_prefix}/d{place}/v-{digit}"))
            .font(num_font)
            .color(color)
            .opacity(opacity)
            .absolute(0.0, 0.0)
            .w_full()
            .a11y_hidden()
            .transition(Transition::none());
        slot = slot.child(cur);
    }
    slot
}

#[allow(clippy::too_many_arguments)]
fn number_row(
    prefix: &str,
    part_slug: &str,
    role: &str,
    value: u64,
    old_value: Option<u64>,
    font: &TextStyle,
    color: Color,
    opacity: f32,
    animate_digits: bool,
    animate_commas: bool,
    layout_motion: Spring,
    anim_seq: u64,
) -> El {
    let digits = value.to_string();
    let chars: Vec<char> = digits.chars().collect();
    let len = chars.len();
    let mut row_el = row()
        .key(format!("{prefix}/p-{part_slug}/{role}"))
        .shrink()
        .center_y()
        .motion(layout_motion)
        .width_leads();
    if layout_motion != Spring::NONE {
        row_el = row_el.animate_layout();
    }
    for (i, ch) in chars.iter().enumerate() {
        let place = len - 1 - i;
        let key_prefix = format!("{prefix}/p-{part_slug}/{role}");
        let old_digit = if animate_digits {
            old_value.and_then(|v| digit_at(v, place))
        } else {
            None
        };
        row_el = row_el.child(digit_slot(
            &key_prefix,
            place,
            *ch,
            old_digit,
            font,
            color,
            opacity,
            animate_digits,
            anim_seq,
        ));
        if place > 0 && place.is_multiple_of(3) {
            let mut comma = text(",".to_string())
                .key(format!("{prefix}/p-{part_slug}/{role}/comma-{place}"))
                .font((*font).features("'tnum' 1"))
                .color(color)
                .opacity(opacity)
                .shrink()
                .a11y_hidden();
            comma = if animate_commas {
                comma
                    .transition(Transition::opacity().springs(COUNT_SPRING_PAIR))
                    .enter_in_instant()
            } else {
                comma.transition(Transition::none())
            };
            row_el = row_el.child(comma);
        }
    }
    row_el
}

#[allow(clippy::too_many_arguments)]
fn summary_line(
    prefix: &str,
    summary: &GroupSummary,
    font: &TextStyle,
    color: Color,
    opacity: f32,
    animate_live: bool,
    prev_parts: Option<&[SummaryPart]>,
    static_copy: bool,
    anim_seq: u64,
) -> El {
    let layout_motion = if animate_live && !static_copy {
        COUNT_SPRING
    } else {
        Spring::NONE
    };
    let animate_layout = animate_live && !static_copy;
    let mut line = row()
        .key(format!("{prefix}/line"))
        .shrink()
        .center_y()
        .gap(0.0)
        .motion(layout_motion);
    if animate_layout {
        line = line.animate_layout();
    }
    for (i, part) in summary.parts.iter().enumerate() {
        let slug = part.kind.slug();
        let prev_count = prev_parts
            .and_then(|parts| parts.iter().find(|p| p.kind == part.kind).map(|p| p.count));
        let existed = prev_count.is_some();
        let increased = prev_count.is_some_and(|old| part.count > old);
        let part_fade = animate_live && !static_copy && !existed;
        let animate_digits = animate_live && !static_copy && existed && increased;
        let animate_words = animate_live && !static_copy && existed && increased;
        let animate_sep = animate_live && !static_copy && existed;
        let mut part_wrap = row()
            .key(format!("{prefix}/p-{slug}"))
            .shrink()
            .center_y()
            .gap(0.0)
            .motion(layout_motion)
            .width_leads();
        if animate_layout {
            part_wrap = part_wrap.animate_layout();
        }
        part_wrap = if part_fade {
            part_wrap
                .transition(Transition::opacity().springs(COUNT_SPRING_PAIR))
                .enter_in_instant()
        } else {
            part_wrap.transition(Transition::none())
        };
        if let Some(sep) = summary_separator(&summary.parts, i) {
            let mut sep_el = text(sep.to_string())
                .key(format!("{prefix}/p-{slug}/sep-{:x}", fnv_str(0, sep)))
                .font(*font)
                .color(color)
                .opacity(opacity)
                .shrink()
                .a11y_hidden()
                .motion(layout_motion);
            sep_el = if animate_sep {
                sep_el
                    .transition(Transition::opacity().springs(COUNT_SPRING_PAIR))
                    .enter_in_instant()
            } else {
                sep_el.transition(Transition::none())
            };
            part_wrap = part_wrap.child(sep_el);
        }
        let capitalise = i == 0;
        for piece in clause_specs(part.kind, part.count, capitalise) {
            match piece {
                SummaryPieceSpec::Word { role, text: word } => {
                    let mut word_el = text(word.clone())
                        .key(format!("{prefix}/p-{slug}/{role}-{:x}", fnv_str(0, &word)))
                        .font(*font)
                        .color(color)
                        .opacity(opacity)
                        .shrink()
                        .motion(layout_motion)
                        .width_leads()
                        .a11y_hidden();
                    word_el = if animate_words && role != "verb" {
                        word_el
                            .transition(Transition::opacity().springs(COUNT_SPRING_PAIR))
                            .enter_in_instant()
                    } else {
                        word_el.transition(Transition::none())
                    };
                    part_wrap = part_wrap.child(word_el);
                }
                SummaryPieceSpec::Number { role, value } => {
                    part_wrap = part_wrap.child(number_row(
                        prefix,
                        slug,
                        role,
                        value,
                        if animate_digits { prev_count } else { None },
                        font,
                        color,
                        opacity,
                        animate_digits,
                        animate_digits,
                        layout_motion,
                        anim_seq,
                    ));
                }
            }
        }
        line = line.child(part_wrap);
    }
    line
}

/// One activity group, memoized as a unit. A single tool renders its step
/// line directly; two or more collapse to the natural-language summary and
/// expand to the rail + steps/paragraphs below.
pub(crate) fn tool_group_view(
    s: &State,
    ses: &Session,
    info: &GroupInfo,
    accent_hex: &str,
    motion_allowed: bool,
) -> El {
    let first_key = &info.first_key;
    let _ = accent_hex;
    let group_key = format!("tool-group/{first_key}");
    let expanded = s.expanded.contains(&group_key);
    let tool_count = ses.items[info.render_start..info.end]
        .iter()
        .filter(|it| matches!(it, Item::Tool { .. }))
        .count();
    let group_base = || {
        col()
            .key(group_key.clone())
            .w_full()
            .motion(motion::REFLOW)
            .transition(crate::enter_snap())
            .enter_in_instant()
    };
    if tool_count <= 1 {
        // Record seen summary for the live count baseline even though the
        // single-tool group renders no summary.
        let seen_key = format!("{}/{}", ses.id, group_key);
        let live_seq = if ses.live_count_group.as_deref() == Some(first_key.as_str()) {
            ses.live_count_seq
        } else {
            0
        };
        if let Ok(mut seen) = s.tool_summary_seen.lock() {
            seen.insert(
                seen_key,
                SummaryShown {
                    seq: live_seq,
                    parts: info.summary.parts.clone(),
                    roll: None,
                },
            );
        }
        let mut group = group_base();
        for idx in info.render_start..info.end {
            if matches!(ses.items[idx], Item::Tool { .. }) {
                group = group.child(tool_step_view(s, ses, &ses.items[idx], idx));
            }
        }
        return row()
            .key(format!("tool-group-row/{first_key}"))
            .w_full()
            .justify_start()
            .child(group);
    }

    let seen_key = format!("{}/{}", ses.id, group_key);
    let live_seq = if ses.live_count_group.as_deref() == Some(first_key.as_str()) {
        ses.live_count_seq
    } else {
        0
    };
    let mut roll = None;
    if let Ok(mut seen) = s.tool_summary_seen.lock() {
        // One short slide on a row that is redrawn anyway, so it also plays in an unfocused
        // window (unlike the endless sweep below).
        if let Some(prev) = seen
            .remove(&seen_key)
            .filter(|_| motion_allowed && live_seq > 0)
        {
            roll = if live_seq > prev.seq {
                Some((prev.parts, s.clock_t))
            } else {
                prev.roll.filter(|(_, at)| s.clock_t - at < ROLL_HOLD_SECS)
            };
        }
        seen.insert(
            seen_key,
            SummaryShown {
                seq: live_seq,
                parts: info.summary.parts.clone(),
                roll: roll.clone(),
            },
        );
    }

    let any_running =
        cached_executing_tool_index(ses).is_some_and(|i| i >= info.full_start && i < info.end);
    let show_sweep = motion_allowed && crate::ambient_animations() && any_running;
    let summary_font = body(15.0, 500.0);
    let base_color = if expanded { TEXT } else { TEXT2 };
    let base_opacity = if expanded && show_sweep { 0.72 } else { 1.0 };
    let sweep_w = (info.summary.text.chars().count() as f32 * summary_font.size * 0.51).max(80.0);

    let anim_seq = live_seq;
    let base_line = summary_line(
        &format!("tool-group-line/{first_key}"),
        &info.summary,
        &summary_font,
        c(base_color),
        base_opacity,
        roll.is_some(),
        roll.as_ref().map(|(from, _)| from.as_slice()),
        false,
        anim_seq,
    );
    let mut text_stack = el()
        .key(format!("tool-group-summary-text/{first_key}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_soft(0.0)
        .child(base_line);
    if show_sweep {
        let lit_line = summary_line(
            &format!("tool-group-sheen-lit-line/{first_key}"),
            &info.summary,
            &summary_font,
            c(TEXT),
            1.0,
            false,
            None,
            true,
            0,
        );
        let w = sweep_w.max(1.0);
        let band = SHEEN_BAND;
        let period = (((w + band) / SHEEN_SPEED) as f64).clamp(1.4, 4.0);
        let sheen_spec = LoopSpec::slide(period, [-1.0, 0.0], [w / band, 0.0])
            .easing(Easing::LINEAR)
            .fps(30.0);
        let lit_spec = LoopSpec::slide(period, [1.0, 0.0], [-w / band, 0.0])
            .easing(Easing::LINEAR)
            .fps(30.0);
        let sheen = el()
            .key(format!("tool-group-sheen/{first_key}"))
            .absolute(0.0, 0.0)
            .w(band)
            .h_full()
            .clip_fade(band / 2.0, 0.0, band / 2.0, 0.0)
            .looping(sheen_spec)
            .pixel_snap(false)
            .child(
                el().key(format!("tool-group-sheen-lit/{first_key}"))
                    .absolute(0.0, 0.0)
                    .w(band)
                    .h_full()
                    .looping(lit_spec)
                    .pixel_snap(false)
                    .child(lit_line.absolute(0.0, 0.0)),
            );
        text_stack = text_stack.child(sheen);
    }
    let icon_kind = if expanded {
        icons::Icon::ChevronDown
    } else {
        icons::Icon::Wrench
    };
    let icon_colour = if expanded { TEXT2 } else { TEXT3 };
    let mut summary_row = row()
        .key(format!("tool-group-summary/{first_key}"))
        .role("button")
        .label(if info.summary.failed > 0 {
            format!("{} · {} failed", info.summary.text, info.summary.failed)
        } else {
            info.summary.text.clone()
        })
        .w_full()
        .h(32.0 * crate::theme::text_scale())
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(R_CONTROL)
        .motion(motion::SNAP)
        .press_scale(0.98)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .preserve_focus_on_press(true)
        .hover_fill(c(if expanded { crate::BUBBLE_BOT } else { SURFACE }))
        .on_press({
            let toggle = group_key.clone();
            pane::press(move |st: &mut State| {
                crate::toggle_expanded_key(st, &toggle);
            })
        });
    if expanded {
        summary_row = summary_row.fill(c(SURFACE2));
    }
    let mut glyph = el()
        .key(format!("tool-group-glyph/{first_key}"))
        .size(16.0, 16.0)
        .shrink()
        .center()
        .a11y_hidden()
        .child(icons::icon(
            &format!("tool-group-glyph-icon/{first_key}"),
            icon_kind,
            16.0,
            c(icon_colour),
        ));
    if expanded {
        glyph = glyph.transition(Transition::none());
    }
    summary_row = summary_row.child(glyph).child(text_stack);
    if info.summary.failed > 0 {
        summary_row = summary_row.child(
            text(format!("· {} failed", info.summary.failed))
                .key(format!("tool-group-failed/{first_key}"))
                .font(body(13.0, 500.0))
                .color(c(TEXT3))
                .shrink()
                .a11y_hidden(),
        );
    }

    let mut group = group_base().child(summary_row);
    if expanded {
        let mut body_col = col()
            .key(format!("tool-group-steps/{first_key}"))
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .pt(8.0)
            .gap(8.0);
        for idx in info.render_start..info.end {
            match &ses.items[idx] {
                Item::Tool { .. } => {
                    body_col = body_col.child(tool_step_view(s, ses, &ses.items[idx], idx));
                }
                Item::Assistant { .. } => {
                    if let Some(block) =
                        tool_group_text_view(s, ses, &ses.items[idx], idx, first_key)
                    {
                        body_col = body_col.child(block);
                    }
                }
                _ => {}
            }
        }
        group = group.child(
            row()
                .key(format!("tool-group-body/{first_key}"))
                .w_full()
                .gap(15.0)
                .child(
                    el().key(format!("tool-group-rail/{first_key}"))
                        .w(1.0)
                        .h_full()
                        .ml(16.0)
                        .fill(c(BORDER2)),
                )
                .child(body_col),
        );
    }
    row()
        .key(format!("tool-group-row/{first_key}"))
        .w_full()
        .justify_start()
        .child(group)
}

/// Memo version for one group: everything `tool_group_view` reads.
pub(crate) fn tool_group_memo_version(
    s: &State,
    ses: &Session,
    info: &GroupInfo,
    accent_hex: &str,
    motion_allowed: bool,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    h = fnv_str(h, &ses.id);
    h = fnv_mix(h, ses.items_gen);
    h = fnv_mix(h, info.full_start as u64);
    h = fnv_mix(h, info.render_start as u64);
    h = fnv_mix(h, info.end as u64);
    h = fnv_mix(h, window_rel_idx(ses, info.render_start) as u64);
    h = fnv_str(h, accent_hex);
    h = fnv_str(h, &ses.status);
    h = fnv_mix(h, motion_allowed as u64);
    h = fnv_mix(h, crate::ambient_animations() as u64);
    h = fnv_mix(h, s.roster_gen);
    h = fnv_mix(h, s.appearance_gen);
    h = fnv_mix(h, s.code_copied_gen);
    h = fnv_mix(h, s.bots.len() as u64);
    h = fnv_mix(
        h,
        cached_executing_tool_index(ses)
            .map(|i| i as u64)
            .unwrap_or(u64::MAX),
    );
    let group_key = format!("tool-group/{}", info.first_key);
    h = fnv_mix(h, s.expanded.contains(&group_key) as u64);
    let live_seq = if ses.live_count_group.as_deref() == Some(info.first_key.as_str()) {
        ses.live_count_seq
    } else {
        0
    };
    h = fnv_mix(h, live_seq);
    h = fnv_str(h, &info.summary.text);
    h = fnv_mix(h, info.summary.failed as u64);
    for part in &info.summary.parts {
        h = fnv_str(h, part.kind.slug());
        h = fnv_mix(h, part.count);
    }
    for idx in info.render_start..info.end {
        h = fnv_mix(h, ses.rev_at(idx));
        match &ses.items[idx] {
            Item::Tool {
                key,
                label,
                ok,
                output,
                diff,
                guardian,
                ..
            } => {
                h = fnv_mix(h, 1);
                h = fnv_str(h, label);
                h = fnv_mix(h, diff.len() as u64);
                h = fnv_mix(
                    h,
                    (s.expanded.contains(key) && s.expanded.contains(&format!("{key}-all"))) as u64,
                );
                h = fnv_mix(
                    h,
                    match ok {
                        None => 0,
                        Some(true) => 1,
                        Some(false) => 2,
                    },
                );
                h = fnv_mix(h, output.len() as u64);
                h = fnv_mix(h, guardian.is_some() as u64);
                h = fnv_mix(h, s.expanded.contains(key) as u64);
            }
            Item::Assistant { text, .. } => {
                h = fnv_mix(h, 2);
                h = fnv_mix(h, text.len() as u64);
            }
            _ => h = fnv_mix(h, 3),
        }
    }
    h
}

/// One activity group, memoized as a unit.
pub(crate) fn memo_tool_group(
    s: &State,
    ses: &Session,
    info: &GroupInfo,
    accent_hex: &str,
    motion_allowed: bool,
) -> El {
    let version = tool_group_memo_version(s, ses, info, accent_hex, motion_allowed);
    let id = pane::key(format!("tool-group-row/{}", info.first_key));
    memo(id.clone(), version, || {
        tool_group_view(s, ses, info, accent_hex, motion_allowed).key(id)
    })
}
