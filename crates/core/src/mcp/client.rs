//! One live connection to one MCP server (stdio child process or streamable HTTP).
//!
//! Everything secret has already been resolved by the caller: this module only moves bytes.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rmcp::model::CallToolRequestParams;
use rmcp::service::{NotificationContext, RoleClient, RunningService};
use rmcp::transport::auth::{AuthClient, AuthorizationManager};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ClientHandler, ServiceExt};
use serde_json::Value;

/// How long a server gets to start and answer `initialize` + `tools/list`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Default ceiling for one tool call.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// Environment variables a stdio server inherits. Everything else in the daemon's environment
/// (API keys!) stays out; a server gets exactly what its config adds on top.
const INHERITED_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SYSTEMROOT",
    "COMSPEC",
    "PATHEXT",
];

/// A server definition with every `{{secret:..}}` placeholder already filled in.
pub enum Launch {
    Stdio {
        command: String,
        args: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: Option<PathBuf>,
    },
    Http {
        url: String,
        headers: BTreeMap<String, String>,
        /// OAuth: a signed-in manager; it adds the access token and refreshes it as needed.
        auth: Option<Box<AuthorizationManager>>,
    },
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Launch::Stdio { command, .. } => write!(f, "Launch::Stdio({command})"),
            Launch::Http { url, .. } => write!(f, "Launch::Http({url})"),
        }
    }
}

/// A tool a server offers, as it described itself. Untrusted data.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    pub schema: Value,
    pub read_only_hint: bool,
}

/// What came back from `tools/call`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallOutcome {
    pub is_error: bool,
    pub text: String,
}

#[derive(Debug)]
pub enum ConnectError {
    /// The server wants a sign-in (HTTP 401); `challenge` is its `WWW-Authenticate` value.
    AuthRequired {
        challenge: String,
    },
    Failed(String),
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::AuthRequired { .. } => write!(f, "the server requires sign-in"),
            ConnectError::Failed(m) => write!(f, "{m}"),
        }
    }
}

struct Handler {
    changed: Arc<AtomicBool>,
}

impl ClientHandler for Handler {
    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.changed.store(true, Ordering::SeqCst);
    }
}

pub struct Connection {
    service: RunningService<RoleClient, Handler>,
    changed: Arc<AtomicBool>,
}

impl Connection {
    pub async fn connect(launch: Launch) -> Result<Self, ConnectError> {
        let changed = Arc::new(AtomicBool::new(false));
        let handler = Handler {
            changed: changed.clone(),
        };
        let fut = async {
            match launch {
                Launch::Stdio {
                    command,
                    args,
                    env,
                    cwd,
                } => {
                    let mut cmd = tokio::process::Command::new(&command);
                    cmd.args(&args).env_clear().kill_on_drop(true);
                    for k in INHERITED_ENV {
                        if *k == "PATH" {
                            cmd.env(k, crate::user_path::user_path());
                        } else if let Some(v) = std::env::var_os(k) {
                            cmd.env(k, v);
                        }
                    }
                    cmd.envs(&env);
                    if let Some(dir) = cwd {
                        cmd.current_dir(dir);
                    }
                    let (transport, _stderr) = TokioChildProcess::builder(cmd)
                        .stderr(std::process::Stdio::null())
                        .spawn()
                        .map_err(|e| {
                            ConnectError::Failed(format!("cannot start `{command}`: {e}"))
                        })?;
                    handler
                        .serve(transport)
                        .await
                        .map_err(|e| ConnectError::Failed(format!("handshake failed: {e}")))
                }
                Launch::Http { url, headers, auth } => {
                    let mut cfg = StreamableHttpClientTransportConfig::with_uri(url);
                    let mut custom = HashMap::new();
                    for (k, v) in &headers {
                        if k.eq_ignore_ascii_case("authorization")
                            && let Some(tok) = v.strip_prefix("Bearer ")
                        {
                            cfg = cfg.auth_header(tok.to_owned());
                            continue;
                        }
                        let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
                            .map_err(|e| ConnectError::Failed(format!("bad header {k}: {e}")))?;
                        let val = reqwest::header::HeaderValue::from_str(v).map_err(|e| {
                            ConnectError::Failed(format!("bad header value for {k}: {e}"))
                        })?;
                        custom.insert(name, val);
                    }
                    cfg = cfg.custom_headers(custom);
                    let http = reqwest::Client::builder()
                        .redirect(reqwest::redirect::Policy::none())
                        .build()
                        .map_err(|e| ConnectError::Failed(e.to_string()))?;
                    match auth {
                        Some(mgr) => {
                            let transport = StreamableHttpClientTransport::with_client(
                                AuthClient::new(http, *mgr),
                                cfg,
                            );
                            handler.serve(transport).await.map_err(classify)
                        }
                        None => {
                            let transport = StreamableHttpClientTransport::with_client(http, cfg);
                            handler.serve(transport).await.map_err(classify)
                        }
                    }
                }
            }
        };
        let service = tokio::time::timeout(CONNECT_TIMEOUT, fut)
            .await
            .map_err(|_| ConnectError::Failed("timed out starting the server".into()))??;
        Ok(Self { service, changed })
    }

    pub async fn list_tools(&self) -> Result<Vec<RemoteTool>, String> {
        let tools = tokio::time::timeout(CONNECT_TIMEOUT, self.service.list_all_tools())
            .await
            .map_err(|_| "timed out listing tools".to_owned())?
            .map_err(|e| format!("tools/list failed: {e}"))?;
        // Serialize rather than reach into fields: the wire shape is the stable part.
        Ok(tools
            .iter()
            .filter_map(|t| serde_json::to_value(t).ok())
            .filter_map(|v| {
                Some(RemoteTool {
                    name: v.get("name")?.as_str()?.to_owned(),
                    description: v
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    schema: v
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!({"type": "object"})),
                    read_only_hint: v
                        .pointer("/annotations/readOnlyHint")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
            })
            .collect())
    }

    pub async fn call(
        &self,
        tool: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<CallOutcome, String> {
        let mut params = CallToolRequestParams::new(tool.to_owned());
        match args {
            Value::Object(map) => params.arguments = Some(map),
            Value::Null => {}
            _ => return Err("arguments must be a JSON object".into()),
        }
        let result = tokio::time::timeout(timeout, self.service.call_tool(params))
            .await
            .map_err(|_| format!("the call took longer than {}s", timeout.as_secs()))?
            .map_err(|e| format!("call failed: {e}"))?;
        let v = serde_json::to_value(&result).map_err(|e| e.to_string())?;
        Ok(CallOutcome {
            is_error: v.get("isError").and_then(Value::as_bool).unwrap_or(false),
            text: render_content(&v),
        })
    }

    /// `true` once, after the server announced that its tool list changed.
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }

    pub fn is_closed(&self) -> bool {
        self.service.is_closed()
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(5), self.service.close()).await;
    }
}

fn classify(e: impl std::fmt::Display + std::fmt::Debug) -> ConnectError {
    let dbg = format!("{e:?}");
    let shown = e.to_string();
    if dbg.contains("AuthRequired") || shown.contains("authorization required") {
        let challenge = shown
            .split_once("authorization required: ")
            .map(|(_, c)| c.to_owned())
            .unwrap_or_default();
        return ConnectError::AuthRequired { challenge };
    }
    ConnectError::Failed(format!("handshake failed: {shown}"))
}

/// Flatten a `CallToolResult` (as JSON) into text the model can read. Images and other binary
/// content become a short note; structured content is appended when there is no text.
fn render_content(v: &Value) -> String {
    let mut parts = Vec::new();
    for block in v
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(Value::as_str) {
                    parts.push(t.to_owned());
                }
            }
            Some("image") => parts.push(format!(
                "[image: {}, not shown]",
                block
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown type")
            )),
            Some("audio") => parts.push("[audio, not shown]".into()),
            Some("resource") => match block.pointer("/resource/text").and_then(Value::as_str) {
                Some(t) => parts.push(t.to_owned()),
                None => parts.push(format!(
                    "[binary resource {}, not shown]",
                    block
                        .pointer("/resource/uri")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                )),
            },
            Some("resource_link") => parts.push(format!(
                "[resource link: {}]",
                block.get("uri").and_then(Value::as_str).unwrap_or("")
            )),
            _ => {}
        }
    }
    if parts.is_empty()
        && let Some(s) = v.get("structuredContent").filter(|s| !s.is_null())
    {
        parts.push(s.to_string());
    }
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_text_and_placeholders() {
        let v = json!({"content": [
            {"type": "text", "text": "hello"},
            {"type": "image", "data": "AAAA", "mimeType": "image/png"},
            {"type": "resource", "resource": {"uri": "file:///a", "text": "body"}},
            {"type": "resource_link", "uri": "file:///b", "name": "b"}
        ]});
        let t = render_content(&v);
        assert!(t.contains("hello") && t.contains("body"));
        assert!(t.contains("[image: image/png, not shown]"));
        assert!(!t.contains("AAAA"), "binary data never reaches the model");
        assert!(t.contains("file:///b"));
    }

    #[test]
    fn falls_back_to_structured_content() {
        let v = json!({"content": [], "structuredContent": {"n": 1}});
        assert_eq!(render_content(&v), r#"{"n":1}"#);
    }
}
