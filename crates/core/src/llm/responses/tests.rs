use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::llm::{Effort, ToolCallAssembler, ToolSpec};

fn events(lines: &[&str]) -> Vec<LlmEvent> {
    let mut st = State::default();
    lines.iter().flat_map(|l| st.event(l).unwrap()).collect()
}

fn body(req: &ChatRequest) -> Value {
    serde_json::to_value(Body::new(req)).unwrap()
}

fn media(mime: &str, name: &str) -> Media {
    Media::new(mime, name, Arc::new("QUJD".to_owned()))
}

// ---------------------------------------------------------------- request shape

#[test]
fn the_request_is_stateless_and_carries_effort_tools_and_limits() {
    let mut req = ChatRequest::new(
        "muse-ember-1.1",
        vec![ChatMessage::system("be brief"), ChatMessage::user("hi")],
    );
    req.tools = Arc::new(vec![ToolSpec {
        name: "read".into(),
        description: "read a file".into(),
        parameters: json!({"type": "object"}),
    }]);
    req.reasoning_effort = Some(Effort::High);
    req.max_tokens = Some(900);
    let b = body(&req);
    assert_eq!(b["model"], "muse-ember-1.1");
    assert_eq!(b["store"], false);
    assert_eq!(b["stream"], true);
    assert_eq!(b["instructions"], "be brief");
    assert_eq!(b["reasoning"], json!({"effort": "high"}));
    assert_eq!(b["max_output_tokens"], 900);
    // Flattened: no `function` wrapper as in chat-completions.
    assert_eq!(
        b["tools"][0],
        json!({"type": "function", "name": "read", "description": "read a file", "parameters": {"type": "object"}})
    );
    assert_eq!(
        b["input"],
        json!([{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "hi"}]}])
    );
    let bare = body(&ChatRequest::new("m", vec![ChatMessage::user("x")]));
    for k in [
        "instructions",
        "reasoning",
        "max_output_tokens",
        "tools",
        "temperature",
    ] {
        assert!(bare.get(k).is_none(), "{k} is omitted when unset");
    }
}

#[test]
fn serialization_is_deterministic() {
    let req = ChatRequest::new("m", vec![ChatMessage::system("s"), ChatMessage::user("x")]);
    let a = serde_json::to_string(&Body::new(&req)).unwrap();
    let b = serde_json::to_string(&Body::new(&req)).unwrap();
    assert_eq!(a, b);
}

#[test]
fn history_with_tool_calls_and_results_round_trips_as_items() {
    use crate::llm::{FunctionCall, ToolCallMsg};
    let call = |id: &str, name: &str, args: &str| ToolCallMsg {
        id: id.into(),
        kind: "function",
        function: FunctionCall {
            name: name.into(),
            arguments: args.into(),
        },
    };
    let mut assistant = ChatMessage::user("");
    assistant.role = "assistant";
    assistant.content = Some("checking".into());
    assistant.tool_calls = Some(vec![
        call("c1", "read", "{\"path\":\"a\"}"),
        call("c2", "read", "{\"path\":\"b\"}"),
    ]);
    let mut r1 = ChatMessage::user("");
    r1.role = "tool";
    r1.content = Some("AAA".into());
    r1.tool_call_id = Some("c1".into());
    let mut r2 = r1.clone();
    r2.content = Some("BBB".into());
    r2.tool_call_id = Some("c2".into());
    let req = ChatRequest::new(
        "m",
        vec![
            ChatMessage::user("go"),
            assistant,
            r1,
            r2,
            ChatMessage::user("and?"),
        ],
    );
    let input = body(&req)["input"].clone();
    let types: Vec<_> = input
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        [
            "message",
            "message",
            "function_call",
            "function_call",
            "function_call_output",
            "function_call_output",
            "message"
        ]
    );
    assert_eq!(
        input[1]["content"][0],
        json!({"type": "output_text", "text": "checking"})
    );
    assert_eq!(
        input[2],
        json!({"type": "function_call", "call_id": "c1", "name": "read", "arguments": "{\"path\":\"a\"}"})
    );
    assert_eq!(
        input[5],
        json!({"type": "function_call_output", "call_id": "c2", "output": "BBB"})
    );
}

#[test]
fn media_parts_are_input_image_video_and_file_with_string_urls() {
    let m = ChatMessage::user_with_media(
        "look",
        Arc::new(vec![
            media("image/png", "a.png"),
            media("video/mp4", "clip.mp4"),
            media("application/pdf", "doc.pdf"),
            media("application/pdf", ""),
        ]),
    );
    let c = body(&ChatRequest::new("m", vec![m]))["input"][0]["content"].clone();
    assert_eq!(c[0], json!({"type": "input_text", "text": "look"}));
    assert_eq!(
        c[1],
        json!({"type": "input_image", "image_url": "data:image/png;base64,QUJD"})
    );
    assert_eq!(
        c[2],
        json!({"type": "input_video", "video_url": "data:video/mp4;base64,QUJD"})
    );
    assert_eq!(
        c[3],
        json!({"type": "input_file", "filename": "doc.pdf", "file_data": "data:application/pdf;base64,QUJD"})
    );
    assert_eq!(c[4]["filename"], "document.pdf");
}

#[test]
fn the_inline_budget_with_base64_growth_stays_under_the_50mb_cap() {
    // Bytes grow by 4/3 as base64; the per-request raw total must keep that under Meta's cap.
    let grown = crate::llm::media::MAX_INLINE_TOTAL.div_ceil(3) * 4;
    assert!(grown < 50_000_000, "{grown}");
}

// ---------------------------------------------------------------- stream parsing

#[test]
fn streams_text_and_reasoning() {
    let ev = events(&[
        r#"{"type":"response.created","response":{}}"#,
        r#"{"type":"response.reasoning_summary_text.delta","delta":"hmm"}"#,
        r#"{"type":"response.output_text.delta","delta":"Hel"}"#,
        r#"{"type":"response.output_text.delta","delta":"lo"}"#,
        r#"{"type":"response.output_text.done","text":"Hello"}"#,
        r#"{"type":"response.completed","response":{"output":[],"usage":{"input_tokens":12,"output_tokens":3,"input_tokens_details":{"cached_tokens":8}}}}"#,
    ]);
    assert_eq!(
        ev,
        vec![
            LlmEvent::ReasoningDelta("hmm".into()),
            LlmEvent::TextDelta("Hel".into()),
            LlmEvent::TextDelta("lo".into()),
            LlmEvent::Usage(TokenUsage {
                input_tokens: 12,
                output_tokens: 3,
                cached_tokens: 8
            }),
            LlmEvent::Finish("stop".into()),
        ]
    );
}

#[test]
fn parallel_tool_calls_assemble_by_output_index() {
    let ev = events(&[
        r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"r"}}"#,
        r#"{"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","id":"fc_1","call_id":"c1","name":"read","arguments":""}}"#,
        r#"{"type":"response.output_item.added","output_index":2,"item":{"type":"function_call","id":"fc_2","call_id":"c2","name":"bash","arguments":""}}"#,
        r#"{"type":"response.function_call_arguments.delta","output_index":1,"delta":"{\"path\""}"#,
        r#"{"type":"response.function_call_arguments.delta","output_index":2,"delta":"{\"command\":\"ls\"}"}"#,
        r#"{"type":"response.function_call_arguments.delta","output_index":1,"delta":":\"a\"}"}"#,
        r#"{"type":"response.function_call_arguments.done","output_index":1,"arguments":"{\"path\":\"a\"}"}"#,
        r#"{"type":"response.output_item.done","output_index":1,"item":{"type":"function_call","call_id":"c1","name":"read","arguments":"{\"path\":\"a\"}"}}"#,
        r#"{"type":"response.output_item.done","output_index":2,"item":{"type":"function_call","call_id":"c2","name":"bash","arguments":"{\"command\":\"ls\"}"}}"#,
        r#"{"type":"response.completed","response":{"output":[{"type":"reasoning"},{"type":"function_call","call_id":"c1","name":"read","arguments":"{\"path\":\"a\"}"},{"type":"function_call","call_id":"c2","name":"bash","arguments":"{\"command\":\"ls\"}"}],"usage":{"input_tokens":5,"output_tokens":2}}}"#,
    ]);
    assert_eq!(ev.last(), Some(&LlmEvent::Finish("tool_calls".into())));
    let mut asm = ToolCallAssembler::default();
    ev.iter().for_each(|e| asm.push(e));
    let calls = asm.finish();
    assert_eq!(
        calls.len(),
        2,
        "no duplicate from the done events or the final list"
    );
    let got: Vec<_> = calls
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str(), c.arguments.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("c1", "read", "{\"path\":\"a\"}"),
            ("c2", "bash", "{\"command\":\"ls\"}")
        ]
    );
}

#[test]
fn a_provider_that_only_lists_calls_at_the_end_still_gets_them_run() {
    let ev = events(&[
        r#"{"type":"response.completed","response":{"output":[{"type":"message"},{"type":"function_call","call_id":"c9","name":"read","arguments":"{}"}]}}"#,
    ]);
    let mut asm = ToolCallAssembler::default();
    ev.iter().for_each(|e| asm.push(e));
    let calls = asm.finish();
    assert_eq!(
        (calls[0].id.as_str(), calls[0].name.as_str()),
        ("c9", "read")
    );
    assert_eq!(calls[0].arguments, "{}");
    assert_eq!(ev.last(), Some(&LlmEvent::Finish("tool_calls".into())));
}

#[test]
fn incomplete_responses_finish_as_length_or_content_filter() {
    let ev = events(&[
        r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":1,"output_tokens":9}}}"#,
    ]);
    assert_eq!(ev.last(), Some(&LlmEvent::Finish("length".into())));
    let ev = events(&[
        r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"content_filter"}}}"#,
    ]);
    assert_eq!(ev.last(), Some(&LlmEvent::Finish("content_filter".into())));
}

#[test]
fn errors_map_onto_the_kinds_the_agent_reacts_to() {
    let err = |line: &str| State::default().event(line).unwrap_err();
    let e = err(r#"{"type":"error","error":{"code":"rate_limit_exceeded","message":"slow down"}}"#);
    assert!(matches!(e, LlmError::Status { status: 429, .. }));
    assert!(e.should_fail_over());

    let e = err(
        r#"{"type":"response.failed","response":{"error":{"code":"context_length_exceeded","message":"too long"}}}"#,
    );
    assert!(crate::agent::is_context_overflow(&e), "{e:?}");

    let e = err(r#"{"type":"error","error":{"type":"server_error","message":"boom"}}"#);
    assert!(matches!(e, LlmError::Status { status: 503, .. }));
    assert!(e.should_fail_over());

    let e = err(r#"{"type":"error","code":"weird","message":"odd"}"#);
    assert!(matches!(&e, LlmError::Api(m) if m == "odd"), "{e:?}");
}

// ---------------------------------------------------------------- over the wire

/// Serves one canned response per connection, in order; returns each raw request.
async fn fake_server(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/openai/v1/responses",
        listener.local_addr().unwrap()
    );
    let h = tokio::spawn(async move {
        let mut seen = Vec::new();
        for response in responses {
            let (mut sock, _) = listener.accept().await.unwrap();
            seen.push(read_request(&mut sock).await);
            sock.write_all(response.as_bytes()).await.unwrap();
            sock.shutdown().await.ok();
        }
        seen
    });
    (url, h)
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = vec![0u8; 65536];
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
            if req.len() >= idx + 4 + len || n == 0 {
                break;
            }
        }
    }
    String::from_utf8_lossy(&req).into_owned()
}

fn sse(events: &[&str]) -> String {
    let body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
}

async fn collect(
    mut rx: mpsc::Receiver<Result<LlmEvent, LlmError>>,
) -> (Vec<LlmEvent>, Option<LlmError>) {
    let (mut evs, mut err) = (Vec::new(), None);
    while let Some(e) = rx.recv().await {
        match e {
            Ok(e) => evs.push(e),
            Err(e) => err = Some(e),
        }
    }
    (evs, err)
}

const DONE: &str = r#"{"type":"response.completed","response":{"output":[]}}"#;

#[tokio::test]
async fn sends_auth_the_session_header_and_a_stateless_body() {
    let (url, server) = fake_server(vec![sse(&[DONE])]).await;
    let client = Responses::new(url, "test-key");
    let mut req = ChatRequest::new("muse-ember-1.1", vec![ChatMessage::user("hi")]);
    req.reasoning_effort = Some(Effort::Low);
    let rx = client.stream(&req, Some("sess-1")).await.unwrap();
    collect(rx).await;
    let raw = server.await.unwrap().remove(0);
    let lower = raw.to_ascii_lowercase();
    assert!(raw.starts_with("POST /openai/v1/responses "), "{raw}");
    assert!(lower.contains("authorization: bearer test-key"));
    assert!(lower.contains("x-opencode-session: sess-1"));
    assert!(lower.contains("user-agent: sheys-wot/"));
    assert!(raw.contains("\"store\":false") && raw.contains("\"stream\":true"));
    assert!(raw.contains("\"reasoning\":{\"effort\":\"low\"}"));
}

#[tokio::test]
async fn a_session_header_is_generated_when_the_caller_has_none() {
    let (url, server) = fake_server(vec![sse(&[DONE]), sse(&[DONE])]).await;
    let client = Responses::new(url, "k");
    let req = ChatRequest::new("m", vec![ChatMessage::user("hi")]);
    for _ in 0..2 {
        collect(client.stream(&req, None).await.unwrap()).await;
    }
    let ids: Vec<String> = server
        .await
        .unwrap()
        .iter()
        .map(|r| {
            r.lines()
                .find_map(|l| l.strip_prefix("x-opencode-session: "))
                .unwrap_or_else(|| panic!("header missing in {r}"))
                .trim()
                .to_owned()
        })
        .collect();
    assert!(ids.iter().all(|i| !i.is_empty()));
}

#[tokio::test]
async fn a_tool_call_round_trip_replays_the_call_and_its_result() {
    let first = sse(&[
        r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"c1","name":"read","arguments":""}}"#,
        r#"{"type":"response.function_call_arguments.delta","output_index":0,"delta":"{\"path\":\"a\"}"}"#,
        r#"{"type":"response.completed","response":{"output":[],"usage":{"input_tokens":7,"output_tokens":1}}}"#,
    ]);
    let second = sse(&[
        r#"{"type":"response.output_text.delta","delta":"it says hi"}"#,
        DONE,
    ]);
    let (url, server) = fake_server(vec![first, second]).await;
    let client = Responses::new(url, "k");

    let mut req = ChatRequest::new("m", vec![ChatMessage::user("read a")]);
    let (evs, err) = collect(client.stream(&req, Some("s")).await.unwrap()).await;
    assert!(err.is_none());
    let mut asm = ToolCallAssembler::default();
    evs.iter().for_each(|e| asm.push(e));
    let call = asm.finish().remove(0);
    assert_eq!((call.id.as_str(), call.name.as_str()), ("c1", "read"));

    use crate::llm::{FunctionCall, ToolCallMsg};
    let mut assistant = ChatMessage::user("");
    assistant.role = "assistant";
    assistant.content = None;
    assistant.tool_calls = Some(vec![ToolCallMsg {
        id: call.id.clone(),
        kind: "function",
        function: FunctionCall {
            name: call.name.clone(),
            arguments: call.arguments.clone(),
        },
    }]);
    let mut result = ChatMessage::user("");
    result.role = "tool";
    result.content = Some("hi".into());
    result.tool_call_id = Some("c1".into());
    req.messages.extend([assistant, result]);
    let (evs, err) = collect(client.stream(&req, Some("s")).await.unwrap()).await;
    assert!(err.is_none());
    assert!(evs.contains(&LlmEvent::TextDelta("it says hi".into())));

    let raw = server.await.unwrap();
    let sent: Value = serde_json::from_str(raw[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        sent["input"][1],
        json!({"type": "function_call", "call_id": "c1", "name": "read", "arguments": "{\"path\":\"a\"}"})
    );
    assert_eq!(
        sent["input"][2],
        json!({"type": "function_call_output", "call_id": "c1", "output": "hi"})
    );
}

#[tokio::test]
async fn a_muse_like_model_gets_mp4_and_pdf_inline() {
    let (url, server) = fake_server(vec![sse(&[DONE])]).await;
    let client = Responses::new(url, "k");
    let m = ChatMessage::user_with_media(
        "what is in these?",
        Arc::new(vec![
            media("video/mp4", "clip.mp4"),
            media("application/pdf", "d.pdf"),
        ]),
    );
    collect(
        client
            .stream(&ChatRequest::new("muse-ember-1.1", vec![m]), Some("s"))
            .await
            .unwrap(),
    )
    .await;
    let raw = server.await.unwrap().remove(0);
    let sent: Value = serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let c = &sent["input"][0]["content"];
    assert_eq!(c[1]["type"], "input_video");
    assert_eq!(c[1]["video_url"], "data:video/mp4;base64,QUJD");
    assert_eq!(c[2]["type"], "input_file");
    assert_eq!(c[2]["filename"], "d.pdf");
    assert_eq!(c[2]["file_data"], "data:application/pdf;base64,QUJD");
}

#[tokio::test]
async fn http_errors_keep_their_status_and_body() {
    for (status, body, overflow, over) in [
        (
            429,
            r#"{"error":{"code":"rate_limit_exceeded"}}"#,
            false,
            true,
        ),
        (
            400,
            r#"{"error":{"code":"context_length_exceeded","message":"too long"}}"#,
            true,
            false,
        ),
    ] {
        let response = format!(
            "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        let (url, _s) = fake_server(vec![response]).await;
        let err = Responses::new(url, "k")
            .stream(
                &ChatRequest::new("m", vec![ChatMessage::user("x")]),
                Some("s"),
            )
            .await
            .unwrap_err();
        assert!(matches!(&err, LlmError::Status { status: s, .. } if *s == status));
        assert_eq!(crate::agent::is_context_overflow(&err), overflow);
        assert_eq!(err.should_fail_over(), over);
    }
}

#[tokio::test]
async fn a_stream_that_ends_before_completion_is_an_error_not_a_quiet_stop() {
    let cut = sse(&[r#"{"type":"response.output_text.delta","delta":"half an ans"}"#]);
    let (url, _s) = fake_server(vec![cut]).await;
    let (evs, err) = collect(
        Responses::new(url, "k")
            .stream(
                &ChatRequest::new("m", vec![ChatMessage::user("x")]),
                Some("s"),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(evs, vec![LlmEvent::TextDelta("half an ans".into())]);
    assert!(matches!(err, Some(LlmError::Api(m)) if m.contains("before it completed")));
}

#[tokio::test]
async fn an_in_stream_failure_after_text_is_reported() {
    let body = sse(&[
        r#"{"type":"response.output_text.delta","delta":"x"}"#,
        r#"{"type":"response.failed","response":{"error":{"code":"rate_limit_exceeded","message":"later"}}}"#,
    ]);
    let (url, _s) = fake_server(vec![body]).await;
    let (_, err) = collect(
        Responses::new(url, "k")
            .stream(
                &ChatRequest::new("m", vec![ChatMessage::user("x")]),
                Some("s"),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(matches!(err, Some(LlmError::Status { status: 429, .. })));
}

#[tokio::test]
async fn dropping_the_receiver_closes_the_connection_even_while_the_provider_is_quiet() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/openai/v1/responses",
        listener.local_addr().unwrap()
    );
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        read_request(&mut sock).await;
        let first = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"a\"}\n\n";
        sock.write_all(
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n",
                first.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        // Then stay silent until the client hangs up.
        let mut buf = [0u8; 16];
        tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf))
            .await
            .expect("the client should have closed the connection")
            .map(|n| n == 0)
            .unwrap_or(true)
    });
    let mut rx = Responses::new(url, "k")
        .stream(
            &ChatRequest::new("m", vec![ChatMessage::user("x")]),
            Some("s"),
        )
        .await
        .unwrap();
    assert_eq!(
        rx.recv().await.unwrap().unwrap(),
        LlmEvent::TextDelta("a".into())
    );
    drop(rx);
    assert!(server.await.unwrap(), "connection closed by the client");
}
