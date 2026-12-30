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
use crate::vault::{Policy, host_allowed};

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

/// True for a loopback target: `localhost` or a loopback IP literal (`127.0.0.0/8`, `::1`).
fn is_loopback_host(host: &str) -> bool {
    if host == "localhost" {
        return true;
    }
    match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback(),
        Err(_) => false,
    }
}

/// The host-policy refusal for the first secret whose allowed hosts do not
/// include `host` (an empty host list allows nowhere in this message).
fn disallowed_secret_msg(policies: &[(String, Policy)], host: &str) -> String {
    let (name, p) = policies
        .iter()
        .find(|(_, p)| !host_allowed(&p.hosts, host))
        .unwrap_or(&policies[0]);
    format!(
        "{name} may only be sent to: {}. {host} is not allowed.",
        if p.hosts.is_empty() {
            "none".to_string()
        } else {
            p.hosts.join(", ")
        }
    )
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
                the hosts the user allowed for it. Plain http:// is allowed only to a loopback \
                host (127.0.0.1, localhost, ::1) that every used secret's allowed hosts include. \
                Redirects are not followed. Returns the status and the (truncated) response body."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "method": {"type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"]},
                    "url": {"type": "string", "description": "https:// only (plain http:// to a loopback host only when a used secret explicitly allows that host)"},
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
            let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
                return ToolResult::err("the URL has no host");
            };

            // Resolve the used secrets' policies first: a missing secret must
            // surface as not-found, never masked by the scheme/SSRF refusals
            // below. (Policies carry no values; nothing is sent while blocked.)
            let used = secrets_in_call("http", &args);
            let mut policies: Vec<(String, Policy)> = Vec::new();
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
                        Some(p) => policies.push((name.clone(), p)),
                    }
                }
            }

            // The loopback exception: plain http:// (and https:// to loopback)
            // only when at least one secret is used and *every* used secret's
            // allowed hosts include this host (empty hosts = nowhere, as in
            // websearch). Private LAN hosts stay blocked even with a secret.
            let loopback = is_loopback_host(&host);
            let loopback_ok = loopback
                && !policies.is_empty()
                && policies.iter().all(|(_, p)| host_allowed(&p.hosts, &host));
            match parsed.scheme() {
                "http" => {
                    if !loopback {
                        return ToolResult::err("only https:// URLs are allowed");
                    }
                    if !loopback_ok {
                        return ToolResult::err(if policies.is_empty() {
                            format!(
                                "only https:// URLs are allowed; plain http to a loopback host \
                                 needs a secret whose allowed hosts include {host}"
                            )
                        } else {
                            disallowed_secret_msg(&policies, &host)
                        });
                    }
                }
                "https" => {
                    if internal_host(&host) && !loopback_ok {
                        return ToolResult::err(if loopback && !policies.is_empty() {
                            disallowed_secret_msg(&policies, &host)
                        } else {
                            "local and private network addresses are not allowed".to_string()
                        });
                    }
                }
                _ => return ToolResult::err("only https:// URLs are allowed"),
            }

            // Every used secret's host policy, for the public-host path
            // (the loopback exception above already checked its own).
            for (name, p) in &policies {
                if !p.hosts.is_empty() && !host_allowed(&p.hosts, &host) {
                    return ToolResult::err(format!(
                        "{name} may only be sent to: {}. {host} is not allowed.",
                        p.hosts.join(", ")
                    ));
                }
            }

            let mut values = Vec::new();
            if !used.is_empty() {
                let v = ctx.vault.as_ref().expect("vault checked above");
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
                diff: String::new(),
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
        for (name, value, hosts, autonomous) in [
            (
                "LOCAL",
                "local-tok-123",
                vec!["127.0.0.1".to_string()],
                true,
            ),
            // No allowed hosts at all: only a non-autonomous secret may look
            // like that, and it must still allow loopback nowhere.
            ("LOCALEMPTY", "empty-tok-123", Vec::new(), false),
            ("LAN", "lan-tok-123", vec!["192.168.1.5".to_string()], true),
        ] {
            vault
                .set(
                    "ada",
                    name,
                    value,
                    &Policy {
                        description: String::new(),
                        autonomous,
                        hosts,
                    },
                    1,
                )
                .unwrap();
        }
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
            remote: None,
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

    /// A one-shot loopback HTTP server: counts connections (transport hits)
    /// and captures the last request head, answering a fixed plain body.
    async fn loopback_server() -> (
        u16,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<std::sync::Mutex<String>>,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let head = Arc::new(std::sync::Mutex::new(String::new()));
        let (hits2, head2) = (hits.clone(), head.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                hits2.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0u8; 8192];
                let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or(0);
                *head2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ncontent-length: 14\r\nconnection: close\r\n\r\nhello-loopback",
                    )
                    .await;
            }
        });
        (port, hits, head)
    }

    #[tokio::test]
    async fn loopback_http_needs_a_secret_that_explicitly_allows_the_host() {
        use std::sync::atomic::Ordering;
        let d = TempDir::new();
        let c = ctx(&d);
        let (port, hits, head) = loopback_server().await;
        let url = |secret: &str| {
            json!({
                "url": format!("http://127.0.0.1:{port}/x"),
                "headers": {"Authorization": format!("Bearer {{{{secret:{secret}}}}}")},
            })
        };
        let call = |args: Value| {
            let c = &c;
            async move {
                tokio::time::timeout(Duration::from_secs(15), HttpTool.call(c, args))
                    .await
                    .expect("http call timed out")
            }
        };

        // Allowed: the secret's policy includes 127.0.0.1, so the plain-http
        // loopback request is made (with the value substituted, never shown).
        let r = call(url("LOCAL")).await;
        assert!(r.ok && r.output.contains("hello-loopback"), "{}", r.output);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(
            head.lock().unwrap().contains("Bearer local-tok-123"),
            "the secret was substituted into the request"
        );
        assert!(
            !r.output.contains("local-tok-123"),
            "the value never comes back"
        );

        // The secret exists but its policy does not include the loopback host:
        // blocked before any request is made.
        let r = call(url("LI")).await;
        assert!(
            !r.ok && r.output.contains("may only be sent to: api.linkedin.com"),
            "{}",
            r.output
        );
        // A secret with no allowed hosts allows nowhere (fail-closed).
        let r = call(url("LOCALEMPTY")).await;
        assert!(!r.ok && r.output.contains("not allowed"), "{}", r.output);
        // No secret at all: plain http to loopback stays blocked.
        let r = call(json!({"url": format!("http://127.0.0.1:{port}/x")})).await;
        assert!(!r.ok && r.output.contains("https"), "{}", r.output);
        // A missing secret on a loopback URL surfaces as not-found, not SSRF.
        let r = call(url("NOPE")).await;
        assert!(
            !r.ok && r.output.contains("no secret named NOPE"),
            "{}",
            r.output
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "blocked calls made no request"
        );

        // Private LAN stays blocked even when a secret explicitly allows it.
        let r = call(json!({
            "url": "https://192.168.1.5/x",
            "headers": {"Authorization": "Bearer {{secret:LAN}}"},
        }))
        .await;
        assert!(!r.ok && r.output.contains("private"), "{}", r.output);
        let r = call(json!({
            "url": "http://192.168.1.5/x",
            "headers": {"Authorization": "Bearer {{secret:LAN}}"},
        }))
        .await;
        assert!(!r.ok && r.output.contains("https"), "{}", r.output);

        // Public https host policy is unchanged (one bad secret blocks all).
        let r = call(json!({
            "url": format!("http://127.0.0.1:{port}/x"),
            "headers": {"Authorization": "Bearer {{secret:LOCAL}} {{secret:LI}}"},
        }))
        .await;
        assert!(
            !r.ok && r.output.contains("api.linkedin.com"),
            "{}",
            r.output
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn loopback_host_classification() {
        for h in ["127.0.0.1", "127.0.0.2", "localhost", "::1", "[::1]"] {
            assert!(is_loopback_host(h), "{h}");
        }
        for h in ["192.168.1.5", "10.0.0.1", "example.com", "api.localhost"] {
            assert!(!is_loopback_host(h), "{h}");
        }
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
