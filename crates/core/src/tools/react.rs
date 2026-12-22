//! The `react` tool: a wot reacts to the user's current message with one emoji.
//!
//! Like `secret request`, execution is intercepted in the agent loop
//! (`agent.rs`): the loop owns the journal, the session and the turn in
//! progress, and appending `MessageReacted` there keeps the event log the
//! single writer. This module owns the spec and the pure validation /
//! dedupe / cap rules the intercept applies. The tool's own `call` is a
//! backstop that is never reached for a registered `react` call.

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::{Risk, Tool, ToolCtx, ToolResult};
use crate::llm::ToolSpec;

/// Most distinct reactions one user message may carry.
pub const MAX_REACTIONS_PER_MESSAGE: usize = 8;

pub struct ReactTool;

/// Validate a model-supplied emoji, returning the trimmed form to store.
///
/// Rules: after trimming, 1–12 chars and at most 32 bytes, no whitespace
/// or control characters, and not all-ASCII (so plain text like `hello`
/// or `!` is rejected while multi-codepoint emoji — `❤️`, `👍🏽`,
/// `🇮🇳`, `👨‍👩‍👧` — pass).
pub fn validate_emoji(raw: &str) -> Result<String, String> {
    let emoji = raw.trim();
    if emoji.is_empty() {
        return Err("`emoji` is empty: pass exactly one emoji".into());
    }
    if emoji.chars().count() > 12 {
        return Err("`emoji` is too long: pass exactly one emoji".into());
    }
    if emoji.len() > 32 {
        return Err("`emoji` is too long: pass exactly one emoji".into());
    }
    if emoji.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("`emoji` must be a single emoji with no spaces".into());
    }
    if emoji.is_ascii() {
        return Err("`emoji` must be an emoji, not plain text".into());
    }
    Ok(emoji.to_owned())
}

/// What the intercept should do with a validated emoji, given the distinct
/// reactions already on the message (in the order they were added).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionDecision {
    /// Append a `MessageReacted` event.
    Append,
    /// Already reacted with this emoji; reply ok without appending.
    Already,
}

/// Dedupe first, then the distinct-reaction cap.
pub fn decide(existing: &[String], emoji: &str) -> Result<ReactionDecision, String> {
    if existing.iter().any(|e| e == emoji) {
        return Ok(ReactionDecision::Already);
    }
    if existing.len() >= MAX_REACTIONS_PER_MESSAGE {
        return Err(format!(
            "This message already has {MAX_REACTIONS_PER_MESSAGE} reactions"
        ));
    }
    Ok(ReactionDecision::Append)
}

impl Tool for ReactTool {
    fn name(&self) -> &str {
        "react"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "react".into(),
            description: "React to the user's latest message with a single emoji, like a \
                teammate in chat: 👍/👀 to acknowledge a request, ✅ when it's done, ❤️/😂 \
                for thanks or humour, 🎉 for good news. Cheap and encouraged; call it alongside \
                your other work. It never replaces a needed reply. A message with text whose only \
                call is `react` ends your turn, so if work remains, call those tools in the same \
                message. Pass exactly one emoji."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "emoji": {"type": "string", "description": "Exactly one emoji, e.g. 👍 or ❤️"}
                },
                "required": ["emoji"]
            }),
        }
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn risk(&self, _: &Value, _: &std::path::Path) -> Risk {
        Risk::ReadOnly
    }

    fn call<'a>(&'a self, _ctx: &'a ToolCtx, _args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            // The agent loop intercepts every `react` call (it appends the
            // `MessageReacted` event); reaching here means it did not.
            ToolResult::err("react is handled by the agent loop")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_single_emojis_and_rejects_text() {
        for ok in ["👍", "❤️", "👍🏽", "🇮🇳", "👨‍👩‍👧", "  🎉  "] {
            assert!(validate_emoji(ok).is_ok(), "{ok:?}");
        }
        assert_eq!(validate_emoji("  🎉  ").unwrap(), "🎉");
        for bad in [
            "",
            "   ",
            "hello",
            "!",
            "a",
            "1",
            "👍 👍",
            "🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉🎉",
        ] {
            assert!(validate_emoji(bad).is_err(), "{bad:?}");
        }
        // Over the 32-byte bound even within the char bound.
        assert!(validate_emoji("👍🏽👍🏽👍🏽👍🏽👍🏽👍🏽👍🏽👍🏽👍🏽").is_err());
    }

    #[test]
    fn decide_dedupes_then_caps_at_eight_distinct() {
        assert_eq!(decide(&[], "👍").unwrap(), ReactionDecision::Append);
        assert_eq!(
            decide(&["👍".into()], "👍").unwrap(),
            ReactionDecision::Already
        );
        let eight: Vec<String> = (0..8).map(|i| format!("👍{i}")).collect();
        // An existing emoji at the cap is still "already", not the cap error.
        assert_eq!(decide(&eight, "👍0").unwrap(), ReactionDecision::Already);
        assert_eq!(
            decide(&eight, "🎉").unwrap_err(),
            "This message already has 8 reactions"
        );
    }
}
