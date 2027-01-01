//! Context compaction: keep a long session going without starting a new one.
//!
//! Tiers, cheapest first (each only runs if the previous one did not free enough):
//!
//! 1. **shake** — old tool outputs become short stubs. No model call.
//! 2. **compact** — everything before a cut point is replaced by one of
//!    - `remote`: the provider's own compaction (subscription providers), when the backend has one;
//!    - `snap`: the discarded history rendered onto bitmap frames and replayed as images
//!      (vision models only, no model call);
//!    - `summary`: a model-written summary (pi-style template, updated incrementally).
//!
//! Before anything is discarded, one cheap model call saves durable facts and skills to memory
//! ([`crate::memory::dream::curate`]). Results are appended to the log as `Shaken` / `Compacted`
//! events; [`crate::history::build_messages`] applies them identically on every rebuild, so the
//! prompt prefix stays stable and cacheable.

pub mod snap;
pub mod summary;

use std::collections::HashSet;

use wot_protocol::{CompactMethod, SessionEvent};

use crate::history;
use crate::llm::{ChatMessage, LlmBackend, LlmError};
use crate::memory::MemoryCtx;

/// Default billed tokens for one 1568 px frame image (providers differ: measured ~1.1k on
/// DeepSeek V4.1 Flash, ~2.5k on MiMo, ~3.3k on Kimi and Claude-style tiling).
pub const FRAME_TOKENS: u64 = 3_300;

/// Estimated billed tokens per frame for a model, from what the providers were seen to charge.
pub fn frame_tokens(model: &str) -> u64 {
    let m = model.to_ascii_lowercase();
    if m.contains("deepseek") {
        1_100
    } else if m.contains("mimo") {
        2_500
    } else {
        FRAME_TOKENS
    }
}
const MAX_THRESHOLD: u64 = 690_000;
/// Tool outputs this small are never stubbed.
const MIN_SHAKE_TOKENS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Method {
    /// remote → snap (vision models) → summary.
    #[default]
    Auto,
    Summary,
    Snap,
}

impl Method {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "summary" => Some(Self::Summary),
            "snap" | "snapcompact" => Some(Self::Snap),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Summary => "summary",
            Self::Snap => "snap",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompactionConfig {
    pub enabled: bool,
    /// The main model's context window in tokens.
    pub window: u64,
    /// Headroom kept free; default max(15% of the window, 16k) (clamped for tiny windows).
    pub reserve: Option<u64>,
    /// Recent history kept verbatim.
    pub keep_recent: u64,
    pub method: Method,
    /// Model for summaries and the memory-save pass (the cheapest configured one).
    pub summary_model: String,
    /// The main model accepts images, so `snap` may run.
    pub vision: bool,
    /// Glyph pixel multiplier for snap pages: 1 = densest, but small digits get misread by weaker
    /// vision models (seen: "0042"→"0842"); 2 (default) read perfectly.
    pub snap_scale: usize,
    /// Billed tokens per snap frame for the main model.
    pub frame_tokens: u64,
    /// Newest tool-output tokens that shake never touches.
    pub shake_protect: u64,
    /// Shake only runs if it frees at least this many tokens.
    pub shake_min_savings: u64,
    /// Start a summary in the background shortly before the threshold.
    pub precompact: bool,
}

impl CompactionConfig {
    pub fn for_window(window: u64, summary_model: impl Into<String>, vision: bool) -> Self {
        Self {
            enabled: true,
            window,
            reserve: None,
            keep_recent: 20_000.min(window / 5),
            method: Method::Auto,
            summary_model: summary_model.into(),
            vision,
            snap_scale: 2,
            frame_tokens: FRAME_TOKENS,
            shake_protect: 40_000.min(window / 4),
            shake_min_savings: 20_000.min(window / 20),
            precompact: true,
        }
    }

    pub fn threshold(&self) -> u64 {
        let reserve = self
            .reserve
            .unwrap_or_else(|| (self.window * 15 / 100).max(16_384.min(self.window / 4)));
        self.window.saturating_sub(reserve).min(MAX_THRESHOLD)
    }

    /// Where background pre-compaction starts: shortly before the threshold.
    pub fn precompact_from(&self) -> u64 {
        let lead = (self.threshold() / 8).clamp(8_192.min(self.threshold() / 2), 32_000);
        self.threshold().saturating_sub(lead)
    }
}

/// Context window by model id. Unknown models get a conservative 128k; override in settings.
pub fn context_window(model: &str) -> u64 {
    let m = model.to_ascii_lowercase();
    let has = |s: &str| m.contains(s);
    if has("gemini") {
        1_000_000
    } else if has("claude") || has("glm") {
        200_000
    } else if has("gpt-5") || has("codex") {
        400_000
    } else if has("kimi") || has("qwen3") {
        256_000
    } else {
        128_000
    }
}

/// Whether a model id is known to accept image input. Override with `wot compaction vision`.
pub fn supports_images(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    [
        "claude",
        "gpt-4o",
        "gpt-4.1",
        "gpt-5",
        "gemini",
        "mimo",
        "deepseek-v4",
        "kimi-k2.5",
        "kimi-k3",
        "-vl",
        "vision",
        "glm-4.5v",
        "glm-4.6v",
        "glm-5v",
    ]
    .iter()
    .any(|p| m.contains(p))
}

pub fn estimate_tokens(chars: usize) -> u64 {
    chars.div_ceil(4) as u64
}

pub fn message_tokens(m: &ChatMessage) -> u64 {
    let mut n = m.content.as_deref().map_or(0, |c| estimate_tokens(c.len()));
    if let Some(calls) = &m.tool_calls {
        for c in calls {
            n += estimate_tokens(c.function.name.len() + c.function.arguments.len());
        }
    }
    let media: u64 = m
        .media
        .iter()
        .map(|x| match x.kind() {
            Some(kind) => crate::llm::media::media_tokens(kind, x.bytes(), FRAME_TOKENS),
            None => FRAME_TOKENS,
        })
        .sum();
    n + 4 + media
}

pub fn messages_tokens(ms: &[ChatMessage]) -> u64 {
    ms.iter().map(message_tokens).sum()
}

pub type Events = [(u64, SessionEvent)];

/// The active part of a log: what the model sees after the last compaction.
pub struct View<'a> {
    /// Index of the first active event in the log slice.
    pub start: usize,
    /// The last `Compacted` event, if any.
    pub last: Option<&'a SessionEvent>,
}

impl<'a> View<'a> {
    pub fn of(events: &'a Events) -> Self {
        let mut view = View {
            start: 0,
            last: None,
        };
        if let Some((_, ev)) = events
            .iter()
            .rev()
            .find(|(_, e)| matches!(e, SessionEvent::Compacted { .. }))
            && let SessionEvent::Compacted { first_kept_seq, .. } = ev
        {
            view.start = events
                .iter()
                .position(|(seq, _)| seq >= first_kept_seq)
                .unwrap_or(events.len());
            view.last = Some(ev);
        }
        view
    }
}

pub(crate) fn event_tokens(ev: &SessionEvent, shaken: &HashSet<String>) -> u64 {
    match ev {
        SessionEvent::UserMessage {
            text, attachments, ..
        } if !attachments.is_empty() => {
            estimate_tokens(crate::attachments::with_note(text, attachments).len())
                + crate::attachments::media_tokens_estimate(attachments)
        }
        SessionEvent::UserMessage { text, .. }
        | SessionEvent::MemoryRecalled { text, .. }
        | SessionEvent::SkillsChanged { text, .. }
        | SessionEvent::AssistantTextDelta { text, .. } => estimate_tokens(text.len()),
        SessionEvent::SteerReceived { text, from_bot, .. } => {
            estimate_tokens(history::steer_text(from_bot, text).len())
        }
        SessionEvent::ToolCallStarted { args, tool, .. } => {
            estimate_tokens(args.to_string().len() + tool.len()) + 4
        }
        SessionEvent::ToolCallFinished { call, output, .. } => {
            if shaken.contains(&call.0) {
                estimate_tokens(history::SHAKE_STUB.len())
            } else {
                estimate_tokens(output.len())
            }
        }
        _ => 0,
    }
}

fn shaken_set(events: &Events) -> HashSet<String> {
    events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::Shaken { calls, .. } => Some(calls.iter().map(|c| c.0.clone())),
            _ => None,
        })
        .flatten()
        .collect()
}

/// `messages_tokens(build_messages(system, events))` computed by walking the
/// events' lengths only — no `ChatMessage` (or string) is built or cloned.
/// The walk mirrors `history::build_messages` rule for rule: coalesced
/// assistant text (one estimate per message, not per delta), recalled/skills
/// text appended to the last user message, shaken stubs, synthetic results
/// for unresolved calls, and the compacted-history message with its frames.
#[allow(unused_assignments)] // the final flush/close resets are never read back
fn built_messages_tokens(system: &str, events: &Events) -> u64 {
    let active = crate::state::active_view(events);
    let events = &active;
    let mut total = estimate_tokens(system.len()) + 4;
    let last_compaction = events
        .iter()
        .rev()
        .find_map(|(_, e)| matches!(e, SessionEvent::Compacted { .. }).then_some(e));
    let (first_kept, mut last_user_len) = match last_compaction {
        Some(SessionEvent::Compacted {
            method,
            summary,
            frames,
            first_kept_seq,
            ..
        }) => {
            let len = history::compacted_intro(*method).len() + 2 + summary.len();
            total += estimate_tokens(len) + 4 + frames.len() as u64 * FRAME_TOKENS;
            (*first_kept_seq, Some(len))
        }
        _ => (0, None),
    };
    let shaken: HashSet<&str> = events
        .iter()
        .filter_map(|(_, e)| match e {
            SessionEvent::Shaken { calls, .. } => Some(calls.iter().map(|c| c.0.as_str())),
            _ => None,
        })
        .flatten()
        .collect();
    let mut pending_text_len = 0usize;
    let mut pending_call_count = 0usize;
    let mut pending_calls_tokens = 0u64;
    let mut unresolved: Vec<&str> = Vec::new();
    macro_rules! flush_pending {
        () => {
            if pending_text_len > 0 || pending_call_count > 0 {
                total += estimate_tokens(pending_text_len) + pending_calls_tokens + 4;
                last_user_len = None;
                pending_text_len = 0;
                pending_call_count = 0;
                pending_calls_tokens = 0;
            }
        };
    }
    macro_rules! close_unresolved {
        () => {
            for _ in unresolved.drain(..) {
                total += estimate_tokens(history::INTERRUPTED.len()) + 4;
                last_user_len = None;
            }
        };
    }
    // Steer lens buffered until no tool calls are unresolved, mirroring
    // `history::build_messages`' deferred emission rule for rule.
    let mut pending_steers: Vec<usize> = Vec::new();
    macro_rules! emit_steers {
        () => {
            for len in pending_steers.drain(..) {
                total += estimate_tokens(len) + 4;
                last_user_len = Some(len);
            }
        };
    }
    for (seq, ev) in events.iter() {
        if *seq < first_kept {
            continue;
        }
        match ev {
            SessionEvent::UserMessage {
                text, attachments, ..
            } => {
                flush_pending!();
                close_unresolved!();
                emit_steers!();
                let len = crate::attachments::with_note(text, attachments).len();
                total += estimate_tokens(len)
                    + 4
                    + crate::attachments::media_tokens_estimate(attachments);
                last_user_len = Some(len);
            }
            SessionEvent::SteerReceived { text, from_bot, .. } => {
                let len = history::steer_text(from_bot, text).len();
                if unresolved.is_empty() && pending_text_len == 0 && pending_call_count == 0 {
                    emit_steers!();
                    total += estimate_tokens(len) + 4;
                    last_user_len = Some(len);
                } else {
                    pending_steers.push(len);
                }
            }
            SessionEvent::MemoryRecalled { text, .. }
            | SessionEvent::SkillsChanged { text, .. } => {
                if let Some(cur) = last_user_len {
                    let new_len = cur + 2 + text.len();
                    total += estimate_tokens(new_len) - estimate_tokens(cur);
                    last_user_len = Some(new_len);
                }
            }
            SessionEvent::Resumed => {
                flush_pending!();
                close_unresolved!();
                emit_steers!();
            }
            SessionEvent::AssistantTextDelta { text, .. } => {
                if pending_call_count > 0 {
                    flush_pending!();
                }
                pending_text_len += text.len();
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } => {
                let args_len = match args {
                    serde_json::Value::String(raw) => raw.len(),
                    v => v.to_string().len(),
                };
                pending_call_count += 1;
                pending_calls_tokens += estimate_tokens(tool.len() + args_len);
                unresolved.push(call.0.as_str());
            }
            SessionEvent::AssistantMessageDone { .. } => {
                flush_pending!();
                if unresolved.is_empty() {
                    emit_steers!();
                }
            }
            SessionEvent::ToolCallFinished { call, output, .. } => {
                flush_pending!();
                unresolved.retain(|id| *id != call.0.as_str());
                let len = if shaken.contains(call.0.as_str()) {
                    history::SHAKE_STUB.len()
                } else {
                    output.len()
                };
                total += estimate_tokens(len) + 4;
                last_user_len = None;
                if unresolved.is_empty() {
                    emit_steers!();
                }
            }
            _ => {}
        }
    }
    flush_pending!();
    close_unresolved!();
    emit_steers!();
    total
}

/// Best estimate of the prompt size for the next request: the last reported usage plus an
/// estimate of what was appended since, or a pure estimate right after a compaction/shake.
pub fn context_tokens(system: &str, events: &Events) -> u64 {
    let active = crate::state::active_view(events);
    let events = &active;
    let estimate = built_messages_tokens(system, events);
    // The most recent Usage after the last compaction/shake describes a prompt that no longer exists
    // if anything was removed since; only trust it when nothing was.
    let reset = events.iter().rposition(|(_, e)| {
        matches!(
            e,
            SessionEvent::Compacted { .. } | SessionEvent::Shaken { .. }
        )
    });
    let from = reset.map_or(0, |i| i + 1);
    let shaken = shaken_set(events);
    if let Some(pos) = events[from..]
        .iter()
        .rposition(|(_, e)| matches!(e, SessionEvent::Usage { .. }))
    {
        let pos = from + pos;
        if let SessionEvent::Usage { spend, .. } = &events[pos].1 {
            let after: u64 = events[pos + 1..]
                .iter()
                .map(|(_, e)| event_tokens(e, &shaken))
                .sum();
            // Usage reports the prompt + this response; the response is part of the next prompt.
            return estimate.max(spend.input_tokens + spend.output_tokens + after);
        }
    }
    estimate
}

/// Event indices (into `events`) where the kept history may begin: a user message, or the start of
/// an assistant step that follows completed tool results. Never between a call and its result.
pub fn cut_points(events: &Events, start: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut last_msg: Option<&SessionEvent> = None;
    for (i, (_, e)) in events.iter().enumerate().skip(start) {
        let boundary = match e {
            // NB: a SteerReceived is deliberately NOT a cut point — its
            // send-time seq usually sits mid-tool-batch, and the next
            // genuine boundary (finished tool results / user message)
            // covers it. Steers in a discarded region still reach the
            // summarizer via `summary::serialize`.
            SessionEvent::UserMessage { .. } => true,
            SessionEvent::AssistantTextDelta { .. } | SessionEvent::ToolCallStarted { .. } => {
                matches!(
                    last_msg,
                    Some(SessionEvent::ToolCallFinished { .. })
                        | Some(SessionEvent::AssistantMessageDone { .. })
                ) && !unfinished_calls(events, start, i)
            }
            _ => false,
        };
        if boundary && i > start {
            out.push(i);
        }
        if matches!(
            e,
            SessionEvent::UserMessage { .. }
                | SessionEvent::AssistantTextDelta { .. }
                | SessionEvent::ToolCallStarted { .. }
                | SessionEvent::ToolCallFinished { .. }
                | SessionEvent::AssistantMessageDone { .. }
        ) {
            last_msg = Some(e);
        }
    }
    out
}

/// Does any tool call before `upto` still lack its result?
fn unfinished_calls(events: &Events, start: usize, upto: usize) -> bool {
    let mut open: HashSet<&str> = HashSet::new();
    for (_, e) in &events[start..upto] {
        match e {
            SessionEvent::ToolCallStarted { call, .. } => {
                open.insert(&call.0);
            }
            SessionEvent::ToolCallFinished { call, .. } => {
                open.remove(call.0.as_str());
            }
            _ => {}
        }
    }
    !open.is_empty()
}

/// The latest cut that still keeps at least `keep_recent` tokens verbatim, so as much as possible
/// is summarized without cutting into recent work.
pub fn choose_cut(events: &Events, start: usize, keep_recent: u64) -> Option<usize> {
    let shaken = shaken_set(events);
    let cuts = cut_points(events, start);
    let mut best = None;
    for c in cuts {
        let tail: u64 = events[c..]
            .iter()
            .map(|(_, e)| event_tokens(e, &shaken))
            .sum();
        if tail >= keep_recent {
            best = Some(c);
        } else {
            break;
        }
    }
    // Nothing keeps that much (short history or one giant tail): cut at the first boundary.
    best.or_else(|| cut_points(events, start).into_iter().next_back())
}

/// Plan a shake: stub the oldest tool outputs outside the protected recent window.
pub fn plan_shake(
    events: &Events,
    start: usize,
    protect: u64,
) -> (Vec<wot_protocol::ToolCallId>, u64) {
    let shaken = shaken_set(events);
    let mut seen = 0u64;
    let mut calls = Vec::new();
    let mut saved = 0u64;
    let stub = estimate_tokens(history::SHAKE_STUB.len());
    for (_, e) in events[start..].iter().rev() {
        if let SessionEvent::ToolCallFinished { call, output, .. } = e {
            if shaken.contains(&call.0) {
                continue;
            }
            let t = estimate_tokens(output.len());
            if seen >= protect && t > MIN_SHAKE_TOKENS.max(stub * 2) {
                calls.push(call.clone());
                saved += t - stub;
            }
            seen += t;
        }
    }
    (calls, saved)
}

#[derive(Debug, thiserror::Error)]
pub enum CompactError {
    #[error(transparent)]
    Llm(#[from] LlmError),
    #[error("nothing to compact")]
    Nothing,
    #[error("compaction did not free enough context")]
    NoProgress,
    #[error("{0}")]
    Render(String),
}

/// Why a compaction runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only if the context is over the threshold; shake first.
    Auto,
    /// The provider rejected the request as too long: compact for real, now.
    Overflow,
    /// The user asked (`/compact`).
    Manual,
}

/// A summary computed in the background shortly before the threshold, ready to commit.
#[derive(Clone)]
pub struct Pre {
    /// Seq of the last `Compacted` event it was built on (0 = none).
    pub base: u64,
    pub first_kept_seq: u64,
    pub summary: String,
    pub files_read: Vec<String>,
    pub files_modified: Vec<String>,
}

#[derive(Clone)]
pub enum PreSlot {
    Running { base: u64 },
    Ready(Pre),
}

pub type PreCache =
    std::sync::Arc<std::sync::Mutex<std::collections::HashMap<wot_protocol::SessionId, PreSlot>>>;

/// Seq of the last `Compacted` event (0 when none).
pub fn base_seq(events: &Events) -> u64 {
    events
        .iter()
        .rev()
        .find(|(_, e)| matches!(e, SessionEvent::Compacted { .. }))
        .map_or(0, |(s, _)| *s)
}

/// Write the summary for the history that a compaction would discard right now.
pub async fn precompute(cx: &Ctx<'_>, events: &Events) -> Option<Pre> {
    let view = View::of(events);
    let cut = choose_cut(events, view.start, cx.cfg.keep_recent)?;
    let piece = summary::compact(cx, &events[view.start..cut], view.last, None)
        .await
        .ok()??;
    Some(Pre {
        base: base_seq(events),
        first_kept_seq: events[cut].0,
        summary: piece.summary,
        files_read: piece.files_read,
        files_modified: piece.files_modified,
    })
}

pub struct Ctx<'a> {
    pub backend: &'a dyn LlmBackend,
    pub cfg: &'a CompactionConfig,
    pub system: &'a str,
    /// Main model (for `remote` and `snap`, which stay with the model that reads the result).
    pub model: &'a str,
    pub memory: Option<&'a MemoryCtx>,
    /// A ready background summary, if one exists for this session.
    pub pre: Option<Pre>,
    /// `context_tokens(system, events)` already computed by the caller for
    /// exactly this log (the agent run's incremental digest): lets the
    /// per-step threshold check skip its full-log walk. `None` = compute here.
    pub context_hint: Option<u64>,
}

/// What the compaction decided, ready to append to the log.
pub struct Outcome {
    pub events: Vec<SessionEvent>,
}

/// Run whichever tiers are needed. Manual and overflow compactions skip the threshold and shake.
pub async fn run(
    cx: &Ctx<'_>,
    events: &Events,
    mode: Mode,
    focus: Option<&str>,
) -> Result<Outcome, CompactError> {
    let force = mode != Mode::Auto;
    let manual = mode == Mode::Manual;
    let before = cx
        .context_hint
        .unwrap_or_else(|| context_tokens(cx.system, events));
    let threshold = cx.cfg.threshold();
    if !force && before < threshold {
        return Ok(Outcome { events: Vec::new() });
    }
    let view = View::of(events);

    if !force {
        let (calls, saved) = plan_shake(events, view.start, cx.cfg.shake_protect);
        if saved >= cx.cfg.shake_min_savings && before.saturating_sub(saved) < threshold * 9 / 10 {
            return Ok(Outcome {
                events: vec![SessionEvent::Shaken {
                    calls,
                    tokens_before: before,
                    tokens_after: before - saved,
                }],
            });
        }
    }

    let mut cut =
        choose_cut(events, view.start, cx.cfg.keep_recent).ok_or(CompactError::Nothing)?;
    // A background summary for an earlier cut of this same history is as good as a fresh one.
    let ready = cx.pre.as_ref().filter(|p| {
        focus.is_none()
            && p.base == base_seq(events)
            && cut_points(events, view.start)
                .into_iter()
                .any(|c| events[c].0 == p.first_kept_seq)
    });
    if let Some(p) = ready
        && let Some(c) = events.iter().position(|(s, _)| *s == p.first_kept_seq)
    {
        cut = c;
    }
    let discarded = &events[view.start..cut];
    let first_kept_seq = events[cut].0;

    // Save durable facts before the details are gone.
    let saved_memories = save_to_memory(cx, discarded).await;

    let prev = view.last;
    let mut attempts: Vec<CompactMethod> = Vec::new();
    match cx.cfg.method {
        Method::Auto => {
            attempts.push(CompactMethod::Remote);
            if cx.cfg.vision {
                attempts.push(CompactMethod::Snap);
            }
            attempts.push(CompactMethod::Summary);
        }
        Method::Snap => {
            attempts.push(CompactMethod::Snap);
            attempts.push(CompactMethod::Summary);
        }
        Method::Summary => attempts.push(CompactMethod::Summary),
    }
    // A focus instruction only makes sense for a model-written summary.
    if focus.is_some() {
        attempts = vec![CompactMethod::Summary];
    }
    let mut last_err = None;
    for method in attempts {
        let r = match method {
            CompactMethod::Remote => remote(cx, discarded, prev).await,
            CompactMethod::Snap => snap::compact(cx, discarded, prev),
            CompactMethod::Summary => match ready {
                Some(p) => Ok(Some(Piece {
                    summary: p.summary.clone(),
                    files_read: p.files_read.clone(),
                    files_modified: p.files_modified.clone(),
                    frames: Vec::new(),
                    archive: String::new(),
                })),
                None => summary::compact(cx, discarded, prev, focus).await,
            },
        };
        let piece = match r {
            Ok(Some(piece)) => piece,
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(?method, error = %e, "compaction method failed; trying the next");
                last_err = Some(e);
                continue;
            }
        };
        let mut ev = SessionEvent::Compacted {
            method,
            summary: piece.summary,
            first_kept_seq,
            tokens_before: before,
            tokens_after: 0,
            files_read: piece.files_read,
            files_modified: piece.files_modified,
            frames: piece.frames,
            archive: piece.archive,
            saved_memories,
            focus: focus.map(str::to_owned),
            manual,
        };
        let mut trial: Vec<(u64, SessionEvent)> = events.to_vec();
        trial.push((events.last().map_or(1, |(s, _)| s + 1), ev.clone()));
        let after = built_messages_tokens(cx.system, &trial);
        if after >= before {
            // Not worth it (e.g. the frames cost more than the text): next method.
            last_err = Some(CompactError::NoProgress);
            continue;
        }
        if let SessionEvent::Compacted { tokens_after, .. } = &mut ev {
            *tokens_after = after;
        }
        return Ok(Outcome { events: vec![ev] });
    }
    Err(last_err.unwrap_or(CompactError::Nothing))
}

/// What a method produced.
pub struct Piece {
    pub summary: String,
    pub files_read: Vec<String>,
    pub files_modified: Vec<String>,
    pub frames: Vec<String>,
    pub archive: String,
}

async fn remote(
    cx: &Ctx<'_>,
    discarded: &Events,
    prev: Option<&SessionEvent>,
) -> Result<Option<Piece>, CompactError> {
    let mut msgs = vec![ChatMessage::system(cx.system)];
    if let Some(SessionEvent::Compacted { summary, .. }) = prev {
        msgs.push(ChatMessage::user(summary.clone()));
    }
    msgs.extend(
        history::build_messages(cx.system, discarded)
            .into_iter()
            .skip(1),
    );
    Ok(cx
        .backend
        .compact_remote(cx.model, &msgs)
        .await?
        .map(|r| Piece {
            summary: r.summary,
            files_read: Vec::new(),
            files_modified: Vec::new(),
            frames: Vec::new(),
            archive: String::new(),
        }))
}

async fn save_to_memory(cx: &Ctx<'_>, discarded: &Events) -> u32 {
    let Some(mem) = cx.memory else { return 0 };
    let excerpts = summary::excerpts(discarded);
    if excerpts.is_empty() {
        return 0;
    }
    match crate::memory::dream::curate(
        &mem.store,
        &mem.skills,
        cx.backend,
        &cx.cfg.summary_model,
        &mem.bot,
        crate::memory::now_ms(),
        &excerpts,
        "compact",
    )
    .await
    {
        Ok(Some(r)) => r.added + r.skills_changed,
        Ok(None) => 0,
        Err(e) => {
            tracing::warn!(error = %e, "pre-compaction memory save failed; compacting anyway");
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::numbered;
    use crate::testing::{ScriptedLlm, say};
    use serde_json::json;
    use wot_protocol::{ToolCallId, TurnId};

    fn user(t: &TurnId, text: &str) -> SessionEvent {
        SessionEvent::UserMessage {
            turn: t.clone(),
            text: text.into(),
            attachments: Vec::new(),
        }
    }
    fn reply(t: &TurnId, text: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: text.into(),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::TurnCompleted { turn: t.clone() },
        ]
    }
    fn tool(t: &TurnId, id: &str, path: &str, out: &str) -> Vec<SessionEvent> {
        vec![
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: ToolCallId(id.into()),
                tool: "read".into(),
                args: json!({ "path": path }),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                diff: String::new(),
                turn: t.clone(),
                call: ToolCallId(id.into()),
                ok: true,
                output: out.into(),
            },
        ]
    }

    /// Six turns, each reading a ~4000-char file.
    fn long_log() -> Vec<(u64, SessionEvent)> {
        let mut ev = Vec::new();
        for i in 0..6 {
            let t = TurnId::new();
            ev.push(user(&t, &format!("task {i}")));
            ev.extend(tool(
                &t,
                &format!("c{i}"),
                &format!("f{i}.rs"),
                &"x".repeat(4000),
            ));
            ev.extend(reply(&t, &format!("done {i}")));
        }
        numbered(ev)
    }

    fn small_cfg(vision: bool) -> CompactionConfig {
        // window 4000 → reserve max(600, 1000) = 1000 → threshold 3000; keeps ~800 recent.
        let mut c = CompactionConfig::for_window(4_000, "cheap", vision);
        c.keep_recent = 1_500;
        c.shake_protect = 1_000;
        c.shake_min_savings = 500;
        c
    }

    #[test]
    fn cuts_never_split_a_call_from_its_result() {
        let ev = long_log();
        for c in cut_points(&ev, 0) {
            assert!(!unfinished_calls(&ev, 0, c), "cut {c} splits a call");
            assert!(matches!(
                ev[c].1,
                SessionEvent::UserMessage { .. }
                    | SessionEvent::AssistantTextDelta { .. }
                    | SessionEvent::ToolCallStarted { .. }
            ));
        }
        let cut = choose_cut(&ev, 0, 1_500).unwrap();
        let tail: u64 = ev[cut..]
            .iter()
            .map(|(_, e)| event_tokens(e, &HashSet::new()))
            .sum();
        assert!(tail >= 1_500, "kept {tail} tokens");
        assert!(cut > 0);
    }

    #[test]
    fn threshold_and_windows() {
        let c = CompactionConfig::for_window(128_000, "m", false);
        assert_eq!(c.threshold(), 128_000 - 19_200);
        assert!(c.precompact_from() < c.threshold());
        assert_eq!(context_window("claude-opus-5"), 200_000);
        assert_eq!(context_window("who-knows"), 128_000);
        assert!(supports_images("deepseek-v4.1-flash") && supports_images("mimo-v2"));
        assert!(!supports_images("glm-4.5"));
    }

    #[test]
    fn shake_stubs_old_outputs_and_rebuilds_identically() {
        let mut ev = long_log();
        let (calls, saved) = plan_shake(&ev, 0, 1_000);
        assert!(
            calls.len() >= 4 && saved > 3_000,
            "{} calls, saved {saved}",
            calls.len()
        );
        // The newest output is protected.
        assert!(!calls.iter().any(|c| c.0 == "c5"));
        let before = messages_tokens(&history::build_messages("sys", &ev));
        ev.push((
            ev.len() as u64 + 1,
            SessionEvent::Shaken {
                calls,
                tokens_before: before,
                tokens_after: 0,
            },
        ));
        let a = history::build_messages("sys", &ev);
        let b = history::build_messages("sys", &ev);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        assert!(messages_tokens(&a) < before / 2);
        assert!(
            a.iter()
                .any(|m| m.content.as_deref() == Some(history::SHAKE_STUB))
        );
    }

    fn cx<'a>(llm: &'a ScriptedLlm, cfg: &'a CompactionConfig) -> Ctx<'a> {
        Ctx {
            backend: llm,
            cfg,
            system: "sys",
            model: "main",
            memory: None,
            pre: None,
            context_hint: None,
        }
    }

    #[tokio::test]
    async fn below_the_threshold_nothing_happens() {
        let ev = numbered(vec![user(&TurnId::new(), "hi")]);
        let llm = ScriptedLlm::new(vec![]);
        let cfg = small_cfg(false);
        let out = run(&cx(&llm, &cfg), &ev, Mode::Auto, None).await.unwrap();
        assert!(out.events.is_empty());
        assert!(llm.requests().is_empty());
    }

    #[tokio::test]
    async fn shake_alone_is_used_when_it_frees_enough() {
        // One huge old output: stubbing it is enough, so no model is called.
        let t = TurnId::new();
        let mut ev = vec![user(&t, "a")];
        ev.extend(tool(&t, "old", "big.txt", &"y".repeat(9_000)));
        ev.extend(reply(&t, "ok"));
        let t2 = TurnId::new();
        ev.push(user(&t2, "b"));
        ev.extend(tool(&t2, "new", "small.txt", &"z".repeat(3_200)));
        ev.extend(reply(&t2, "ok"));
        let ev = numbered(ev);
        let llm = ScriptedLlm::new(vec![]);
        let mut cfg = small_cfg(false);
        cfg.shake_protect = 500;
        let out = run(&cx(&llm, &cfg), &ev, Mode::Auto, None).await.unwrap();
        assert!(
            matches!(out.events.as_slice(), [SessionEvent::Shaken { calls, .. }] if calls.len() == 1 && calls[0].0 == "old")
        );
        assert!(llm.requests().is_empty());
    }

    #[tokio::test]
    async fn summary_replaces_old_history_and_keeps_the_tail() {
        let ev = long_log();
        let llm = ScriptedLlm::new(vec![say(
            "## Goal\nport the code\n## Progress\n### Done\nread f0..f3\n## Next Steps\nfinish",
        )]);
        let mut cfg = small_cfg(false);
        cfg.method = Method::Summary;
        let out = run(&cx(&llm, &cfg), &ev, Mode::Manual, Some("the port"))
            .await
            .unwrap();
        let [
            SessionEvent::Compacted {
                method,
                summary,
                first_kept_seq,
                tokens_before,
                tokens_after,
                files_read,
                manual,
                focus,
                ..
            },
        ] = out.events.as_slice()
        else {
            panic!("{:?}", out.events.len());
        };
        assert_eq!(*method, wot_protocol::CompactMethod::Summary);
        assert!(summary.contains("## Goal") && summary.contains("<read-files>"));
        assert!(files_read.iter().any(|f| f == "f0.rs"));
        assert!(*manual && focus.as_deref() == Some("the port"));
        assert!(tokens_after < tokens_before);
        // The summarizer saw the transcript and the focus.
        let req = &llm.requests()[0];
        assert_eq!(req.model, "cheap");
        let prompt = req.messages[1].content.clone().unwrap();
        assert!(prompt.contains("[User]: task 0") && prompt.contains("focus on: the port"));

        // Rebuilt history: system, summary, then only events from first_kept_seq.
        let mut all = ev.clone();
        all.push((all.len() as u64 + 1, out.events[0].clone()));
        let m = history::build_messages("sys", &all);
        assert!(
            m[1].content
                .as_deref()
                .unwrap()
                .contains("compacted into the summary")
        );
        assert!(
            !m.iter()
                .any(|x| x.content.as_deref().is_some_and(|c| c.contains("task 0")))
        );
        assert!(m.iter().any(|x| x.content.as_deref() == Some("task 5")));
        assert!(*first_kept_seq > 1);
    }

    #[tokio::test]
    async fn snap_renders_frames_without_calling_a_model() {
        let ev = long_log();
        let llm = ScriptedLlm::new(vec![]);
        let cfg = small_cfg(true);
        // Frames cost ~5k tokens each, far more than this tiny log: snap is rejected as no progress
        // and (with no scripted reply) the summary fallback has nothing to say either.
        let r = run(&cx(&llm, &cfg), &ev, Mode::Manual, None).await;
        assert!(r.is_err());

        // With a big log the pages are worth it.
        let mut big = Vec::new();
        for i in 0..40 {
            let t = TurnId::new();
            big.push(user(&t, &format!("task {i}")));
            big.extend(tool(&t, &format!("c{i}"), "f.rs", &"word ".repeat(2000)));
            big.extend(reply(&t, "done"));
        }
        let big = numbered(big);
        let llm = ScriptedLlm::new(vec![]);
        let mut cfg = CompactionConfig::for_window(400_000, "cheap", true);
        cfg.keep_recent = 20_000;
        cfg.snap_scale = 1;
        cfg.frame_tokens = 1_100; // what DeepSeek V4.1 Flash bills per page
        let out = run(&cx(&llm, &cfg), &big, Mode::Manual, None)
            .await
            .unwrap();
        let [
            SessionEvent::Compacted {
                method,
                frames,
                archive,
                tokens_after,
                tokens_before,
                ..
            },
        ] = out.events.as_slice()
        else {
            panic!()
        };
        assert_eq!(*method, wot_protocol::CompactMethod::Snap);
        assert!(!frames.is_empty() && archive.contains("[User]: task 0"));
        assert!(tokens_after < tokens_before);
        assert!(llm.requests().is_empty(), "snap must not call a model");
        let mut all = big.clone();
        all.push((all.len() as u64 + 1, out.events[0].clone()));
        let m = history::build_messages("sys", &all);
        assert_eq!(m[1].media.len(), frames.len());
        let wire = serde_json::to_value(&m[1]).unwrap();
        assert_eq!(wire["content"][1]["type"], "image_url");
    }

    struct Remote;
    impl LlmBackend for Remote {
        fn stream<'a>(
            &'a self,
            _: &'a crate::llm::ChatRequest,
            _: Option<&'a str>,
        ) -> futures_util::future::BoxFuture<'a, Result<crate::llm::LlmStream, LlmError>> {
            Box::pin(async { Err(LlmError::Api("no local model calls expected".into())) })
        }
        fn compact_remote<'a>(
            &'a self,
            _: &'a str,
            _: &'a [ChatMessage],
        ) -> futures_util::future::BoxFuture<
            'a,
            Result<Option<crate::llm::RemoteCompaction>, LlmError>,
        > {
            Box::pin(async {
                Ok(Some(crate::llm::RemoteCompaction {
                    summary: "server-side summary".into(),
                }))
            })
        }
    }

    #[tokio::test]
    async fn a_provider_native_compaction_wins_in_auto() {
        let ev = long_log();
        let cfg = small_cfg(true);
        let cx = Ctx {
            backend: &Remote,
            cfg: &cfg,
            system: "sys",
            model: "main",
            memory: None,
            pre: None,
            context_hint: None,
        };
        let out = run(&cx, &ev, Mode::Manual, None).await.unwrap();
        let [
            SessionEvent::Compacted {
                method, summary, ..
            },
        ] = out.events.as_slice()
        else {
            panic!()
        };
        assert_eq!(*method, wot_protocol::CompactMethod::Remote);
        assert_eq!(summary, "server-side summary");
    }

    #[tokio::test]
    async fn a_ready_background_summary_is_committed_without_a_model_call() {
        let ev = long_log();
        let llm = ScriptedLlm::new(vec![say("## Goal\nbackground summary text, long enough")]);
        let mut cfg = small_cfg(false);
        cfg.method = Method::Summary;
        let pre = precompute(&cx(&llm, &cfg), &ev).await.unwrap();
        assert_eq!(llm.requests().len(), 1);
        let mut c = cx(&llm, &cfg);
        c.pre = Some(pre);
        let out = run(&c, &ev, Mode::Manual, None).await.unwrap();
        let [SessionEvent::Compacted { summary, .. }] = out.events.as_slice() else {
            panic!()
        };
        assert!(summary.contains("background summary text"));
        assert_eq!(llm.requests().len(), 1, "no second summarizer call");
    }

    #[test]
    fn context_tokens_matches_the_build_based_estimate() {
        // No `Usage` events: `context_tokens` is exactly the message estimate,
        // so it must equal the old build-then-sum result on every fixture.
        let check = |ev: &Events| {
            assert_eq!(
                context_tokens("sys", ev),
                messages_tokens(&history::build_messages("sys", ev)),
            );
        };
        check(&long_log());
        // Rewound log: the len-only walk sees the same active events.
        let mut rewound = long_log();
        let n = rewound.len() as u64;
        rewound.push((n + 1, SessionEvent::Rewound { to_seq: 10 }));
        check(&rewound);

        // Split deltas (coalescing/rounding), recalled text riding on a user
        // message, a raw-string tool call left unresolved (-> synthetic
        // result), and a shaken output.
        let t = TurnId::new();
        let mut ev = vec![
            user(&t, "hello"),
            SessionEvent::MemoryRecalled {
                turn: t.clone(),
                text: "[Memory] a".into(),
                count: 1,
            },
            SessionEvent::SkillsChanged {
                turn: t.clone(),
                text: "[Skills] b".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "a".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "bc".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "defg".into(),
            },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: ToolCallId("raw".into()),
                tool: "bash".into(),
                args: serde_json::Value::String("{bad json".into()),
            },
            // Mid-batch steer: seq sits between a tool call and its
            // result, so both token walkers must defer it exactly like
            // the builder (parity asserted by `check` below).
            SessionEvent::SteerReceived {
                turn: TurnId::new(),
                id: "steer-a".into(),
                from_bot: "default".into(),
                text: "mid-batch steering note".into(),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallStarted {
                turn: t.clone(),
                call: ToolCallId("done".into()),
                tool: "read".into(),
                args: json!({"path": "x".repeat(41)}),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            SessionEvent::ToolCallFinished {
                diff: String::new(),
                turn: t.clone(),
                call: ToolCallId("done".into()),
                ok: true,
                output: "y".repeat(4000),
            },
            SessionEvent::SteerReceived {
                turn: TurnId::new(),
                id: "steer-b".into(),
                from_bot: "default".into(),
                text: "after the batch".into(),
            },
            SessionEvent::AssistantTextDelta {
                turn: t.clone(),
                text: "final".into(),
            },
            SessionEvent::AssistantMessageDone { turn: t.clone() },
            user(&TurnId::new(), "next"),
        ];
        ev.push(SessionEvent::Shaken {
            calls: vec![ToolCallId("done".into())],
            tokens_before: 1,
            tokens_after: 0,
        });
        check(&numbered(ev));

        // Compacted history with image frames replaces everything before
        // `first_kept_seq`; recalled text after it rides on the summary user
        // message.
        let t2 = TurnId::new();
        let mut evs = vec![user(&t2, "old task")];
        evs.extend(reply(&t2, "old answer"));
        let kept_index = evs.len();
        evs.push(user(&t2, "kept task"));
        evs.push(SessionEvent::MemoryRecalled {
            turn: t2.clone(),
            text: "[Memory] kept".into(),
            count: 1,
        });
        evs.push(SessionEvent::Compacted {
            method: wot_protocol::CompactMethod::Snap,
            summary: "the summary".into(),
            first_kept_seq: kept_index as u64 + 1,
            tokens_before: 10,
            tokens_after: 5,
            files_read: vec![],
            files_modified: vec![],
            frames: vec!["aaaa".into(), "bb".into(), "c".into()],
            archive: String::new(),
            saved_memories: 0,
            focus: None,
            manual: false,
        });
        evs.extend(reply(&t2, "kept answer"));
        check(&numbered(evs));
    }
}
