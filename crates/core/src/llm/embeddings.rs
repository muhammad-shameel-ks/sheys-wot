//! OpenAI-compatible `/v1/embeddings` client for Tier 2 semantic memory recall.

use std::time::Duration;

use futures_util::future::BoxFuture;
use reqwest::header::AUTHORIZATION;
use serde::Deserialize;
use serde_json::json;

use crate::memory::Embedder;

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct OpenAiEmbedder {
    client: reqwest::Client,
    url: String,
    model: String,
    api_key: Option<String>,
}

#[derive(Deserialize)]
struct EmbedResponse {
    #[serde(default)]
    data: Vec<EmbedItem>,
}

#[derive(Deserialize)]
struct EmbedItem {
    embedding: Vec<f32>,
}

impl OpenAiEmbedder {
    pub fn new(url: impl Into<String>, model: impl Into<String>, api_key: Option<String>) -> Self {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            client,
            url: url.into(),
            model: model.into(),
            api_key: api_key.filter(|k| !k.trim().is_empty()),
        }
    }
}

impl Embedder for OpenAiEmbedder {
    fn embed<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Option<Vec<f32>>> {
        Box::pin(async move {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            let mut req = self
                .client
                .post(&self.url)
                .json(&json!({ "model": self.model, "input": text }));
            if let Some(key) = &self.api_key {
                req = req.header(AUTHORIZATION, format!("Bearer {key}"));
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    tracing::debug!(error = %e, "embedding request failed; falling back to BM25");
                    return None;
                }
            };
            if !resp.status().is_success() {
                tracing::debug!(status = %resp.status(), "embedding endpoint returned non-2xx");
                return None;
            }
            let parsed: EmbedResponse = resp.json().await.ok()?;
            parsed
                .data
                .into_iter()
                .next()
                .map(|i| i.embedding)
                .filter(|v| !v.is_empty())
        })
    }
}
