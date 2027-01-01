//! OpenCode Go account endpoints: key verification (usage) and the model list.

use reqwest::header::{AUTHORIZATION, USER_AGENT};
use serde::Deserialize;
use serde_json::Value;

use super::LlmError;

pub const GO_ROOT: &str = "https://opencode.ai/inference/go";

/// API root; `WOT_GO_ROOT` overrides it (tests, proxies, offline demos).
pub fn go_root() -> String {
    std::env::var("WOT_GO_ROOT")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| GO_ROOT.to_owned())
}

/// Chat-completions endpoint under [`go_root`].
pub fn chat_url() -> String {
    format!("{}/openai/v1/chat/completions", go_root())
}
const UA: &str = concat!("sheys-wot/", env!("CARGO_PKG_VERSION"));

/// One rate-limit window as reported by `GET /v1/usage`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Window {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub percent: f64,
    #[serde(default, rename = "resetsAt")]
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct UsageReport {
    pub rolling: Option<Window>,
    pub weekly: Option<Window>,
    pub monthly: Option<Window>,
}

#[derive(Debug, thiserror::Error)]
pub enum KeyCheckError {
    /// HTTP 401: the key is not recognised.
    #[error("OpenCode rejected this key (401)")]
    Invalid,
    /// HTTP 403: the key is valid but there is no active Go subscription.
    #[error("{0}")]
    NoSubscription(String),
    #[error("could not reach OpenCode: {0}")]
    Network(#[from] reqwest::Error),
    #[error("unexpected response {status}: {body}")]
    Unexpected { status: u16, body: String },
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .unwrap_or_default()
}

/// Verify a key by asking for its usage. `root` is normally [`GO_ROOT`].
pub async fn check_key(root: &str, key: &str) -> Result<UsageReport, KeyCheckError> {
    let resp = client()
        .get(format!("{root}/v1/usage"))
        .header(AUTHORIZATION, format!("Bearer {key}"))
        .header(USER_AGENT, UA)
        .send()
        .await?;
    let status = resp.status().as_u16();
    let body = resp.text().await?;
    classify_usage(status, &body)
}

pub fn classify_usage(status: u16, body: &str) -> Result<UsageReport, KeyCheckError> {
    match status {
        200..=299 => {
            let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let usage = v.get("usage").cloned().unwrap_or(Value::Null);
            Ok(serde_json::from_value(usage).unwrap_or_default())
        }
        401 => Err(KeyCheckError::Invalid),
        403 => {
            let msg = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "this key has no active OpenCode Go subscription".into());
            Err(KeyCheckError::NoSubscription(msg))
        }
        _ => Err(KeyCheckError::Unexpected {
            status,
            body: body.chars().take(300).collect(),
        }),
    }
}

/// One model as advertised by `GET /v1/models`: id plus the per-model
/// reasoning-effort ladder (`capabilities.reasoning.effort`, wire strings
/// verbatim), whether reasoning is supported at all, and the context window
/// (`limit.context`) when the provider reports one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelInfo {
    pub id: String,
    /// Friendly name advertised by the API, when present.
    pub display_name: Option<String>,
    pub efforts: Vec<String>,
    pub reasoning: bool,
    pub context: Option<u64>,
    /// `modalities.input` verbatim (`text`, `image/png`, `video/mov`, ...); empty when the
    /// provider lists none.
    pub input_types: Vec<String>,
    /// Keys of the model's `api` map (`chat-completions`, `responses`, `messages`, ...).
    pub apis: Vec<String>,
}

impl ModelInfo {
    /// What the prompt builder needs to decide which attachments to send inline.
    pub fn media(&self) -> crate::attachments::ModelMedia {
        crate::attachments::ModelMedia {
            input_types: self.input_types.clone(),
            apis: self.apis.clone(),
        }
    }
}

/// The last model list that was fetched, kept so the agent can look up one model's input types
/// without a request per turn.
static MODELS: std::sync::Mutex<Option<(std::time::Instant, Vec<ModelInfo>)>> =
    std::sync::Mutex::new(None);
/// How long a fetched list answers [`model_media`] before it is fetched again.
const MODELS_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn remember_models(models: &[ModelInfo]) {
    *MODELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((std::time::Instant::now(), models.to_vec()));
}

fn remembered(id: &str, fresh_only: bool) -> Option<ModelInfo> {
    let memo = MODELS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (at, models) = memo.as_ref()?;
    if fresh_only && at.elapsed() > MODELS_TTL {
        return None;
    }
    models.iter().find(|m| m.id == id).cloned()
}

/// One model's media metadata from the remembered list, if it is still fresh.
pub fn cached_media(id: &str) -> Option<crate::attachments::ModelMedia> {
    remembered(id, true).map(|m| m.media())
}

/// One model's media metadata: from the remembered list while it is fresh, else fetched (which
/// refreshes the list). A failed fetch falls back to a stale list, then to `None` (the caller
/// then guesses from the model's name).
pub async fn model_media(
    root: &str,
    key: &str,
    id: &str,
) -> Option<crate::attachments::ModelMedia> {
    if let Some(m) = remembered(id, true) {
        return Some(m.media());
    }
    let fetched = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        list_models_detailed(root, key),
    )
    .await;
    if let Ok(Ok(list)) = fetched
        && let Some(m) = list.iter().find(|m| m.id == id)
    {
        return Some(m.media());
    }
    remembered(id, false).map(|m| m.media())
}

/// `GET /v1/models`, tolerant of the common response shapes.
pub async fn list_models(root: &str, key: &str) -> Result<Vec<String>, LlmError> {
    Ok(list_models_detailed(root, key)
        .await?
        .into_iter()
        .map(|m| m.id)
        .collect())
}

/// `GET /v1/models` with each model's advertised capabilities.
pub async fn list_models_detailed(root: &str, key: &str) -> Result<Vec<ModelInfo>, LlmError> {
    let resp = client()
        .get(format!("{root}/v1/models"))
        .header(AUTHORIZATION, format!("Bearer {key}"))
        .header(USER_AGENT, UA)
        .send()
        .await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(LlmError::Status {
            status: status.as_u16(),
            body: body.chars().take(300).collect(),
        });
    }
    let models = parse_models_detailed(&body);
    remember_models(&models);
    Ok(models)
}

pub fn parse_models(body: &str) -> Vec<String> {
    parse_models_detailed(body)
        .into_iter()
        .map(|m| m.id)
        .collect()
}

pub fn parse_models_detailed(body: &str) -> Vec<ModelInfo> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let list = v
        .get("data")
        .or_else(|| v.get("models"))
        .unwrap_or(&v)
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<ModelInfo> = list
        .iter()
        .filter_map(|m| match m {
            Value::String(s) => Some(ModelInfo {
                id: s.clone(),
                ..Default::default()
            }),
            other => {
                let id = other.get("id").and_then(Value::as_str)?;
                let reasoning_obj = other.get("capabilities").and_then(|c| c.get("reasoning"));
                let reasoning = reasoning_obj
                    .and_then(|r| r.get("supported"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let efforts: Vec<String> = reasoning_obj
                    .and_then(|r| r.get("effort"))
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|e| e.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let context = other
                    .get("limit")
                    .and_then(|l| l.get("context"))
                    .and_then(Value::as_u64);
                let display_name = other
                    .get("name")
                    .or_else(|| other.get("display_name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let input_types: Vec<String> = other
                    .get("modalities")
                    .and_then(|m| m.get("input"))
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|e| e.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let apis: Vec<String> = other
                    .get("api")
                    .and_then(Value::as_object)
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                Some(ModelInfo {
                    id: id.to_owned(),
                    display_name,
                    efforts,
                    reasoning,
                    context,
                    input_types,
                    apis,
                })
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_documented_responses() {
        let ok = r#"{"usage":{"rolling":{"status":"ok","percent":12.5,"resetsAt":"2026-12-09T10:00:00Z"},
                      "weekly":{"status":"ok","percent":3},"monthly":{"status":"rate-limited","percent":100}}}"#;
        let r = classify_usage(200, ok).unwrap();
        assert_eq!(r.rolling.as_ref().unwrap().percent, 12.5);
        assert_eq!(
            r.rolling.unwrap().resets_at.as_deref(),
            Some("2026-12-09T10:00:00Z")
        );
        assert_eq!(r.monthly.unwrap().status, "rate-limited");

        assert!(matches!(
            classify_usage(401, ""),
            Err(KeyCheckError::Invalid)
        ));
        let forbidden = r#"{"type":"error","error":{"type":"EntitlementError","message":"OpenCode Go subscription required."}}"#;
        match classify_usage(403, forbidden) {
            Err(KeyCheckError::NoSubscription(m)) => assert!(m.contains("subscription required")),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            classify_usage(500, "boom"),
            Err(KeyCheckError::Unexpected { status: 500, .. })
        ));
    }

    #[test]
    fn unknown_usage_shape_is_still_success() {
        assert_eq!(classify_usage(200, "{}").unwrap(), UsageReport::default());
    }

    #[test]
    fn parses_model_list_shapes() {
        assert_eq!(
            parse_models(r#"{"data":[{"id":"b"},{"id":"a"},{"id":"a"}]}"#),
            ["a", "b"]
        );
        assert_eq!(parse_models(r#"["x","y"]"#), ["x", "y"]);
        assert_eq!(parse_models(r#"{"models":[{"id":"m"}]}"#), ["m"]);
        assert!(parse_models("garbage").is_empty());
    }

    #[test]
    fn parses_detailed_model_capabilities() {
        // Shapes verified live against https://opencode.ai/inference/go/v1/models.
        let body = r#"{"object":"list","data":[
            {"id":"deepseek-v4.1-flash","capabilities":{"reasoning":{"supported":true,"effort":["low","high","max"]}},"limit":{"context":1000000,"output":384000}},
            {"id":"deepseek-v4-pro","capabilities":{"reasoning":{"supported":true,"effort":["high","max"]}},"limit":{"context":1000000}},
            {"id":"kimi-k3","capabilities":{"reasoning":{"supported":true,"effort":["max"]}},"limit":{"context":1048576}},
            {"id":"toggle-model","capabilities":{"reasoning":{"supported":true}},"limit":{"context":200000}},
            {"id":"text-embedding-3-small","capabilities":{"reasoning":{"supported":false}},"limit":{"context":8192}},
            "plain-string-id"
        ]}"#;
        let models = parse_models_detailed(body);
        let by_id = |id: &str| models.iter().find(|m| m.id == id).unwrap();

        let flash = by_id("deepseek-v4.1-flash");
        assert_eq!(flash.efforts, ["low", "high", "max"]);
        assert!(flash.reasoning);
        assert_eq!(flash.context, Some(1_000_000));

        let pro = by_id("deepseek-v4-pro");
        assert_eq!(pro.efforts, ["high", "max"]);
        assert!(pro.reasoning);

        let kimi = by_id("kimi-k3");
        assert_eq!(kimi.efforts, ["max"]);
        assert!(kimi.reasoning);

        // Toggle-only reasoning: supported, no effort list.
        let toggle = by_id("toggle-model");
        assert!(toggle.reasoning);
        assert!(toggle.efforts.is_empty());

        // Embedding: reasoning unsupported.
        let emb = by_id("text-embedding-3-small");
        assert!(!emb.reasoning);
        assert!(emb.efforts.is_empty());

        // String-id entries still tolerated, with defaults.
        let plain = by_id("plain-string-id");
        assert!(!plain.reasoning);
        assert!(plain.efforts.is_empty());
        assert_eq!(plain.context, None);

        // Sorted ids, and list_models (ids only) still works on top.
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, parse_models(body));
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
    }

    #[test]
    fn parses_input_modalities_and_native_apis() {
        // Shapes verified live against https://opencode.ai/inference/go/v1/models.
        let body = r#"{"data":[
            {"id":"muse-ember-1.1","modalities":{"input":["text","image/png","video/mp4","application/pdf"],"output":["text"]},
             "api":{"responses":{"base_url":"x"}}},
            {"id":"kimi-k3","modalities":{"input":["text","video/mov"]},
             "api":{"chat-completions":{"base_url":"x"}}},
            {"id":"no-meta"}
        ]}"#;
        let models = parse_models_detailed(body);
        let by_id = |id: &str| models.iter().find(|m| m.id == id).unwrap();
        assert_eq!(
            by_id("muse-ember-1.1").input_types,
            ["text", "image/png", "video/mp4", "application/pdf"]
        );
        assert_eq!(by_id("muse-ember-1.1").apis, ["responses"]);
        assert_eq!(by_id("kimi-k3").apis, ["chat-completions"]);
        assert!(by_id("no-meta").input_types.is_empty() && by_id("no-meta").apis.is_empty());
        let media = by_id("kimi-k3").media();
        assert_eq!(media.input_types, ["text", "video/mov"]);
    }
}
