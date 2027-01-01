//! OpenAI-compatible `chat/completions` streaming client (OpenCode Go, OpenAI, Ollama, ...).

use super::{LlmBackend, LlmStream};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{ChatRequest, LlmError, LlmEvent, TokenUsage, chat_completions, sse::SseParser};

pub const OPENCODE_GO_CHAT_URL: &str =
    "https://opencode.ai/inference/go/openai/v1/chat/completions";
pub use crate::credentials::OPENCODE_KEY_ENV;
const UA: &str = concat!("sheys-wot/", env!("CARGO_PKG_VERSION"));

pub struct OpenAiCompat {
    http: reqwest::Client,
    chat_url: String,
    api_key: String,
}

impl OpenAiCompat {
    pub fn new(chat_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            chat_url: chat_url.into(),
            api_key: api_key.into(),
        }
    }

    /// OpenCode Go with the key from `OPENCODE_API_KEY`. `WOT_LLM_CHAT_URL` overrides the endpoint.
    pub fn opencode_go_from_env() -> Result<Self, LlmError> {
        let key =
            std::env::var(OPENCODE_KEY_ENV).map_err(|_| LlmError::MissingKey(OPENCODE_KEY_ENV))?;
        let url = std::env::var("WOT_LLM_CHAT_URL").unwrap_or_else(|_| OPENCODE_GO_CHAT_URL.into());
        Ok(Self::new(url, key))
    }

    /// Start a streaming completion. `session_header` is sent as `x-opencode-session`
    /// (a stable id per conversation, required by OpenCode Go).
    ///
    /// The receiver yields events until the stream ends; a mid-stream failure is sent as `Err`.
    pub async fn stream(
        &self,
        req: &ChatRequest,
        session_header: Option<&str>,
    ) -> Result<mpsc::Receiver<Result<LlmEvent, LlmError>>, LlmError> {
        // A struct, not `json!`: the messages serialize straight from their shared base64
        // instead of being copied into a `Value` first (a 20 MB video is ~27 MB of base64).
        #[derive(serde::Serialize)]
        struct Body<'a> {
            model: &'a str,
            messages: chat_completions::Messages<'a>,
            stream: bool,
            stream_options: Value,
            #[serde(skip_serializing_if = "Option::is_none")]
            tools: Option<Vec<Value>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_tokens: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            temperature: Option<f32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            reasoning_effort: Option<&'static str>,
        }
        let body = Body {
            model: &req.model,
            messages: chat_completions::Messages {
                messages: &req.messages,
                style: chat_completions::Style::for_model(&req.model),
            },
            stream: true,
            stream_options: json!({ "include_usage": true }),
            tools: (!req.tools.is_empty()).then(|| req.tools.iter().map(|t| t.to_wire()).collect()),
            max_tokens: req.max_tokens,
            temperature: req.temperature,
            reasoning_effort: req.reasoning_effort.map(|e| e.as_str()),
        };

        let resp = post_json(
            &self.http,
            &self.chat_url,
            &self.api_key,
            session_header,
            &body,
        )
        .await?;
        Ok(pump_sse(resp, parse_chunk, || None))
    }
}

impl LlmBackend for OpenAiCompat {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(OpenAiCompat::stream(self, req, session_id))
    }
}

/// POST `body` as JSON with the bearer key, the UA and (when given) `x-opencode-session`. A
/// non-2xx reply becomes [`LlmError::Status`] with the start of its body. Shared by the
/// chat-completions and Responses clients.
pub(super) async fn post_json(
    http: &reqwest::Client,
    url: &str,
    api_key: &str,
    session_header: Option<&str>,
    body: &impl serde::Serialize,
) -> Result<reqwest::Response, LlmError> {
    let mut rb = http
        .post(url)
        .header(AUTHORIZATION, format!("Bearer {api_key}"))
        .header(CONTENT_TYPE, "application/json")
        .header(USER_AGENT, UA)
        .json(body);
    if let Some(id) = session_header {
        rb = rb.header("x-opencode-session", id);
    }
    let resp = rb.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let mut text = resp.text().await.unwrap_or_default();
        text.truncate(2000);
        return Err(LlmError::Status {
            status: status.as_u16(),
            body: text,
        });
    }
    Ok(resp)
}

/// Read an SSE response on a task, feeding each `data:` payload to `parse`. The receiver ends
/// when the body does; a parse or transport failure is sent as `Err` and stops the stream.
/// `at_end` runs once when the body ends cleanly: `Some(err)` reports a truncated stream.
pub(super) fn pump_sse(
    resp: reqwest::Response,
    mut parse: impl FnMut(&str) -> Result<Vec<LlmEvent>, LlmError> + Send + 'static,
    at_end: impl FnOnce() -> Option<LlmError> + Send + 'static,
) -> mpsc::Receiver<Result<LlmEvent, LlmError>> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        let mut parser = SseParser::default();
        let mut bytes = resp.bytes_stream();
        loop {
            // Also wake when the caller drops the receiver: an idle stream must not hold the
            // connection open until the provider's next chunk.
            let chunk = tokio::select! {
                _ = tx.closed() => return,
                c = bytes.next() => match c {
                    Some(c) => c,
                    None => break,
                },
            };
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Err(e.into())).await;
                    return;
                }
            };
            for data in parser.push(&chunk) {
                match parse(&data) {
                    Ok(events) => {
                        for ev in events {
                            if tx.send(Ok(ev)).await.is_err() {
                                return; // receiver dropped: caller cancelled
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                }
            }
        }
        if let Some(e) = at_end() {
            let _ = tx.send(Err(e)).await;
        }
    });
    rx
}

/// Parse one SSE `data:` payload into zero or more events.
pub fn parse_chunk(data: &str) -> Result<Vec<LlmEvent>, LlmError> {
    let data = data.trim();
    if data == "[DONE]" || data.is_empty() {
        return Ok(Vec::new());
    }
    let v: Value = serde_json::from_str(data)?;

    if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(LlmError::Api(msg.to_owned()));
    }

    let mut out = Vec::new();
    let choice = v.get("choices").and_then(|c| c.get(0));

    if let Some(delta) = choice.and_then(|c| c.get("delta")) {
        for key in ["reasoning_content", "reasoning"] {
            if let Some(t) = delta
                .get(key)
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                out.push(LlmEvent::ReasoningDelta(t.to_owned()));
                break;
            }
        }
        if let Some(t) = delta
            .get("content")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            out.push(LlmEvent::TextDelta(t.to_owned()));
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (pos, c) in calls.iter().enumerate() {
                let f = c.get("function");
                out.push(LlmEvent::ToolCallDelta {
                    index: c.get("index").and_then(Value::as_u64).unwrap_or(pos as u64) as u32,
                    id: c.get("id").and_then(Value::as_str).map(str::to_owned),
                    name: f
                        .and_then(|f| f.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    arguments: f
                        .and_then(|f| f.get("arguments"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                });
            }
        }
    }

    if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        out.push(LlmEvent::Usage(TokenUsage {
            input_tokens: n("prompt_tokens"),
            output_tokens: n("completion_tokens"),
            cached_tokens: u
                .get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }));
    }

    if let Some(reason) = choice
        .and_then(|c| c.get("finish_reason"))
        .and_then(Value::as_str)
    {
        out.push(LlmEvent::Finish(reason.to_owned()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ChatMessage, ToolCallAssembler};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn parses_text_reasoning_usage_and_finish() {
        let ev =
            parse_chunk(r#"{"choices":[{"delta":{"content":"hi","reasoning_content":"hmm"}}]}"#)
                .unwrap();
        assert_eq!(
            ev,
            vec![
                LlmEvent::ReasoningDelta("hmm".into()),
                LlmEvent::TextDelta("hi".into())
            ]
        );

        let ev = parse_chunk(
            r#"{"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":8}}}"#,
        )
        .unwrap();
        assert_eq!(
            ev,
            vec![LlmEvent::Usage(TokenUsage {
                input_tokens: 12,
                output_tokens: 3,
                cached_tokens: 8
            })]
        );

        let ev = parse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#).unwrap();
        assert_eq!(ev, vec![LlmEvent::Finish("stop".into())]);
        assert!(parse_chunk("[DONE]").unwrap().is_empty());
    }

    #[test]
    fn surfaces_in_stream_errors() {
        let err = parse_chunk(r#"{"error":{"message":"quota exceeded"}}"#).unwrap_err();
        assert!(matches!(err, LlmError::Api(m) if m == "quota exceeded"));
    }

    /// One-shot fake server: replies to a single request with `response`, returns the raw request.
    async fn fake_server(response: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let h = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16384];
            let mut req = Vec::new();
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req);
                if let Some(idx) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if req.len() >= idx + 4 + len {
                        break;
                    }
                }
            }
            sock.write_all(response.as_bytes()).await.unwrap();
            sock.shutdown().await.ok();
            String::from_utf8_lossy(&req).into_owned()
        });
        (url, h)
    }

    #[tokio::test]
    async fn streams_text_and_tool_calls_end_to_end() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read\",\"arguments\":\"{\\\"path\\\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\":\\\"a\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\n",
            "data: [DONE]\n\n",
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
            sse.len()
        );
        let (url, server) = fake_server(response).await;

        let client = OpenAiCompat::new(url, "test-key");
        let req = ChatRequest::new("kimi-k3", vec![ChatMessage::user("hi")]);
        let mut rx = client.stream(&req, Some("sess-1")).await.unwrap();

        let (mut text, mut asm, mut finish, mut usage) =
            (String::new(), ToolCallAssembler::default(), None, None);
        while let Some(ev) = rx.recv().await {
            let ev = ev.unwrap();
            match &ev {
                LlmEvent::TextDelta(t) => text.push_str(t),
                LlmEvent::Finish(r) => finish = Some(r.clone()),
                LlmEvent::Usage(u) => usage = Some(*u),
                _ => {}
            }
            asm.push(&ev);
        }
        assert_eq!(text, "Hello");
        assert_eq!(finish.as_deref(), Some("tool_calls"));
        assert_eq!(usage.unwrap().input_tokens, 5);
        let calls = asm.finish();
        assert_eq!(
            (calls[0].name.as_str(), calls[0].arguments.as_str()),
            ("read", "{\"path\":\"a\"}")
        );

        let raw = server.await.unwrap().to_ascii_lowercase();
        assert!(raw.contains("authorization: bearer test-key"));
        assert!(raw.contains("x-opencode-session: sess-1"));
        assert!(raw.contains("user-agent: sheys-wot/"));
        assert!(raw.contains("\"stream\":true"));
    }

    #[tokio::test]
    async fn reasoning_effort_is_sent_only_when_set() {
        use crate::llm::Effort;
        let ok = "data: [DONE]\n\n";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{ok}",
            ok.len()
        );
        for (effort, expect) in [(Some(Effort::High), true), (None, false)] {
            let (url, server) = fake_server(response.clone()).await;
            let client = OpenAiCompat::new(url, "k");
            let mut req = ChatRequest::new("m", vec![ChatMessage::user("x")]);
            req.reasoning_effort = effort;
            let mut rx = client.stream(&req, None).await.unwrap();
            while rx.recv().await.is_some() {}
            let raw = server.await.unwrap();
            assert_eq!(
                raw.contains("\"reasoning_effort\":\"high\""),
                expect,
                "{raw}"
            );
            assert_eq!(raw.contains("reasoning_effort"), expect);
        }
    }

    #[tokio::test]
    async fn non_2xx_becomes_status_error() {
        let body = "{\"error\":\"rate limited\"}";
        let response = format!(
            "HTTP/1.1 429 Too Many Requests\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        let (url, _server) = fake_server(response).await;
        let client = OpenAiCompat::new(url, "k");
        let err = client
            .stream(&ChatRequest::new("m", vec![ChatMessage::user("x")]), None)
            .await
            .unwrap_err();
        assert!(err.should_fail_over());
        assert!(matches!(err, LlmError::Status { status: 429, .. }));
    }
}
