//! OpenCode Go as one backend over two wire APIs. Each model is spoken to in its own native
//! API, chosen per model (never per message) from the model list's `api` map: `responses`
//! only when the model lists responses and not chat-completions ([`api_for`]). Everything else,
//! including models with no metadata, stays on chat-completions.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;

use super::openai::OpenAiCompat;
use super::responses::Responses;
use super::{ChatRequest, LlmBackend, LlmError, LlmStream, opencode};
use crate::attachments::{Api, ModelMedia, api_for};

/// Looks up a model's catalog entry.
type Lookup = Arc<dyn Fn(String) -> BoxFuture<'static, Option<ModelMedia>> + Send + Sync>;

/// After a failed model-list fetch, do not try again for this long: a provider without a model
/// list (custom endpoint) must not add a round trip to every step.
const RETRY_AFTER_MISS: Duration = Duration::from_secs(300);

pub struct GoBackend {
    chat: OpenAiCompat,
    responses: Responses,
    lookup: Lookup,
}

impl GoBackend {
    /// Both endpoints under `root` (`WOT_GO_ROOT` in tests), the model list read with `key`.
    pub fn new(root: &str, key: &str) -> Self {
        let (root_owned, key_owned) = (root.to_owned(), key.to_owned());
        let missed: Arc<Mutex<Option<Instant>>> = Arc::default();
        let lookup: Lookup = Arc::new(move |model: String| {
            let (root, key, missed) = (root_owned.clone(), key_owned.clone(), missed.clone());
            Box::pin(async move {
                if let Some(m) = opencode::cached_media(&model) {
                    return Some(m);
                }
                let recent = missed
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_some_and(|at| at.elapsed() < RETRY_AFTER_MISS);
                if recent {
                    return None;
                }
                let found = opencode::model_media(&root, &key, &model).await;
                *missed
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    found.is_none().then(Instant::now);
                found
            })
        });
        Self::with_lookup(root, key, lookup)
    }

    fn with_lookup(root: &str, key: &str, lookup: Lookup) -> Self {
        Self {
            chat: OpenAiCompat::new(format!("{root}/openai/v1/chat/completions"), key),
            responses: Responses::new(format!("{root}/openai/v1/responses"), key),
            lookup,
        }
    }

    #[cfg(test)]
    fn for_test(chat_url: &str, responses_url: &str, apis: &'static [&'static str]) -> Self {
        Self {
            chat: OpenAiCompat::new(chat_url, "k"),
            responses: Responses::new(responses_url, "k"),
            lookup: Arc::new(move |_| {
                Box::pin(async move {
                    (!apis.is_empty()).then(|| ModelMedia {
                        input_types: Vec::new(),
                        apis: apis.iter().map(|a| (*a).to_owned()).collect(),
                    })
                })
            }),
        }
    }
}

impl LlmBackend for GoBackend {
    fn stream<'a>(
        &'a self,
        req: &'a ChatRequest,
        session_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            let apis = (self.lookup)(req.model.clone())
                .await
                .map(|m| m.apis)
                .unwrap_or_default();
            match api_for(&apis) {
                Api::Responses => self.responses.stream(req, session_id).await,
                Api::ChatCompletions => self.chat.stream(req, session_id).await,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::llm::ChatMessage;

    /// Answers one request with an empty completed stream and reports its request line.
    async fn serve() -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let h = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16384];
            let n = sock.read(&mut buf).await.unwrap();
            let line = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or("")
                .to_owned();
            let body = "data: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\n\ndata: [DONE]\n\n";
            let _ = sock
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
            line
        });
        (base, h)
    }

    async fn route(apis: &'static [&'static str]) -> String {
        let (base, h) = serve().await;
        let backend =
            GoBackend::for_test(&format!("{base}/chat"), &format!("{base}/responses"), apis);
        let req = ChatRequest::new("m", vec![ChatMessage::user("x")]);
        let mut rx = backend.stream(&req, Some("s")).await.unwrap();
        while rx.recv().await.is_some() {}
        h.await.unwrap()
    }

    #[tokio::test]
    async fn the_api_is_chosen_per_model_from_its_catalog_entry() {
        assert!(route(&["responses"]).await.contains("/responses"));
        assert!(route(&["chat-completions"]).await.contains("/chat"));
        // Both listed: chat-completions.
        assert!(
            route(&["responses", "chat-completions"])
                .await
                .contains("/chat")
        );
        // An API we do not speak, or no metadata at all: chat-completions.
        assert!(route(&["messages"]).await.contains("/chat"));
        assert!(route(&[]).await.contains("/chat"));
    }
}
