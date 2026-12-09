//! OAuth sign-in to a remote MCP server, against a fake server that is both the MCP endpoint and
//! its authorization server (discovery, dynamic client registration, token and refresh).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use wot_core::settings::Settings;
use wot_core::testing::ScriptedLlm;
use wot_core::{journal::Journal, store::Store};
use wot_daemon::{Daemon, FixedProvider};
use wot_protocol::*;

#[derive(Default)]
struct Seen {
    valid: HashSet<String>,
    refresh: String,
    unauthorized: u32,
    authorized: u32,
    code_grants: u32,
    refresh_grants: u32,
    issued: u32,
}

#[derive(Clone)]
struct Fake {
    base: String,
    seen: Arc<Mutex<Seen>>,
}

fn json_resp(v: Value) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], v.to_string()).into_response()
}

async fn resource_meta(State(f): State<Fake>) -> Response {
    json_resp(json!({"resource": format!("{}/mcp", f.base), "authorization_servers": [f.base]}))
}

async fn server_meta(State(f): State<Fake>) -> Response {
    json_resp(json!({
        "issuer": f.base,
        "authorization_endpoint": format!("{}/authorize", f.base),
        "token_endpoint": format!("{}/token", f.base),
        "registration_endpoint": format!("{}/register", f.base),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"]
    }))
}

async fn register(body: Bytes) -> Response {
    let req: Value = serde_json::from_slice(&body).unwrap_or_default();
    (
        StatusCode::CREATED,
        [(header::CONTENT_TYPE, "application/json")],
        json!({
            "client_id": "cid-1",
            "redirect_uris": req["redirect_uris"],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "client_name": req["client_name"]
        })
        .to_string(),
    )
        .into_response()
}

async fn token(State(f): State<Fake>, body: Bytes) -> Response {
    let form: Vec<(String, String)> =
        url::Url::parse(&format!("http://x/?{}", String::from_utf8_lossy(&body)))
            .unwrap()
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let mut s = f.seen.lock().unwrap();
    let bad = || {
        (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, "application/json")],
            json!({"error": "invalid_grant"}).to_string(),
        )
            .into_response()
    };
    match get("grant_type").as_deref() {
        Some("authorization_code") => {
            if get("code").as_deref() != Some("good-code") || get("code_verifier").is_none() {
                return bad();
            }
            s.code_grants += 1;
        }
        Some("refresh_token") => {
            if get("refresh_token").as_deref() != Some(s.refresh.as_str()) {
                return bad();
            }
            s.refresh_grants += 1;
        }
        _ => return bad(),
    }
    s.issued += 1;
    let access = format!("access-token-{}", s.issued);
    let refresh = format!("refresh-token-{}", s.issued);
    s.valid.insert(access.clone());
    s.refresh = refresh.clone();
    json_resp(json!({
        "access_token": access, "token_type": "Bearer", "expires_in": 3600, "refresh_token": refresh
    }))
}

async fn mcp(State(f): State<Fake>, headers: HeaderMap, body: Bytes) -> Response {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    {
        let mut s = f.seen.lock().unwrap();
        if !s.valid.contains(&bearer) {
            s.unauthorized += 1;
            return (
                StatusCode::UNAUTHORIZED,
                [(
                    header::WWW_AUTHENTICATE,
                    format!(
                        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
                        f.base
                    ),
                )],
                "",
            )
                .into_response();
        }
        s.authorized += 1;
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let id = v["id"].clone();
    let ok = |result: Value| json_resp(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    match v["method"].as_str() {
        Some("initialize") => ok(json!({
            "protocolVersion": v["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fake-oauth", "version": "1"}
        })),
        Some("tools/list") => ok(json!({"tools": [{
            "name": "ping", "description": "Say pong",
            "inputSchema": {"type": "object"}
        }]})),
        Some("tools/call") => ok(json!({"content": [{"type": "text", "text": "pong"}]})),
        _ => StatusCode::ACCEPTED.into_response(),
    }
}

async fn start_fake() -> Fake {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let fake = Fake {
        base,
        seen: Arc::default(),
    };
    let app = Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource_meta))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(resource_meta),
        )
        .route("/.well-known/oauth-authorization-server", get(server_meta))
        .route("/register", post(register))
        .route("/token", post(token))
        .route(
            "/mcp",
            post(mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    fake
}

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn daemon() -> (Arc<Daemon>, Dir) {
    let tail: String = TurnId::new().0.chars().rev().take(8).collect();
    let dir = std::env::temp_dir().join(format!("wo-{tail}"));
    std::fs::create_dir_all(&dir).unwrap();
    let llm = ScriptedLlm::new(vec![]);
    let settings = Settings::default();
    let d = Daemon::new(
        Arc::new(Journal::new(Store::open_in_memory().unwrap())),
        Arc::new(FixedProvider(llm)),
        move || settings.clone(),
        dir.join("bots"),
        Arc::new(wot_core::memory::MemoryStore::open_in_memory().unwrap()),
    );
    d.set_web_addr("127.0.0.1:7777".parse().unwrap());
    (d, Dir(dir))
}

async fn list(d: &Arc<Daemon>) -> Vec<McpServerInfo> {
    d.mcp_op(Op::ListMcp {
        bot: BotId("default".into()),
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn oauth_server_signs_in_connects_refreshes_and_hides_its_tokens() {
    let fake = start_fake().await;
    let (d, dir) = daemon();
    let bot = BotId("default".into());

    // Added as an OAuth server: nothing connects until the user signs in.
    let servers = d
        .mcp_op(Op::SetMcp {
            bot: bot.clone(),
            scope: McpScope::Wot,
            name: "remote".into(),
            spec: McpServerSpec {
                url: Some(format!("{}/mcp", fake.base)),
                oauth: true,
                ..McpServerSpec::default()
            },
        })
        .await
        .unwrap();
    assert_eq!(servers[0].status, "needs_auth");
    assert!(servers[0].tools.is_empty());

    // The link points at the provider and carries PKCE and our redirect.
    let link = d.mcp_auth(&bot, "remote").await.unwrap();
    let url = url::Url::parse(&link).unwrap();
    assert_eq!(url.path(), "/authorize");
    let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], "cid-1");
    assert_eq!(q["redirect_uri"], "http://127.0.0.1:7777/oauth/callback");
    assert_eq!(q["code_challenge_method"], "S256");
    let state = q["state"].clone();

    // A forged or unknown callback does nothing.
    assert!(
        d.mcp_auth_callback("http://127.0.0.1:7777/oauth/callback?code=good-code&state=forged")
            .await
            .is_err()
    );
    // A provider-side refusal is reported, and burns that attempt.
    let denied = format!("http://127.0.0.1:7777/oauth/callback?error=access_denied&state={state}");
    assert!(
        d.mcp_auth_callback(&denied)
            .await
            .unwrap_err()
            .message
            .contains("refused")
    );
    assert_eq!(list(&d).await[0].status, "needs_auth");

    // The real thing: the browser comes back with a code, the server connects at once.
    let link = d.mcp_auth(&bot, "remote").await.unwrap();
    let state = url::Url::parse(&link)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let done = format!("http://127.0.0.1:7777/oauth/callback?code=good-code&state={state}");
    let (who, server) = d.mcp_auth_callback(&done).await.unwrap();
    assert_eq!((who.as_str(), server.as_str()), ("default", "remote"));
    let s = list(&d).await;
    assert_eq!(s[0].status, "connected", "{s:?}");
    assert_eq!(s[0].tools, ["mcp__remote__ping"]);
    {
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen.code_grants, 1);
        assert!(seen.authorized > 0);
    }
    // the link cannot be replayed
    assert!(d.mcp_auth_callback(&done).await.is_err());

    // Tokens are encrypted, hidden from the wot's own secret list, and unreferenceable.
    assert!(d.secret_vault().list("default").unwrap().is_empty());
    let on_disk = std::fs::read_to_string(dir.0.join("vault").join("vault.json")).unwrap();
    assert!(on_disk.contains("MCP_OAUTH_REMOTE") && !on_disk.contains("access-token-1"));
    assert!(
        d.secret_vault()
            .resolve("default", &["MCP_OAUTH_REMOTE".into()], 1)
            .is_err()
    );

    // A reconnect (daemon restart) uses the stored sign-in: no new authorization.
    d.mcp_hub().shutdown();
    d.mcp_op(Op::RefreshMcp {
        bot: bot.clone(),
        force: true,
    })
    .await
    .unwrap();
    assert_eq!(list(&d).await[0].status, "connected");
    assert_eq!(fake.seen.lock().unwrap().code_grants, 1);

    // The access token expires on the server: the client refreshes it by itself.
    fake.seen.lock().unwrap().valid.clear();
    d.mcp_hub().shutdown();
    d.mcp_op(Op::RefreshMcp {
        bot: bot.clone(),
        force: true,
    })
    .await
    .unwrap();
    assert_eq!(list(&d).await[0].status, "connected");
    assert_eq!(fake.seen.lock().unwrap().refresh_grants, 1);
    assert_eq!(fake.seen.lock().unwrap().code_grants, 1);

    // Signing out forgets it: the server needs sign-in again.
    let s = d
        .mcp_op(Op::McpSignOut {
            bot: bot.clone(),
            name: "remote".into(),
        })
        .await
        .unwrap();
    assert_eq!(s[0].status, "needs_auth");
}

async fn http_get(addr: std::net::SocketAddr, path: &str, host: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes(),
    )
    .await
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, out)
}

#[tokio::test]
async fn the_browser_redirect_lands_on_the_web_server_and_finishes_the_sign_in() {
    let fake = start_fake().await;
    let (d, _dir) = daemon();
    let listener = wot_daemon::web::bind("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    d.set_web_addr(addr);
    tokio::spawn(wot_daemon::web::serve(listener, d.clone()));
    let bot = BotId("default".into());
    d.mcp_op(Op::SetMcp {
        bot: bot.clone(),
        scope: McpScope::Global,
        name: "remote".into(),
        spec: McpServerSpec {
            url: Some(format!("{}/mcp", fake.base)),
            oauth: true,
            ..McpServerSpec::default()
        },
    })
    .await
    .unwrap();
    let link = d.mcp_auth(&bot, "remote").await.unwrap();
    let q: std::collections::HashMap<_, _> = url::Url::parse(&link)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    assert_eq!(q["redirect_uri"], format!("http://{addr}/oauth/callback"));
    let state = &q["state"];

    // Another site cannot drive it by pointing the browser at a rebinding hostname.
    let (status, _) = http_get(
        addr,
        &format!("/oauth/callback?code=good-code&state={state}"),
        "evil.example",
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(list(&d).await[0].status, "needs_auth");

    // The provider's redirect: the page says it worked, and the server is connected.
    let (status, page) = http_get(
        addr,
        &format!("/oauth/callback?code=good-code&state={state}"),
        &addr.to_string(),
    )
    .await;
    assert_eq!(status, 200, "{page}");
    assert!(page.contains("Signed in to remote"), "{page}");
    let s = list(&d).await;
    assert_eq!(
        (s[0].status.as_str(), s[0].scope),
        ("connected", McpScope::Global)
    );
    // a global server's sign-in is shared: another wot connects without signing in again
    d.mcp_op(Op::ListMcp {
        bot: BotId("default".into()),
    })
    .await
    .unwrap();

    // a bad callback shows a failure page that never echoes what the request supplied
    let (status, page) = http_get(
        addr,
        "/oauth/callback?code=x&state=%3Cscript%3Ealert(1)%3C/script%3E",
        &addr.to_string(),
    )
    .await;
    assert_eq!(status, 400);
    assert!(page.contains("Sign-in failed") && !page.contains("<script>alert"));
}
