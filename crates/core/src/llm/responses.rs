//! OpenAI-style `responses` streaming client, for models whose only native API is Responses
//! (Meta's `muse-ember-1.1` on OpenCode Go). Beside [`super::openai`], sharing its request and
//! SSE plumbing; the event stream is mapped onto the same [`LlmEvent`]s so the agent loop cannot
//! tell the two apart.
//!
//! Stateless: `store: false` and the whole history every time, serialized deterministically so
//! the provider's prompt cache sees a stable prefix. Reasoning items are not replayed.
//!
//! Media shapes (confirmed live against `muse-ember-1.1`, see `docs` in the PR):
//!
//! | kind  | part |
//! |---|---|
//! | image | `{"type":"input_image","image_url":"data:<mime>;base64,<b64>"}` |
//! | video | `{"type":"input_video","video_url":"data:video/mp4;base64,<b64>"}` |
//! | PDF   | `{"type":"input_file","filename":"a.pdf","file_data":"data:application/pdf;base64,<b64>"}` |
//!
//! `image_url` and `video_url` are plain strings here, not `{url}` objects as in chat-completions.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde::ser::{SerializeMap, SerializeSeq, Serializer};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::media::{Media, MediaKind};
use super::openai::{post_json, pump_sse};
use super::{ChatMessage, ChatRequest, LlmBackend, LlmError, LlmEvent, LlmStream, TokenUsage};

pub struct Responses {
    http: reqwest::Client,
    url: String,
    api_key: String,
}

impl Responses {
    pub fn new(url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            url: url.into(),
            api_key: api_key.into(),
        }
    }

    /// Start a streaming response. `x-opencode-session` is always sent (OpenCode Go refuses
    /// requests without it): the caller's id, else a fresh one for this request.
    pub async fn stream(
        &self,
        req: &ChatRequest,
        session_header: Option<&str>,
    ) -> Result<mpsc::Receiver<Result<LlmEvent, LlmError>>, LlmError> {
        let body = Body::new(req);
        let fresh;
        let session = match session_header {
            Some(id) => id,
            None => {
                fresh = wot_protocol::TurnId::new().0;
                &fresh
            }
        };
        let resp = post_json(&self.http, &self.url, &self.api_key, Some(session), &body).await?;

        let completed = Arc::new(AtomicBool::new(false));
        let seen = completed.clone();
        let mut state = State::default();
        Ok(pump_sse(
            resp,
            move |data| {
                let events = state.event(data)?;
                if state.done {
                    seen.store(true, Ordering::Relaxed);
                }
                Ok(events)
            },
            move || {
                (!completed.load(Ordering::Relaxed)).then(|| {
                    LlmError::Api("the response stream ended before it completed".to_owned())
                })
            },
        ))
    }
}

impl LlmBackend for Responses {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(Responses::stream(self, req, session_id))
    }
}

// ------------------------------------------------------------------ request

/// A struct, not `json!`, so media serializes straight from its shared base64.
#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<String>,
    input: Input<'a>,
    stream: bool,
    store: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<Value>,
}

impl<'a> Body<'a> {
    fn new(req: &'a ChatRequest) -> Self {
        // The frozen system prompt rides as `instructions`; any system message that is not at
        // the start stays in place as a system item.
        let lead = req
            .messages
            .iter()
            .take_while(|m| m.role == "system")
            .count();
        let instructions = (lead > 0).then(|| {
            req.messages[..lead]
                .iter()
                .filter_map(|m| m.content.as_deref())
                .collect::<Vec<_>>()
                .join("\n\n")
        });
        Self {
            model: &req.model,
            instructions,
            input: Input(&req.messages[lead..]),
            stream: true,
            store: false,
            tools: req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })
                })
                .collect(),
            max_output_tokens: req.max_tokens,
            temperature: req.temperature,
            reasoning: req
                .reasoning_effort
                .map(|e| json!({ "effort": e.as_str() })),
        }
    }
}

struct Input<'a>(&'a [ChatMessage]);

impl Serialize for Input<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut seq = ser.serialize_seq(None)?;
        for m in self.0 {
            match m.role {
                "assistant" => {
                    if let Some(text) = m.content.as_deref().filter(|t| !t.is_empty()) {
                        seq.serialize_element(&json!({
                            "type": "message",
                            "role": "assistant",
                            "content": [{"type": "output_text", "text": text}],
                        }))?;
                    }
                    for c in m.tool_calls.iter().flatten() {
                        seq.serialize_element(&json!({
                            "type": "function_call",
                            "call_id": c.id,
                            "name": c.function.name,
                            "arguments": c.function.arguments,
                        }))?;
                    }
                }
                "tool" => seq.serialize_element(&json!({
                    "type": "function_call_output",
                    "call_id": m.tool_call_id.as_deref().unwrap_or(""),
                    "output": m.content.as_deref().unwrap_or(""),
                }))?,
                role => seq.serialize_element(&Item(role, m))?,
            }
        }
        seq.end()
    }
}

/// A `message` item: the text, then each media part.
struct Item<'a>(&'a str, &'a ChatMessage);

impl Serialize for Item<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut m = ser.serialize_map(Some(3))?;
        m.serialize_entry("type", "message")?;
        m.serialize_entry("role", self.0)?;
        m.serialize_entry("content", &Parts(self.1))?;
        m.end()
    }
}

struct Parts<'a>(&'a ChatMessage);

impl Serialize for Parts<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let mut seq = ser.serialize_seq(Some(self.0.media.len() + 1))?;
        seq.serialize_element(&json!({
            "type": "input_text",
            "text": self.0.content.as_deref().unwrap_or(""),
        }))?;
        for media in self.0.media.iter() {
            seq.serialize_element(&Part(media))?;
        }
        seq.end()
    }
}

/// `data:<mime>;base64,<payload>`, written without building the string.
struct DataUrl<'a>(&'a Media);

impl Serialize for DataUrl<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        ser.collect_str(&format_args!("data:{};base64,{}", self.0.mime, self.0.data))
    }
}

struct Part<'a>(&'a Media);

impl Serialize for Part<'_> {
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        let media = self.0;
        match media.kind() {
            // Compaction frames and anything unclassified are images.
            Some(MediaKind::Image) | None => {
                let mut m = ser.serialize_map(Some(2))?;
                m.serialize_entry("type", "input_image")?;
                m.serialize_entry("image_url", &DataUrl(media))?;
                m.end()
            }
            Some(MediaKind::Video) => {
                let mut m = ser.serialize_map(Some(2))?;
                m.serialize_entry("type", "input_video")?;
                m.serialize_entry("video_url", &DataUrl(media))?;
                m.end()
            }
            Some(MediaKind::Pdf) => {
                let mut m = ser.serialize_map(Some(3))?;
                m.serialize_entry("type", "input_file")?;
                let name = if media.name.is_empty() {
                    "document.pdf"
                } else {
                    media.name.as_str()
                };
                m.serialize_entry("filename", name)?;
                m.serialize_entry("file_data", &DataUrl(media))?;
                m.end()
            }
            // Not sent today (`attachments::api_carries` keeps audio off this API); the
            // OpenAI spelling is the best guess should a model ever need it.
            Some(MediaKind::Audio) => {
                let mut m = ser.serialize_map(Some(2))?;
                m.serialize_entry("type", "input_audio")?;
                m.serialize_entry(
                    "input_audio",
                    &json!({
                        "data": media.data.as_str(),
                        "format": super::chat_completions::audio_format(&media.mime),
                    }),
                )?;
                m.end()
            }
        }
    }
}

// ------------------------------------------------------------------ response

#[derive(Default)]
struct Call {
    started: bool,
    args: bool,
}

/// Stream folding state: which tool calls were announced, and whether it finished.
#[derive(Default)]
struct State {
    calls: HashMap<u64, Call>,
    done: bool,
}

impl State {
    /// One SSE `data:` payload into zero or more events.
    fn event(&mut self, data: &str) -> Result<Vec<LlmEvent>, LlmError> {
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(Vec::new());
        }
        let v: Value = serde_json::from_str(data)?;
        let str_of = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).map(str::to_owned);
        let index = v.get("output_index").and_then(Value::as_u64).unwrap_or(0);
        let mut out = Vec::new();
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "response.output_text.delta" => {
                if let Some(t) = str_of(&v, "delta").filter(|t| !t.is_empty()) {
                    out.push(LlmEvent::TextDelta(t));
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if let Some(t) = str_of(&v, "delta").filter(|t| !t.is_empty()) {
                    out.push(LlmEvent::ReasoningDelta(t));
                }
            }
            "response.output_item.added" | "response.output_item.done" => {
                if let Some(item) = v.get("item") {
                    self.item(index, item, &mut out);
                }
            }
            "response.function_call_arguments.delta" => {
                if let Some(d) = str_of(&v, "delta").filter(|d| !d.is_empty()) {
                    self.calls.entry(index).or_default().args = true;
                    out.push(call_delta(index, None, None, Some(d)));
                }
            }
            "response.function_call_arguments.done" => {
                let call = self.calls.entry(index).or_default();
                if !call.args
                    && let Some(a) = str_of(&v, "arguments").filter(|a| !a.is_empty())
                {
                    call.args = true;
                    out.push(call_delta(index, None, None, Some(a)));
                }
            }
            "response.completed" | "response.incomplete" => {
                let incomplete =
                    v.get("type").and_then(Value::as_str) != Some("response.completed");
                let resp = v.get("response").unwrap_or(&Value::Null);
                // Providers that skip the per-item events still list the calls at the end.
                for (i, item) in resp
                    .get("output")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    self.item(i as u64, item, &mut out);
                }
                if let Some(u) = resp.get("usage").filter(|u| u.is_object()) {
                    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
                    out.push(LlmEvent::Usage(TokenUsage {
                        input_tokens: n("input_tokens"),
                        output_tokens: n("output_tokens"),
                        cached_tokens: u
                            .get("input_tokens_details")
                            .and_then(|d| d.get("cached_tokens"))
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                    }));
                }
                let reason = if incomplete {
                    match resp
                        .pointer("/incomplete_details/reason")
                        .and_then(Value::as_str)
                    {
                        Some("content_filter") => "content_filter",
                        _ => "length",
                    }
                } else if self.calls.values().any(|c| c.started) {
                    "tool_calls"
                } else {
                    "stop"
                };
                out.push(LlmEvent::Finish(reason.to_owned()));
                self.done = true;
            }
            "response.failed" => {
                let e = v.pointer("/response/error").unwrap_or(&Value::Null);
                return Err(map_error(e));
            }
            "error" => return Err(map_error(v.get("error").unwrap_or(&v))),
            _ => {}
        }
        Ok(out)
    }

    /// A `function_call` output item: announce it once, then its arguments if none streamed.
    fn item(&mut self, index: u64, item: &Value, out: &mut Vec<LlmEvent>) {
        if item.get("type").and_then(Value::as_str) != Some("function_call") {
            return;
        }
        let text = |k: &str| {
            item.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let call = self.calls.entry(index).or_default();
        if !call.started {
            call.started = true;
            let id = text("call_id").or_else(|| text("id"));
            out.push(call_delta(index, id, text("name"), None));
        }
        if !call.args
            && let Some(a) = text("arguments")
        {
            call.args = true;
            out.push(call_delta(index, None, None, Some(a)));
        }
    }
}

fn call_delta(
    index: u64,
    id: Option<String>,
    name: Option<String>,
    arguments: Option<String>,
) -> LlmEvent {
    LlmEvent::ToolCallDelta {
        index: index as u32,
        id,
        name,
        arguments,
    }
}

/// A provider error mapped onto the kinds the agent already reacts to: rate limits and
/// overload fail over (`Status` 429 / 503), an over-long prompt looks like the HTTP 400 the
/// overflow retry recognises, anything else is a plain provider error.
fn map_error(e: &Value) -> LlmError {
    let field = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("");
    let (code, kind, message) = (field("code"), field("type"), field("message"));
    let message = if message.is_empty() {
        "unknown error"
    } else {
        message
    };
    let has = |needle: &str| code.contains(needle) || kind.contains(needle);
    let status = if has("rate_limit") || has("insufficient_quota") {
        429
    } else if has("context_length") || has("string_above_max_length") {
        400
    } else if has("server_error") || has("overloaded") || has("unavailable") {
        503
    } else {
        return LlmError::Api(message.to_owned());
    };
    let label = if code.is_empty() { kind } else { code };
    LlmError::Status {
        status,
        body: format!("{label}: {message}"),
    }
}

#[cfg(test)]
mod tests;
