//! The embedded web UI: one HTML page at `/` and the same JSON protocol over a WebSocket at `/ws`.
//!
//! Loopback only for now. Because browsers will happily open WebSockets to `localhost` on behalf
//! of any web page, `/ws` insists on a same-origin `Origin` and a loopback `Host` (this also
//! defeats DNS rebinding). Per-device tokens and pairing come before any wider exposure.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;

use crate::daemon::Daemon;
use crate::server::{FrameError, run_connection};

const INDEX_HTML: &str = include_str!("../../../apps/web/index.html");
const MAX_WS_FRAME: usize = 4 * 1024 * 1024;

/// Bind the web listener. Only loopback addresses are accepted.
pub async fn bind(addr: SocketAddr) -> std::io::Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the web UI only listens on loopback addresses for now (no authentication yet)",
        ));
    }
    TcpListener::bind(addr).await
}

pub fn router(daemon: Arc<Daemon>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/ws", get(ws))
        .route("/oauth/callback", get(oauth_callback))
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .with_state(daemon)
}

pub async fn serve(listener: TcpListener, daemon: Arc<Daemon>) {
    let shutdown = daemon.shutdown_token();
    let app = router(daemon);
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await
    {
        tracing::warn!(error = %e, "web server stopped");
    }
}

/// Where an OAuth provider sends the browser after the user signs in to an MCP server. The
/// pending sign-in is matched by its unguessable `state`, so a forged request does nothing; the
/// page says only whether it worked (never anything the request supplied).
async fn oauth_callback(
    State(daemon): State<Arc<Daemon>>,
    headers: HeaderMap,
    axum::extract::RawQuery(query): axum::extract::RawQuery,
) -> Response {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    };
    if !loopback_host(host) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let url = format!("http://{host}/oauth/callback?{}", query.unwrap_or_default());
    let (status, title, body) = match daemon.mcp_auth_callback(&url).await {
        Ok((_, server)) => (
            StatusCode::OK,
            "Signed in",
            format!(
                "Signed in to {}. You can close this tab.",
                html_escape(&server)
            ),
        ),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            "Sign-in failed",
            html_escape(&e.message),
        ),
    };
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(format!(
            "<!doctype html><meta charset=utf-8><title>{title}</title>\
             <body style=\"font:16px system-ui;margin:3rem auto;max-width:32rem\"><h2>{title}</h2><p>{body}</p>"
        )),
    )
        .into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

async fn index() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(INDEX_HTML),
    )
        .into_response()
}

/// `host` or `host:port` is a loopback name.
fn loopback_host(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

/// Accept only browsers that loaded our own page from this host.
fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    if !loopback_host(host) {
        return false;
    }
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        // Non-browser clients (scripts, tests) send no Origin; they already need local access.
        None => true,
        Some(origin) => origin.strip_prefix("http://").is_some_and(|o| o == host),
    }
}

async fn ws(
    State(daemon): State<Arc<Daemon>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers) {
        return (StatusCode::FORBIDDEN, "forbidden origin").into_response();
    }
    upgrade
        .max_message_size(MAX_WS_FRAME)
        .on_upgrade(move |socket| socket_loop(daemon, socket))
}

async fn socket_loop(daemon: Arc<Daemon>, socket: WebSocket) {
    let (mut sink, stream) = socket.split();
    let frames = stream
        .take_while(|m| futures_util::future::ready(!matches!(m, Ok(Message::Close(_)) | Err(_))))
        .filter_map(|m| async move {
            match m {
                Ok(Message::Text(t)) => Some(Ok::<String, FrameError>(t.as_str().to_owned())),
                _ => None, // pings are answered by the library; binary frames are ignored
            }
        })
        .boxed();
    run_connection(daemon, frames, move |mut out_rx| async move {
        while let Some(msg) = out_rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else {
                continue;
            };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(host: &str, origin: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, host.parse().unwrap());
        if let Some(o) = origin {
            h.insert(header::ORIGIN, o.parse().unwrap());
        }
        h
    }

    #[test]
    fn only_same_origin_loopback_pages_may_connect() {
        assert!(origin_allowed(&headers(
            "127.0.0.1:7777",
            Some("http://127.0.0.1:7777")
        )));
        assert!(origin_allowed(&headers(
            "localhost:7777",
            Some("http://localhost:7777")
        )));
        assert!(origin_allowed(&headers("localhost:7777", None)));
        // another site, or a different loopback port/name, is refused
        assert!(!origin_allowed(&headers(
            "localhost:7777",
            Some("https://evil.example")
        )));
        assert!(!origin_allowed(&headers(
            "localhost:7777",
            Some("http://localhost:9999")
        )));
        assert!(!origin_allowed(&headers(
            "127.0.0.1:7777",
            Some("http://localhost:7777")
        )));
        // DNS rebinding: a hostile name pointing at 127.0.0.1
        assert!(!origin_allowed(&headers(
            "evil.example:7777",
            Some("http://evil.example:7777")
        )));
        assert!(!origin_allowed(&HeaderMap::new()));
    }
}
