//! Live checks of attachments against OpenCode Go. All `#[ignore]`: they spend real tokens, so
//! they run only on request (`cargo test -p wot-core --test live_media -- --ignored`) and read
//! the key from `OPENCODE_API_KEY` in the environment, nowhere else.

use std::sync::Arc;

use wot_core::llm::go::GoBackend;
use wot_core::llm::opencode::go_root;
use wot_core::llm::{ChatMessage, ChatRequest, LlmBackend, LlmEvent, Media};

const MP4: &[u8] = include_bytes!("fixtures/tiny.mp4");
const PDF: &[u8] = include_bytes!("fixtures/tiny.pdf");

fn b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

async fn ask(model: &str, media: Vec<Media>, question: &str) -> String {
    let key = std::env::var("OPENCODE_API_KEY").expect("set OPENCODE_API_KEY to run live checks");
    let backend = GoBackend::new(&go_root(), &key);
    let msg = ChatMessage::user_with_media(question, Arc::new(media));
    let mut req = ChatRequest::new(model, vec![msg]);
    req.max_tokens = Some(400);
    // `GoBackend` always sends `x-opencode-session`; a fixed id keeps the runs together.
    let mut rx = backend.stream(&req, Some("wot-live-media")).await.unwrap();
    let mut text = String::new();
    while let Some(ev) = rx.recv().await {
        if let LlmEvent::TextDelta(t) = ev.unwrap() {
            text.push_str(&t);
        }
    }
    text
}

fn mp4() -> Media {
    Media::new("video/mp4", "tiny.mp4", Arc::new(b64(MP4)))
}

fn pdf() -> Media {
    Media::new("application/pdf", "tiny.pdf", Arc::new(b64(PDF)))
}

/// muse-ember-1.1 is Responses-only: this goes over `POST /openai/v1/responses`.
#[tokio::test]
#[ignore = "live: spends tokens, needs OPENCODE_API_KEY"]
async fn ember_reads_a_tiny_mp4_and_pdf_over_responses() {
    let reply = ask(
        "muse-ember-1.1",
        vec![mp4(), pdf()],
        "The PDF has one short sentence: quote it exactly. Then say in a few words what the video shows.",
    )
    .await;
    assert!(reply.to_lowercase().contains("pelican"), "{reply}");
}

/// MiMo is chat-completions native: `video_url` over `POST /openai/v1/chat/completions`.
#[tokio::test]
#[ignore = "live: spends tokens, needs OPENCODE_API_KEY"]
async fn mimo_reads_a_tiny_mp4_over_chat_completions() {
    let reply = ask(
        "mimo-v2.6-flash",
        vec![mp4()],
        "Describe this clip in a few words.",
    )
    .await;
    assert!(!reply.trim().is_empty());
}
