//! Streaming LLM clients. Provider-neutral request/event types live here.

pub mod agents;
pub mod claude_code;
pub(crate) mod cli_process;
pub mod dsml;
pub mod embeddings;
pub mod live;
pub mod omp_cli;
pub mod openai;
pub mod opencode;
pub mod opencode_cli;
mod opencode_server;
pub mod prompt_protocol;
pub mod sse;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("missing API key (set {0})")]
    MissingKey(&'static str),
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("provider returned {status}: {body}")]
    Status { status: u16, body: String },
    #[error("provider error: {0}")]
    Api(String),
    #[error("bad stream payload: {0}")]
    Parse(#[from] serde_json::Error),
}

impl LlmError {
    /// Worth failing over to the next model in the role's fallback chain.
    pub fn should_fail_over(&self) -> bool {
        match self {
            LlmError::Status { status, .. } => *status == 429 || *status >= 500,
            LlmError::Http(_) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolCallMsg {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub function: FunctionCall,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionCall {
    pub name: String,
    /// JSON-encoded arguments string, as the OpenAI wire format requires.
    pub arguments: String,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: &'static str,
    pub content: Option<String>,
    pub tool_calls: Option<Vec<ToolCallMsg>>,
    pub tool_call_id: Option<String>,
    /// Base64 PNGs sent after the text as `image_url` parts (user messages only).
    /// Shared: cloning a message (failover retry, recorded requests) must
    /// not deep-clone megabytes of frames.
    pub images: Arc<Vec<String>>,
}

fn empty_images() -> Arc<Vec<String>> {
    static EMPTY: std::sync::LazyLock<Arc<Vec<String>>> =
        std::sync::LazyLock::new(|| Arc::new(Vec::new()));
    EMPTY.clone()
}

fn empty_tool_specs() -> Arc<Vec<ToolSpec>> {
    static EMPTY: std::sync::LazyLock<Arc<Vec<ToolSpec>>> =
        std::sync::LazyLock::new(|| Arc::new(Vec::new()));
    EMPTY.clone()
}

/// `content` parts for a message with images, serialized straight from the
/// shared frames (no intermediate `Value` copies of each base64 payload).
struct ImageParts<'a> {
    text: &'a str,
    images: &'a [String],
}

impl Serialize for ImageParts<'_> {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeSeq;
        let mut seq = ser.serialize_seq(Some(self.images.len() + 1))?;
        seq.serialize_element(&serde_json::json!({"type": "text", "text": self.text}))?;
        for img in self.images {
            struct ImageUrl<'a>(&'a str);
            impl Serialize for ImageUrl<'_> {
                fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
                    use serde::ser::SerializeMap;
                    let mut m = ser.serialize_map(Some(1))?;
                    m.serialize_entry("url", &format!("data:image/png;base64,{}", self.0))?;
                    m.end()
                }
            }
            struct ImagePart<'a>(ImageUrl<'a>);
            impl Serialize for ImagePart<'_> {
                fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
                    use serde::ser::SerializeMap;
                    let mut m = ser.serialize_map(Some(2))?;
                    m.serialize_entry("type", "image_url")?;
                    m.serialize_entry("image_url", &self.0)?;
                    m.end()
                }
            }
            seq.serialize_element(&ImagePart(ImageUrl(img)))?;
        }
        seq.end()
    }
}

impl Serialize for ChatMessage {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = ser.serialize_map(None)?;
        m.serialize_entry("role", self.role)?;
        if self.images.is_empty() {
            if let Some(c) = &self.content {
                m.serialize_entry("content", c)?;
            }
        } else {
            m.serialize_entry(
                "content",
                &ImageParts {
                    text: self.content.as_deref().unwrap_or(""),
                    images: &self.images,
                },
            )?;
        }
        if let Some(t) = &self.tool_calls {
            m.serialize_entry("tool_calls", t)?;
        }
        if let Some(t) = &self.tool_call_id {
            m.serialize_entry("tool_call_id", t)?;
        }
        m.end()
    }
}

impl ChatMessage {
    fn new(role: &'static str, content: Option<String>) -> Self {
        Self {
            role,
            content,
            tool_calls: None,
            tool_call_id: None,
            images: empty_images(),
        }
    }
    pub fn user_with_images(text: impl Into<String>, images: Arc<Vec<String>>) -> Self {
        Self {
            images,
            ..Self::new("user", Some(text.into()))
        }
    }
    pub fn system(text: impl Into<String>) -> Self {
        Self::new("system", Some(text.into()))
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self::new("user", Some(text.into()))
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self::new("assistant", Some(text.into()))
    }
    pub fn assistant_tool_calls(text: Option<String>, calls: Vec<ToolCallMsg>) -> Self {
        Self {
            tool_calls: Some(calls),
            ..Self::new("assistant", text)
        }
    }
    pub fn tool_result(call_id: impl Into<String>, output: impl Into<String>) -> Self {
        Self {
            tool_call_id: Some(call_id.into()),
            ..Self::new("tool", Some(output.into()))
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema for the arguments.
    pub parameters: Value,
}

impl ToolSpec {
    pub(crate) fn to_wire(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            }
        })
    }
}

/// How hard the model should think, in the full vocabulary the OpenCode Go
/// `/v1/models` endpoint advertises per model (`capabilities.reasoning.effort`).
/// `Effort::None` (wire `"none"`, explicitly off) is distinct from
/// `Option::<Effort>::None` (Auto: don't send the parameter at all).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    None,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub const ALL: [Effort; 7] = [
        Effort::None,
        Effort::Minimal,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::None => "none",
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

impl std::fmt::Display for Effort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Effort {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" => Ok(Effort::None),
            "minimal" => Ok(Effort::Minimal),
            "low" => Ok(Effort::Low),
            "medium" | "med" => Ok(Effort::Medium),
            "high" => Ok(Effort::High),
            "xhigh" => Ok(Effort::XHigh),
            "max" => Ok(Effort::Max),
            other => Err(format!(
                "unknown effort {other:?}; expected none, minimal, low, medium, high, xhigh or max"
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    /// Shared so a failover retry (and recorded test requests) clone the
    /// `Arc`, not every tool schema.
    pub tools: Arc<Vec<ToolSpec>>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    /// Sent as `reasoning_effort` when set.
    pub reasoning_effort: Option<Effort>,
}

impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<ChatMessage>) -> Self {
        Self {
            model: model.into(),
            messages,
            tools: empty_tool_specs(),
            max_tokens: None,
            temperature: None,
            reasoning_effort: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
}

/// Provider-neutral stream event.
#[derive(Debug, Clone, PartialEq)]
pub enum LlmEvent {
    TextDelta(String),
    ReasoningDelta(String),
    ToolCallDelta {
        index: u32,
        id: Option<String>,
        name: Option<String>,
        arguments: Option<String>,
    },
    Usage(TokenUsage),
    Finish(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssembledToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON arguments string.
    pub arguments: String,
}

/// Stitches streamed `ToolCallDelta`s back into whole calls.
#[derive(Default)]
pub struct ToolCallAssembler {
    calls: Vec<(u32, AssembledToolCall)>,
}

impl ToolCallAssembler {
    pub fn push(&mut self, ev: &LlmEvent) {
        let LlmEvent::ToolCallDelta {
            index,
            id,
            name,
            arguments,
        } = ev
        else {
            return;
        };
        let pos = match self.calls.iter().position(|(i, _)| i == index) {
            Some(p) => p,
            None => {
                self.calls.push((
                    *index,
                    AssembledToolCall {
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                    },
                ));
                self.calls.len() - 1
            }
        };
        let call = &mut self.calls[pos].1;
        if let Some(id) = id {
            call.id = id.clone();
        }
        if let Some(name) = name {
            call.name.push_str(name);
        }
        if let Some(args) = arguments {
            call.arguments.push_str(args);
        }
    }

    pub fn finish(mut self) -> Vec<AssembledToolCall> {
        self.calls.sort_by_key(|(i, _)| *i);
        self.calls.into_iter().map(|(_, c)| c).collect()
    }
}

/// Receiver of a live completion stream. A mid-stream failure arrives as `Err`.
pub type LlmStream = tokio::sync::mpsc::Receiver<Result<LlmEvent, LlmError>>;

/// Anything that can stream a chat completion. Lets the agent loop be tested
/// with a scripted backend and lets providers be swapped per model role.
pub trait LlmBackend: Send + Sync {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session_id: Option<&'a str>,
    ) -> futures_util::future::BoxFuture<'a, Result<LlmStream, LlmError>>;

    /// Provider-native compaction (e.g. a subscription provider that compacts server-side).
    /// `Ok(None)` = this backend has none, so the local tiers run. The OpenCode Go backend has
    /// none today; this is the seam for Claude/Codex subscriptions.
    fn compact_remote<'a>(
        &'a self,
        _model: &'a str,
        _messages: &'a [ChatMessage],
    ) -> futures_util::future::BoxFuture<'a, Result<Option<RemoteCompaction>, LlmError>> {
        Box::pin(async { Ok(None) })
    }
}

/// The result of a provider-native compaction: text that replaces the compacted history.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteCompaction {
    pub summary: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_interleaved_tool_call_fragments() {
        let mut a = ToolCallAssembler::default();
        let d = |index, id: Option<&str>, name: Option<&str>, args: Option<&str>| {
            LlmEvent::ToolCallDelta {
                index,
                id: id.map(Into::into),
                name: name.map(Into::into),
                arguments: args.map(Into::into),
            }
        };
        a.push(&d(0, Some("c0"), Some("read"), Some("{\"pa")));
        a.push(&d(1, Some("c1"), Some("bash"), Some("{}")));
        a.push(&d(0, None, None, Some("th\":\"x\"}")));
        let calls = a.finish();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments, "{\"path\":\"x\"}");
        assert_eq!(calls[1].name, "bash");
    }

    #[test]
    fn effort_parses_and_displays() {
        assert_eq!("HIGH".parse::<Effort>().unwrap(), Effort::High);
        assert_eq!(" med ".parse::<Effort>().unwrap(), Effort::Medium);
        assert!("turbo".parse::<Effort>().is_err());
        assert_eq!(Effort::Low.to_string(), "low");
        assert_eq!(
            serde_json::to_string(&Effort::Medium).unwrap(),
            "\"medium\""
        );
        // Full API vocabulary; stored low/medium/high keep parsing (above).
        for (wire, want) in [
            ("none", Effort::None),
            ("minimal", Effort::Minimal),
            ("low", Effort::Low),
            ("medium", Effort::Medium),
            ("high", Effort::High),
            ("xhigh", Effort::XHigh),
            ("max", Effort::Max),
        ] {
            assert_eq!(wire.parse::<Effort>().unwrap(), want);
            assert_eq!(want.as_str(), wire);
            assert_eq!(serde_json::to_string(&want).unwrap(), format!("\"{wire}\""));
            assert_eq!(
                serde_json::from_str::<Effort>(&format!("\"{wire}\"")).unwrap(),
                want
            );
        }
        // Effort::None (explicit off) is distinct from Option::None (Auto).
        assert_ne!(Some(Effort::None), None::<Effort>);
        assert_eq!(Effort::ALL.len(), 7);
    }

    #[test]
    fn failover_classification() {
        assert!(
            LlmError::Status {
                status: 429,
                body: String::new()
            }
            .should_fail_over()
        );
        assert!(
            !LlmError::Status {
                status: 400,
                body: String::new()
            }
            .should_fail_over()
        );
    }
}
