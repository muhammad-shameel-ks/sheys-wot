//! Remote access: a second loopback listener that only paired phones can talk to, meant to sit
//! behind a tunnel (`cloudflared`, Tailscale, a reverse proxy). Everything inside the WebSocket is
//! end-to-end encrypted (`wot-remote`), so whoever runs the tunnel sees only sizes and timing.
//!
//! Separate from the web UI (`web.rs`), which has no login and must never be tunnelled. Off by
//! default; while on but idle it is one listening socket and no timers.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::ListenerExt;
use futures_util::future::BoxFuture;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::sync::CancellationToken;
use wot_core::memory::now_ms;
use wot_core::tools::remote::RemoteProvider;
use wot_protocol::{
    DeviceInfo, ErrorCode, Op, PairingRequest, RemoteInfo, SessionEvent, SessionId, TurnOptions,
};
use wot_remote::{ClientHello, Key, KeyPair, MAX_RECORD, Opener, PairingLink, Responder, Sealer};

use crate::daemon::{Daemon, OpError};
use crate::server::{Access, FrameError, MAX_FRAME_BYTES, run_connection_with};

pub const DEFAULT_PORT: u16 = 6769;
const PATH: &str = "/remote";
/// WebSocket close code for a phone this computer does not know (never paired, or revoked).
pub const CLOSE_NOT_PAIRED: u16 = 4401;
const PAIRING_TTL: Duration = Duration::from_secs(10 * 60);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections that have not proven who they are yet, at most.
const MAX_STRANGERS: usize = 16;
/// Tunnels drop quiet connections (Cloudflare after about 100 s), so a connected phone is pinged.
const PING_EVERY: Duration = Duration::from_secs(30);
const SILENCE_LIMIT: Duration = Duration::from_secs(90);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_NAME: usize = 40;

/// `<data>/vault/remote.json`, mode 0600.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    enabled: bool,
    url: Option<String>,
    port: Option<u16>,
    /// This computer's private and public key; made the first time remote access is turned on.
    keys: Option<(String, String)>,
    devices: Vec<Device>,
    /// The chat a wot started pairing from, so a restart can close its QR code.
    #[serde(default)]
    waiting: Option<Waiting>,
}

/// A pairing a wot started: its chat is told how it ends. Any phone that pairs ends it,
/// whichever QR code it used.
#[derive(Clone, Serialize, Deserialize)]
struct Waiting {
    id: String,
    session: SessionId,
    /// A phone already failed with a bad code; the chat hears about that once.
    #[serde(default)]
    failed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Device {
    id: String,
    key: String,
    name: String,
    paired_at_ms: i64,
    last_seen_ms: Option<i64>,
}

impl Saved {
    fn keys(&self) -> Option<KeyPair> {
        let (private, public) = self.keys.as_ref()?;
        Some(KeyPair {
            private: wot_remote::decode_key(private)?,
            public: wot_remote::decode_key(public)?,
        })
    }
}

/// One phone's open connection.
struct Live {
    conn: u64,
    device: String,
    stop: CancellationToken,
}

#[derive(Default)]
struct Inner {
    /// The outstanding pairing code. In memory only, and only the newest one works.
    code: Option<(String, std::time::Instant)>,
    live: Vec<Live>,
    next_conn: u64,
    /// The running listener: its port and how to stop it.
    listener: Option<(u16, CancellationToken)>,
    /// The running check's question and the answer only this daemon knows.
    check: Option<(String, String)>,
}

pub struct Remote {
    file: PathBuf,
    /// Also serializes every read-modify-write of `file`.
    inner: Mutex<Inner>,
    /// One `SetRemote` at a time.
    switching: tokio::sync::Mutex<()>,
}

fn internal(e: impl std::fmt::Display) -> OpError {
    OpError::new(ErrorCode::Internal, e.to_string())
}

fn bad(message: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::BadRequest, message)
}

impl Remote {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self {
            file,
            inner: Mutex::default(),
            switching: tokio::sync::Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().expect("remote poisoned")
    }

    fn load(&self) -> Result<Saved, OpError> {
        match std::fs::read(&self.file) {
            Ok(raw) => serde_json::from_slice(&raw)
                .map_err(|e| internal(format!("{} is damaged: {e}", self.file.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
            Err(e) => Err(internal(e)),
        }
    }

    fn save(&self, s: &Saved) -> Result<(), OpError> {
        let dir = self.file.parent().ok_or_else(|| internal("no directory"))?;
        let raw = serde_json::to_vec_pretty(s).map_err(internal)?;
        wot_core::vault::write_private(dir, &self.file, &raw).map_err(internal)
    }

    fn info(&self) -> Result<RemoteInfo, OpError> {
        let inner = self.lock();
        let s = self.load()?;
        let port = inner.listener.as_ref().map(|(p, _)| *p);
        Ok(RemoteInfo {
            enabled: s.enabled,
            listening: port.is_some(),
            url: s.url,
            port: port.or(s.port).unwrap_or(DEFAULT_PORT),
            devices: s
                .devices
                .into_iter()
                .map(|d| DeviceInfo {
                    connected: inner.live.iter().any(|l| l.device == d.id),
                    id: d.id,
                    name: d.name,
                    paired_at_ms: d.paired_at_ms,
                    last_seen_ms: d.last_seen_ms,
                })
                .collect(),
        })
    }

    /// A pairing link and when it expires: a fresh one that replaces any earlier one, or with
    /// `request` the current one, as long as that wot's pairing is still open.
    pub(crate) fn link(&self, request: Option<&str>) -> Result<(String, i64), OpError> {
        let mut inner = self.lock();
        let s = self.load()?;
        self.link_locked(&mut inner, &s, request)
    }

    fn link_locked(
        &self,
        inner: &mut Inner,
        s: &Saved,
        request: Option<&str>,
    ) -> Result<(String, i64), OpError> {
        let (Some(url), Some(keys), true) = (s.url.clone(), s.keys(), inner.listener.is_some())
        else {
            return Err(bad("remote access is off; turn it on first"));
        };
        let now = std::time::Instant::now();
        let (code, until) = if let Some(id) = request {
            let open = s.waiting.as_ref().is_some_and(|w| w.id == id);
            inner
                .code
                .clone()
                .filter(|(_, until)| open && now < *until)
                .ok_or_else(|| bad("this pairing is over; ask for a new QR code"))?
        } else {
            let code = wot_core::vault::random_token().map_err(internal)?;
            let fresh = (code, now + PAIRING_TTL);
            inner.code = Some(fresh.clone());
            fresh
        };
        let link = PairingLink {
            url,
            daemon: keys.public,
            code,
        };
        let left = i64::try_from((until - now).as_millis()).unwrap_or(0);
        Ok((link.to_string(), now_ms() + left))
    }

    /// Start a pairing for the wot in `session`. Returns the request and the one it replaces.
    fn request(&self, session: &SessionId) -> Result<(PairingRequest, Option<Waiting>), OpError> {
        let mut inner = self.lock();
        let mut s = self.load()?;
        let (_, expires_at_ms) = self.link_locked(&mut inner, &s, None)?;
        let mut id = wot_core::vault::random_token().map_err(internal)?;
        id.truncate(8);
        let replaced = s.waiting.replace(Waiting {
            id: id.clone(),
            session: session.clone(),
            failed: false,
        });
        self.save(&s)?;
        Ok((PairingRequest { id, expires_at_ms }, replaced))
    }

    /// Take the open pairing once its code has run out; `Err` = look again then.
    fn expired(&self, id: &str) -> Result<Option<Waiting>, std::time::Instant> {
        let mut inner = self.lock();
        let Ok(mut s) = self.load() else {
            return Ok(None);
        };
        if s.waiting.as_ref().is_none_or(|w| w.id != id) {
            return Ok(None);
        }
        if let Some((_, until)) = &inner.code
            && std::time::Instant::now() < *until
        {
            return Err(*until);
        }
        inner.code = None;
        let waiting = s.waiting.take();
        let _ = self.save(&s);
        Ok(waiting)
    }

    /// Ask our own public address a question only this daemon can answer.
    pub(crate) async fn check(&self) -> Result<String, String> {
        let token = || wot_core::vault::random_token().map_err(|e| e.to_string());
        let (ask, answer) = (token()?, token()?);
        let (url, port) = {
            let mut inner = self.lock();
            let s = self.load().map_err(|e| e.message)?;
            let (Some(url), Some((port, _))) = (s.url, &inner.listener) else {
                return Err("Remote access is off, so there is nothing to check yet.".into());
            };
            let port = *port;
            inner.check = Some((ask.clone(), answer.clone()));
            (url, port)
        };
        let result = probe(&url, &ask).await;
        let host = url.split('/').nth(2).unwrap_or(&url);
        match result {
            Ok((200, body)) if body == answer => {
                Ok(format!("{host} reaches this computer. Phones can connect."))
            }
            Ok((status, _)) => Err(explain(status, host, port)),
            Err(e) => Err(format!(
                "Could not reach {host}: {e}. Is the address right, and does its DNS record exist? \
                 A new one can take a few minutes."
            )),
        }
    }

    fn revoke(&self, id: &str) -> Result<(), OpError> {
        let inner = self.lock();
        let mut s = self.load()?;
        let before = s.devices.len();
        s.devices.retain(|d| d.id != id);
        if s.devices.len() == before {
            return Err(OpError::new(ErrorCode::NotFound, "no such phone"));
        }
        self.save(&s)?;
        for l in inner.live.iter().filter(|l| l.device == id) {
            l.stop.cancel();
        }
        Ok(())
    }

    /// Forget every phone (data wipe). The address and this computer's key stay.
    pub(crate) fn unpair_all(&self) -> Result<(), OpError> {
        let mut inner = self.lock();
        inner.code = None;
        for l in &inner.live {
            l.stop.cancel();
        }
        let mut s = self.load()?;
        if s.devices.is_empty() && s.waiting.is_none() {
            return Ok(());
        }
        s.devices.clear();
        s.waiting = None;
        self.save(&s)
    }

    /// Let a phone in: one we know, or a new one holding the current pairing code (used up here).
    /// `None` = not paired. Done under one lock, so a revoke can never miss a connection.
    fn admit(
        &self,
        key: &Key,
        hello: &ClientHello,
        parent: &CancellationToken,
    ) -> Result<(Option<Admission>, Option<PairingNews>), OpError> {
        let mut inner = self.lock();
        let mut s = self.load()?;
        let key = wot_remote::encode_key(key);
        let mut news = None;
        let device = if let Some(d) = s.devices.iter().find(|d| d.key == key) {
            d.id.clone()
        } else {
            let valid = |(code, until): &(String, std::time::Instant)| {
                hello.code.as_ref() == Some(code) && std::time::Instant::now() < *until
            };
            if !inner.code.as_ref().is_some_and(valid) {
                if hello.code.is_some()
                    && let Some(w) = s.waiting.as_mut().filter(|w| !w.failed)
                {
                    w.failed = true;
                    news = Some(PairingNews::BadCode(w.session.clone()));
                    self.save(&s)?;
                }
                return Ok((None, news));
            }
            let mut id = wot_core::vault::random_token().map_err(internal)?;
            id.truncate(8);
            let name = clean_name(&hello.name);
            news = s
                .waiting
                .take()
                .map(|w| PairingNews::Paired(w, name.clone()));
            s.devices.push(Device {
                id: id.clone(),
                key,
                name,
                paired_at_ms: now_ms(),
                last_seen_ms: None,
            });
            self.save(&s)?;
            inner.code = None;
            tracing::info!(device = %id, "phone paired");
            id
        };
        let conn = inner.next_conn;
        inner.next_conn += 1;
        let stop = parent.child_token();
        inner.live.push(Live {
            conn,
            device: device.clone(),
            stop: stop.clone(),
        });
        Ok((Some((conn, device, stop)), news))
    }

    fn leave(&self, conn: u64) {
        self.lock().live.retain(|l| l.conn != conn);
    }

    fn seen(&self, id: &str) {
        let _inner = self.lock();
        let result = self.load().and_then(|mut s| {
            if let Some(d) = s.devices.iter_mut().find(|d| d.id == id) {
                d.last_seen_ms = Some(now_ms());
                self.save(&s)?;
            }
            Ok(())
        });
        if let Err(e) = result {
            tracing::warn!(error = %e.message, "could not record when a phone was last seen");
        }
    }
}

/// A phone let in: its connection number, its id and how to disconnect it.
type Admission = (u64, String, CancellationToken);

/// Something the wot that started a pairing should hear about.
enum PairingNews {
    Paired(Waiting, String),
    BadCode(SessionId),
}

/// Close a pairing in the chat it was started from.
fn resolve(daemon: &Daemon, w: &Waiting, outcome: &str, phone: Option<String>) {
    let event = SessionEvent::PairingResolved {
        id: w.id.clone(),
        outcome: outcome.into(),
        phone,
    };
    // The chat may have been deleted meanwhile.
    let result = daemon
        .journal()
        .store()
        .session_info(&w.session)
        .and_then(|_| daemon.journal().append(&w.session, &event, None));
    if let Err(e) = result {
        tracing::debug!(error = %e, "could not record how a pairing ended");
    }
}

/// Tell the wot, as a message in its chat (queued while it is busy).
fn tell(daemon: &Arc<Daemon>, session: &SessionId, text: String) {
    let key = format!("pairing-{}", wot_protocol::TurnId::new().0);
    if let Err(e) = daemon.send_message(session.clone(), text, key, TurnOptions::default()) {
        tracing::debug!(error = %e.message, "could not tell the wot about a pairing");
    }
}

fn announce(daemon: &Arc<Daemon>, news: PairingNews) {
    match news {
        PairingNews::Paired(w, phone) => {
            let text = format!(
                "[Phone pairing done: a phone calling itself \"{phone}\" is now paired with this \
                 computer and can use the wots.]"
            );
            resolve(daemon, &w, "paired", Some(phone));
            tell(daemon, &w.session, text);
        }
        PairingNews::BadCode(session) => tell(
            daemon,
            &session,
            "[Phone pairing failed: a phone tried a QR code that was already used, replaced or \
             expired. If the QR code in this chat is still showing, it can be scanned; otherwise \
             start a new pairing.]"
                .into(),
        ),
    }
}

/// Start a pairing in the wot's chat and watch for its code running out.
fn start_pairing(daemon: &Arc<Daemon>, session: &SessionId) -> Result<(), OpError> {
    let (request, replaced) = daemon.remote.request(session)?;
    if let Some(old) = replaced {
        resolve(daemon, &old, "cancelled", None);
    }
    let id = request.id.clone();
    daemon
        .journal()
        .append(session, &SessionEvent::PairingRequested { request }, None)
        .map_err(internal)?;
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let stop = daemon.shutdown_token();
        loop {
            match daemon.remote.expired(&id) {
                Ok(None) => return,
                Ok(Some(w)) => {
                    resolve(&daemon, &w, "expired", None);
                    let text = "[Phone pairing expired: nobody scanned the QR code in time. Offer \
                                a new one if the user still wants it.]";
                    return tell(&daemon, &w.session, text.into());
                }
                Err(until) => tokio::select! {
                    () = stop.cancelled() => return,
                    () = tokio::time::sleep_until(until.into()) => {}
                },
            }
        }
    });
    Ok(())
}

const CHECK_HEADER: &str = "x-wot-check";

async fn probe(url: &str, ask: &str) -> Result<(u16, String), String> {
    let url = url.replacen("ws", "http", 1);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut reply = client
        .get(url)
        .header(CHECK_HEADER, ask)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "it did not answer in time".to_owned()
            } else {
                "the connection failed".to_owned()
            }
        })?;
    let status = reply.status().as_u16();
    // Our answer is short; whatever else is there is not worth reading.
    let body = reply.chunk().await.ok().flatten().unwrap_or_default();
    let body = String::from_utf8_lossy(&body[..body.len().min(100)]).into_owned();
    Ok((status, body))
}

/// What an answer that is not ours means for a tunnel to `port`.
fn explain(status: u16, host: &str, port: u16) -> String {
    let why = match status {
        530 => "the tunnel is not running. Start cloudflared on this computer".into(),
        502..=504 => format!(
            "the tunnel runs but cannot reach this computer's port. It must forward to \
             http://localhost:{port}"
        ),
        404 => format!(
            "the tunnel has no rule for this address. Add one that forwards it to \
             http://localhost:{port}"
        ),
        300..=399 | 401 | 403 => {
            "something in front asks for a login or blocks it (Cloudflare Access or a firewall \
             rule). Turn that off for this address; phones have their own login"
                .into()
        }
        _ => format!(
            "something else answered (HTTP {status}). The address must forward to \
             http://localhost:{port}"
        ),
    };
    format!("{host} answered, but {why}.")
}

/// What the default wot's `remote` tool reaches the daemon through.
pub(crate) struct Handle {
    pub daemon: Weak<Daemon>,
    pub bot: String,
    pub session: SessionId,
}

impl Handle {
    /// Checked on every call: the default wot may have changed since the turn began.
    fn daemon(&self) -> Result<Arc<Daemon>, String> {
        let d = self.daemon.upgrade().ok_or("the daemon is stopping")?;
        if d.default_bot() != self.bot {
            return Err("only the default wot can manage phone access".into());
        }
        Ok(d)
    }
}

impl RemoteProvider for Handle {
    fn info(&self) -> Result<RemoteInfo, String> {
        self.daemon()?.remote.info().map_err(|e| e.message)
    }

    fn set(
        &self,
        enabled: bool,
        url: Option<String>,
        port: Option<u16>,
    ) -> BoxFuture<'_, Result<RemoteInfo, String>> {
        Box::pin(async move {
            let op = Op::SetRemote { enabled, url, port };
            handle(&self.daemon()?, op).await.map_err(|e| e.message)
        })
    }

    fn check(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move { self.daemon()?.remote.check().await })
    }

    fn pair(&self) -> Result<(), String> {
        start_pairing(&self.daemon()?, &self.session).map_err(|e| e.message)
    }

    fn revoke(&self, id: &str) -> Result<(), String> {
        self.daemon()?.remote.revoke(id).map_err(|e| e.message)
    }
}

/// Printable and short: the name comes from the phone and is shown in a terminal.
fn clean_name(raw: &str) -> String {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        "phone".into()
    } else {
        name
    }
}

/// `wot.example.com`, `https://...` and `wss://...` all become the WebSocket address.
fn normalize_url(raw: &str) -> Result<String, OpError> {
    let raw = raw.trim();
    let (scheme, rest) = match raw.split_once("://") {
        None => ("wss", raw),
        Some(("https" | "wss", rest)) => ("wss", rest),
        Some(("http" | "ws", rest)) => ("ws", rest),
        Some((other, _)) => return Err(bad(format!("cannot use a {other}:// address"))),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let odd = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '@' | '?' | '#' | '\\');
    if host.is_empty() || rest.len() > 200 || rest.contains(odd) {
        return Err(bad(format!(
            "{raw:?} is not an address like wss://wot.example.com"
        )));
    }
    let path = path.trim_end_matches('/');
    Ok(if path.is_empty() {
        format!("{scheme}://{host}{PATH}")
    } else {
        format!("{scheme}://{host}/{path}")
    })
}

pub(crate) async fn handle(daemon: &Arc<Daemon>, op: Op) -> Result<RemoteInfo, OpError> {
    let remote = &daemon.remote;
    match op {
        Op::SetRemote { enabled, url, port } => switch(daemon, enabled, url, port).await?,
        Op::RevokeDevice { id } => remote.revoke(&id)?,
        _ => {}
    }
    remote.info()
}

async fn switch(
    daemon: &Arc<Daemon>,
    enabled: bool,
    url: Option<String>,
    port: Option<u16>,
) -> Result<(), OpError> {
    let remote = &daemon.remote;
    let _one = remote.switching.lock().await;
    let url = url.as_deref().map(normalize_url).transpose()?;
    let wanted = {
        let _inner = remote.lock();
        let s = remote.load()?;
        if enabled && url.is_none() && s.url.is_none() {
            return Err(bad(
                "which address do phones use? e.g. wss://wot.example.com",
            ));
        }
        port.or(s.port).unwrap_or(DEFAULT_PORT)
    };
    // Open the new port before anything is saved or stopped, so a busy one changes nothing.
    let running = remote.lock().listener.as_ref().map(|(p, _)| *p);
    let fresh = if enabled && running != Some(wanted) {
        Some(bind(wanted).await.map_err(|e| {
            bad(format!(
                "cannot listen on port {wanted} ({e}); pick another"
            ))
        })?)
    } else {
        None
    };
    let cancelled = {
        let mut inner = remote.lock();
        let mut s = remote.load()?;
        let cancelled = s.waiting.take_if(|_| !enabled);
        s.enabled = enabled;
        s.url = url.or(s.url);
        s.port = port.or(s.port);
        if enabled && s.keys().is_none() {
            let k = KeyPair::generate().map_err(internal)?;
            s.keys = Some((
                wot_remote::encode_key(&k.private),
                wot_remote::encode_key(&k.public),
            ));
        }
        remote.save(&s)?;
        if (!enabled || fresh.is_some())
            && let Some((_, stop)) = inner.listener.take()
        {
            stop.cancel();
        }
        if !enabled {
            inner.code = None;
        }
        cancelled
    };
    if let Some(w) = cancelled {
        resolve(daemon, &w, "cancelled", None);
    }
    if let Some(listener) = fresh {
        serve(daemon, listener)?;
    }
    Ok(())
}

/// At startup: listen again if remote access was left on. A busy port is only a warning.
pub async fn start_saved(daemon: &Arc<Daemon>) {
    let remote = &daemon.remote;
    let _one = remote.switching.lock().await;
    let result = async {
        let mut s = remote.load()?;
        // Codes live in memory only, so a pairing cannot outlast a restart.
        if let Some(w) = s.waiting.take() {
            remote.save(&s)?;
            resolve(daemon, &w, "cancelled", None);
        }
        if s.enabled {
            let listener = bind(s.port.unwrap_or(DEFAULT_PORT))
                .await
                .map_err(internal)?;
            serve(daemon, listener)?;
        }
        Ok::<_, OpError>(())
    };
    if let Err(e) = result.await {
        tracing::warn!(error = %e.message, "remote access is not available");
    }
}

/// Loopback only: the tunnel runs on this machine.
async fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).await
}

fn serve(daemon: &Arc<Daemon>, listener: TcpListener) -> Result<(), OpError> {
    let port = listener.local_addr().map_err(internal)?.port();
    let stop = daemon.shutdown_token().child_token();
    let app = Router::new().route(PATH, get(upgrade)).with_state(Ctx {
        daemon: daemon.clone(),
        stop: stop.clone(),
        strangers: Arc::new(Semaphore::new(MAX_STRANGERS)),
    });
    daemon.remote.lock().listener = Some((port, stop.clone()));
    tracing::info!(port, "remote access ready");
    let listener = listener.tap_io(|s| {
        let _ = s.set_nodelay(true);
    });
    tokio::spawn(async move {
        let done = async move { stop.cancelled().await };
        if let Err(e) = axum::serve(listener, app)
            .with_graceful_shutdown(done)
            .await
        {
            tracing::warn!(error = %e, "remote access stopped");
        }
    });
    Ok(())
}

#[derive(Clone)]
struct Ctx {
    daemon: Arc<Daemon>,
    stop: CancellationToken,
    strangers: Arc<Semaphore>,
}

/// No `Origin`/`Host` checks: any page may open this socket, but without a paired key it gets
/// nothing out of it.
async fn upgrade(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if let Some(ask) = headers.get(CHECK_HEADER) {
        let answer = match &ctx.daemon.remote.lock().check {
            Some((a, answer)) if a.as_bytes() == ask.as_bytes() => answer.clone(),
            _ => return StatusCode::NOT_FOUND.into_response(),
        };
        return answer.into_response();
    }
    let ws = match ws {
        Ok(ws) => ws,
        Err(e) => return e.into_response(),
    };
    let Ok(permit) = ctx.strangers.clone().try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "busy").into_response();
    };
    ws.max_message_size(MAX_RECORD)
        .max_frame_size(MAX_RECORD)
        .on_upgrade(move |socket| connection(ctx, socket, permit))
}

async fn connection(ctx: Ctx, socket: WebSocket, permit: OwnedSemaphorePermit) {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let (mut sink, mut stream) = socket.split();
    let Ok(Some(Ok(Message::Binary(first)))) = timeout_at(deadline, stream.next()).await else {
        return;
    };
    let Some((mut admitted, answer, sealer, opener)) = greet(&ctx, &first) else {
        let refusal = Message::Close(Some(CloseFrame {
            code: CLOSE_NOT_PAIRED,
            reason: "not paired".into(),
        }));
        let _ = timeout(SEND_TIMEOUT, sink.send(refusal)).await;
        return;
    };
    let answer = Message::Binary(answer.into());
    if !matches!(timeout_at(deadline, sink.send(answer)).await, Ok(Ok(()))) {
        return;
    }
    admitted.unproven = Some((permit, deadline));

    let stop = admitted.stop.clone();
    let incoming = Incoming {
        stream,
        opener,
        admitted,
    };
    let frames = futures_util::stream::unfold(incoming, |mut i| async move {
        let frame = i.next().await?;
        Some((frame, i))
    });
    run_connection_with(
        ctx.daemon.clone(),
        Access::Phone,
        Box::pin(frames),
        move |out| write(sink, sealer, out, stop),
    )
    .await;
}

/// Check who is calling. `None` (unreadable, or not paired) is refused without saying which.
fn greet(ctx: &Ctx, first: &[u8]) -> Option<(Admitted, Vec<u8>, Sealer, Opener)> {
    let remote = &ctx.daemon.remote;
    let keys = remote.load().ok()?.keys()?;
    let responder = Responder::read(&keys, first).ok()?;
    let (admitted, news) = remote
        .admit(&responder.device, &responder.hello, &ctx.stop)
        .inspect_err(|e| tracing::warn!(error = %e.message, "could not let a phone in"))
        .ok()?;
    if let Some(news) = news {
        announce(&ctx.daemon, news);
    }
    let (conn, device, stop) = admitted?;
    let admitted = Admitted {
        daemon: ctx.daemon.clone(),
        conn,
        device,
        stop,
        unproven: None,
    };
    let (answer, sealer, opener) = responder.accept().ok()?;
    Some((admitted, answer, sealer, opener))
}

/// A connection counted as live until dropped.
struct Admitted {
    daemon: Arc<Daemon>,
    conn: u64,
    device: String,
    stop: CancellationToken,
    /// Set until the first record opens. The first handshake message alone could be a recording,
    /// so until then the peer stays among the limited strangers and on their deadline.
    unproven: Option<(OwnedSemaphorePermit, Instant)>,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        self.stop.cancel();
        self.daemon.remote.leave(self.conn);
    }
}

struct Incoming {
    stream: SplitStream<WebSocket>,
    opener: Opener,
    admitted: Admitted,
}

impl Incoming {
    /// The next JSON message; `None` when the phone is gone, silent too long or revoked.
    async fn next(&mut self) -> Option<Result<String, FrameError>> {
        loop {
            let until = match &self.admitted.unproven {
                Some((_, deadline)) => *deadline,
                None => Instant::now() + SILENCE_LIMIT,
            };
            let message = tokio::select! {
                biased;
                () = self.admitted.stop.cancelled() => return None,
                m = timeout_at(until, self.stream.next()) => m.ok()??.ok()?,
            };
            let record: Bytes = match message {
                Message::Binary(b) => b,
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Text(_) | Message::Close(_) => return None,
            };
            let opened = match self.opener.open(&record, MAX_FRAME_BYTES) {
                Ok(m) => m,
                Err(wot_remote::RemoteError::TooLarge) => return Some(Err(FrameError::TooLarge)),
                Err(_) => return None,
            };
            if self.admitted.unproven.take().is_some() {
                self.admitted.daemon.remote.seen(&self.admitted.device);
            }
            if let Some(message) = opened {
                return Some(String::from_utf8(message).map_err(|_| FrameError::Closed));
            }
        }
    }
}

async fn write(
    mut sink: SplitSink<WebSocket, Message>,
    mut sealer: Sealer,
    mut out: tokio::sync::mpsc::Receiver<wot_protocol::ServerMessage>,
    stop: CancellationToken,
) {
    let mut ping = tokio::time::interval_at(Instant::now() + PING_EVERY, PING_EVERY);
    'connected: loop {
        let message = tokio::select! {
            () = stop.cancelled() => break,
            _ = ping.tick() => None,
            m = out.recv() => match m {
                Some(m) => Some(m),
                None => break,
            },
        };
        let Some(message) = message else {
            let sent = timeout(SEND_TIMEOUT, sink.send(Message::Ping(Bytes::new()))).await;
            if !matches!(sent, Ok(Ok(()))) {
                break;
            }
            continue;
        };
        let Ok(json) = serde_json::to_vec(&message) else {
            continue;
        };
        for record in sealer.seal(&json) {
            let Ok(record) = record else {
                break 'connected;
            };
            // Also stops a phone revoked in the middle of a large snapshot.
            let sent = tokio::select! {
                () = stop.cancelled() => break 'connected,
                s = timeout(SEND_TIMEOUT, sink.send(Message::Binary(record.into()))) => s,
            };
            if !matches!(sent, Ok(Ok(()))) {
                break 'connected;
            }
        }
    }
    let _ = timeout(Duration::from_secs(1), sink.close()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_normalized_or_refused() {
        for (raw, want) in [
            ("wot.example.com", "wss://wot.example.com/remote"),
            ("https://wot.example.com/", "wss://wot.example.com/remote"),
            ("wss://example.com/my/wot", "wss://example.com/my/wot"),
            ("ws://127.0.0.1:6769", "ws://127.0.0.1:6769/remote"),
        ] {
            assert_eq!(normalize_url(raw).unwrap(), want);
        }
        for raw in ["", "wss://", "ftp://x", "wss://a b", "wss://u@h", "h?x=1"] {
            assert!(normalize_url(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn phone_names_are_safe_to_print() {
        assert_eq!(clean_name(" Pixel\u{1b}[31m\n 9 "), "Pixel[31m 9");
        assert_eq!(clean_name("\n\t"), "phone");
        assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME);
    }

    #[test]
    fn a_pairing_expires_once_and_only_when_its_code_does() {
        let dir = std::env::temp_dir().join(format!("wrx-{}", wot_protocol::TurnId::new().0));
        let remote = Remote::new(dir.join("remote.json"));
        let k = KeyPair::generate().unwrap();
        remote
            .save(&Saved {
                url: Some("wss://x/remote".into()),
                keys: Some((
                    wot_remote::encode_key(&k.private),
                    wot_remote::encode_key(&k.public),
                )),
                ..Saved::default()
            })
            .unwrap();
        remote.lock().listener = Some((1, CancellationToken::new()));
        let session = SessionId("s".into());
        let (first, _) = remote.request(&session).unwrap();
        let (second, replaced) = remote.request(&session).unwrap();
        assert_eq!(replaced.unwrap().id, first.id);
        assert!(matches!(remote.expired(&first.id), Ok(None)));
        assert!(remote.expired(&second.id).is_err());
        remote.lock().code.as_mut().unwrap().1 = std::time::Instant::now();
        assert!(remote.link(Some(&second.id)).is_err());
        assert_eq!(
            remote.expired(&second.id).ok().flatten().unwrap().id,
            second.id
        );
        assert!(matches!(remote.expired(&second.id), Ok(None)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tunnel_errors_say_what_to_do() {
        assert!(explain(530, "h", 6769).contains("Start cloudflared"));
        assert!(explain(502, "h", 6769).contains("http://localhost:6769"));
        assert!(explain(302, "h", 6769).contains("login"));
    }
}
