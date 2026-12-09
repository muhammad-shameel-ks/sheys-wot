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

/// `GET /v1/models`, tolerant of the common response shapes.
pub async fn list_models(root: &str, key: &str) -> Result<Vec<String>, LlmError> {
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
    Ok(parse_models(&body))
}

pub fn parse_models(body: &str) -> Vec<String> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let list = v
        .get("data")
        .or_else(|| v.get("models"))
        .unwrap_or(&v)
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|m| match m {
            Value::String(s) => Some(s.clone()),
            other => other.get("id").and_then(Value::as_str).map(str::to_owned),
        })
        .collect();
    ids.sort();
    ids.dedup();
    ids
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
}
