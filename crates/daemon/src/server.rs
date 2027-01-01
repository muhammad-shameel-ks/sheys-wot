//! Accepts connections and speaks the newline-delimited JSON protocol.
//!
//! Handshake: server `Hello` -> client `Op::Hello` -> `Ack`. After that a client can
//! subscribe to sessions and gets `Snapshot` then `Delta`s (or a `since_seq` replay).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use std::future::Future;

use futures_util::{Stream, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};
use tokio_util::sync::CancellationToken;
use wot_core::journal::{Committed, Journal};
use wot_protocol::{
    CAP_CHAT_META, CAP_SESSION_TITLE, CAP_WORK, ClientMessage, ErrorCode, Op, PROTOCOL_VERSION,
    ReqId, ServerMessage, SessionEvent, SessionId,
};

use crate::daemon::{Daemon, Reply};

pub(crate) const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
const OUTBOX: usize = 256;

pub async fn serve(mut listener: crate::socket::Listener, daemon: Arc<Daemon>) {
    let shutdown = daemon.shutdown_token();
    let token: Option<Arc<str>> = listener.token().map(Arc::from);
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok(stream) => { tokio::spawn(handle_connection(daemon.clone(), stream, token.clone())); }
                Err(e) => {
                    tracing::warn!(error = %e, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            },
        }
    }
}

/// Why a transport stopped delivering frames.
#[derive(Debug)]
pub enum FrameError {
    TooLarge,
    Closed,
}

/// A local client (Unix socket or named pipe): newline-delimited JSON.
pub async fn handle_connection<T>(daemon: Arc<Daemon>, stream: T, token: Option<Arc<str>>)
where
    T: AsyncRead + AsyncWrite + Send + 'static,
{
    let (rd, mut wr) = tokio::io::split(stream);
    let frames = FramedRead::new(rd, LinesCodec::new_with_max_length(MAX_FRAME_BYTES)).map(|r| {
        r.map_err(|e| match e {
            LinesCodecError::MaxLineLengthExceeded => FrameError::TooLarge,
            LinesCodecError::Io(_) => FrameError::Closed,
        })
    });
    let access = token.map_or(Access::Local, Access::Token);
    run_connection_with(daemon, access, frames, move |mut out_rx| async move {
        while let Some(msg) = out_rx.recv().await {
            let Ok(mut line) = serde_json::to_string(&msg) else {
                continue;
            };
            line.push('\n');
            if wr.write_all(line.as_bytes()).await.is_err() || wr.flush().await.is_err() {
                break;
            }
        }
    })
    .await;
}

/// Speak the protocol over any transport: `frames` yields one JSON message per item and
/// `writer` drains the outgoing queue to the peer.
pub async fn run_connection<S, W, F>(daemon: Arc<Daemon>, frames: S, writer: W)
where
    S: Stream<Item = Result<String, FrameError>> + Unpin,
    W: FnOnce(mpsc::Receiver<ServerMessage>) -> F,
    F: Future<Output = ()> + Send + 'static,
{
    run_connection_with(daemon, Access::Local, frames, writer).await;
}

/// Who is on the other end of a connection, and so what it may do.
pub enum Access {
    /// A local client, let in by the operating system (socket mode, loopback page).
    Local,
    /// A local client that must show this token in its `Hello` (Windows).
    Token(Arc<str>),
    /// A paired phone, already authenticated by its key: see [`allowed_remotely`].
    Phone,
}

/// Whether a message op names files to attach.
fn has_attachments(op: &Op) -> bool {
    matches!(op, Op::StartChat { attachments, .. } | Op::SendMessage { attachments, .. } if !attachments.is_empty())
}

/// Whether a paired phone may send `op`. Things that could lock the owner out, destroy data for
/// good or run code with no approval card stay on the computer. No wildcard on purpose: a new op
/// does not compile until someone decides. This is not a sandbox: a phone can chat with wots and
/// answer their approval cards, which is as powerful as the commands it approves.
fn allowed_remotely(op: &Op) -> bool {
    match op {
        Op::Hello { .. }
        | Op::ListBots
        | Op::ListModels
        | Op::ListProviders { .. }
        | Op::GetGoUsage
        | Op::GetGreetings
        | Op::CreateBot { .. }
        | Op::UpdateBot { .. }
        | Op::SetBotAppearance { .. }
        | Op::SetBotName { .. }
        | Op::GetGlobalPrompt
        | Op::SetGlobalPrompt { .. }
        | Op::ListSessions
        | Op::SetDefaultBot { .. }
        | Op::DeleteChat { .. }
        | Op::SetChatPinned { .. }
        | Op::SetChatUnread { .. }
        | Op::RenameChat { .. }
        | Op::ListMemory { .. }
        | Op::ForgetMemory { .. }
        | Op::SetMemoryBlock { .. }
        | Op::ListSkills { .. }
        | Op::RevertSkillChange { .. }
        | Op::MoveSkill { .. }
        | Op::MoveMemory { .. }
        | Op::PinSkill { .. }
        | Op::TidySkills { .. }
        | Op::DeleteSkill { .. }
        | Op::Compact { .. }
        | Op::Dream { .. }
        | Op::CreateSession { .. }
        | Op::Subscribe { .. }
        | Op::Unsubscribe { .. }
        | Op::SendQueuedNow { .. }
        | Op::RemoveQueued { .. }
        | Op::ListSecrets { .. }
        | Op::ListMcp { .. }
        | Op::ListJobs { .. }
        | Op::SetJob { .. }
        | Op::DeleteJob { .. }
        | Op::RunJob { .. }
        | Op::ListRuns { .. }
        | Op::CancelRun { .. }
        | Op::Approve { .. }
        | Op::Cancel { .. }
        | Op::Resume { .. }
        | Op::Undo { .. }
        | Op::EditMessage { .. }
        // Following and answering a coding agent is like answering an approval card.
        | Op::ListWork
        | Op::AnswerQuestion { .. }
        | Op::GetContextUsage { .. } => true,
        // A phone cannot name paths on this computer: attachments would let it copy any file the
        // daemon can read into a workspace the wot (and so the phone) can then read. It can still
        // chat with text.
        Op::StartChat { attachments, .. } | Op::SendMessage { attachments, .. } => {
            attachments.is_empty()
        }
        // Declining is fine; handing over a value is not.
        Op::SubmitSecret { value, .. } => value.is_none(),
        // A script runs unattended as the user, with no card.
        Op::CreateJob { kind, .. } => kind == "agent",
        Op::CheckApiKey { .. }
        | Op::DeleteBot { .. }
        | Op::SetSecret { .. }
        | Op::DeleteSecret { .. }
        | Op::SetMcp { .. }
        | Op::RemoveMcp { .. }
        | Op::SetMcpEnabled { .. }
        | Op::McpAuth { .. }
        | Op::McpAuthCallback { .. }
        | Op::McpSignOut { .. }
        | Op::RefreshMcp { .. }
        | Op::GetRemote
        | Op::SetRemote { .. }
        | Op::CheckRemote
        | Op::PairDevice { .. }
        | Op::RevokeDevice { .. }
        | Op::WipeAllData => false,
        // Starting agents and shells runs code on this computer; folders and diffs stay on it.
        Op::AddProject { .. }
        | Op::RemoveProject { .. }
        | Op::ListBranches { .. }
        | Op::StartWork { .. }
        | Op::RenameWorkspace { .. }
        | Op::ArchiveWorkspace { .. }
        | Op::ArchiveWorkAgent { .. }
        | Op::GetWorkChanges { .. }
        | Op::ListFiles { .. }
        | Op::ReadFile { .. }
        | Op::ListMedia { .. }
        | Op::OpenTerminal { .. }
        | Op::WatchTerminal { .. }
        | Op::UnwatchTerminal { .. }
        | Op::TerminalInput { .. }
        | Op::ResizeTerminal { .. }
        | Op::ScrollTerminal { .. }
        | Op::CloseTerminal { .. }
        | Op::WorkTool { .. } => false,
    }
}

/// [`run_connection`] for a peer that is not simply trusted because it is local.
pub async fn run_connection_with<S, W, F>(daemon: Arc<Daemon>, access: Access, frames: S, writer: W)
where
    S: Stream<Item = Result<String, FrameError>> + Unpin,
    W: FnOnce(mpsc::Receiver<ServerMessage>) -> F,
    F: Future<Output = ()> + Send + 'static,
{
    let (out, out_rx) = mpsc::channel::<ServerMessage>(OUTBOX);
    let writer = tokio::spawn(writer(out_rx));

    let mut conn = Conn {
        daemon,
        out,
        subs: HashMap::new(),
        greeted: false,
        access,
        title_push: None,
        work_push: None,
        work: crate::work::Conn::default(),
        agent: None,
        gone: CancellationToken::new(),
    };
    conn.run(frames).await;
    conn.gone.cancel();

    for handle in [conn.title_push.take(), conn.work_push.take()]
        .into_iter()
        .flatten()
    {
        handle.abort();
    }
    for (_, handle) in conn.subs.drain() {
        handle.abort();
    }
    drop(conn);
    // Let queued messages flush, but never hang on a dead peer.
    let _ = tokio::time::timeout(Duration::from_secs(1), writer).await;
}

struct Conn {
    daemon: Arc<Daemon>,
    out: mpsc::Sender<ServerMessage>,
    subs: HashMap<SessionId, JoinHandle<()>>,
    greeted: bool,
    access: Access,
    /// Forwards opt-in title pushes into `out`; aborted when the connection ends.
    title_push: Option<JoinHandle<()>>,
    /// The same for `WorkChanged`.
    work_push: Option<JoinHandle<()>>,
    work: crate::work::Conn,
    /// Set when `Hello` carried a coding agent's token: this connection is that agent and may
    /// only call its tools.
    agent: Option<Arc<str>>,
    /// Cancelled when the connection ends.
    gone: CancellationToken,
}

impl Conn {
    /// `false` once the peer is gone.
    async fn send(&self, msg: ServerMessage) -> bool {
        self.out.send(msg).await.is_ok()
    }

    async fn error(
        &self,
        req_id: Option<ReqId>,
        code: ErrorCode,
        message: impl Into<String>,
    ) -> bool {
        self.send(ServerMessage::Error {
            req_id,
            code,
            message: message.into(),
        })
        .await
    }

    async fn run<S>(&mut self, mut frames: S)
    where
        S: Stream<Item = Result<String, FrameError>> + Unpin,
    {
        let hello = ServerMessage::Hello {
            protocol_version: PROTOCOL_VERSION,
            server_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        if !self.send(hello).await {
            return;
        }
        let shutdown = self.daemon.shutdown_token();
        loop {
            let frame = tokio::select! {
                _ = shutdown.cancelled() => return,
                f = frames.next() => f,
            };
            let line = match frame {
                None | Some(Err(FrameError::Closed)) => return,
                Some(Err(FrameError::TooLarge)) => {
                    self.error(None, ErrorCode::BadRequest, "message too large")
                        .await;
                    return;
                }
                Some(Ok(line)) => line,
            };
            let msg: ClientMessage = match serde_json::from_str(&line) {
                Ok(m) => m,
                Err(e) => {
                    if !self
                        .error(None, ErrorCode::BadRequest, format!("invalid message: {e}"))
                        .await
                    {
                        return;
                    }
                    continue;
                }
            };
            if !self.dispatch(msg).await {
                return;
            }
        }
    }

    /// `false` closes the connection.
    async fn dispatch(&mut self, msg: ClientMessage) -> bool {
        let ClientMessage { req_id, op } = msg;

        if !self.greeted {
            // A token that is not this endpoint's own names a coding agent. Phones never do:
            // their key is their login.
            if let Op::Hello {
                token: Some(token),
                protocol_version: PROTOCOL_VERSION,
                ..
            } = &op
                && match &self.access {
                    Access::Local => true,
                    Access::Token(own) => token.as_bytes() != own.as_bytes(),
                    Access::Phone => false,
                }
            {
                if crate::work::calls::caller(&self.daemon, token).is_none() {
                    self.error(Some(req_id), ErrorCode::Unauthorized, "unknown token")
                        .await;
                    return false;
                }
                self.greeted = true;
                self.agent = Some(token.as_str().into());
                return self.send(ServerMessage::Ack { req_id }).await;
            }
            return match op {
                Op::Hello { ref token, .. }
                    if matches!(&self.access, Access::Token(want)
                        if token.as_deref().map(str::as_bytes) != Some(want.as_bytes())) =>
                {
                    self.error(
                        Some(req_id),
                        ErrorCode::Unauthorized,
                        "bad or missing token",
                    )
                    .await;
                    false
                }
                Op::Hello {
                    protocol_version,
                    capabilities,
                    ..
                } if protocol_version == PROTOCOL_VERSION => {
                    self.greeted = true;
                    let wants_meta = capabilities.iter().any(|c| c == CAP_CHAT_META);
                    let wants_title =
                        !wants_meta && capabilities.iter().any(|c| c == CAP_SESSION_TITLE);
                    if wants_meta || wants_title {
                        let mut rx = self.daemon.subscribe_meta();
                        let out = self.out.clone();
                        let shutdown = self.daemon.shutdown_token();
                        self.title_push = Some(tokio::spawn(async move {
                            loop {
                                tokio::select! {
                                    _ = shutdown.cancelled() => return,
                                    update = rx.recv() => match update {
                                        Ok(u) => {
                                            let msg = if wants_meta {
                                                ServerMessage::SessionMeta {
                                                    session: u.session,
                                                    title: u.title,
                                                    title_source: u.title_source,
                                                    pinned: u.pinned,
                                                    unread: u.unread,
                                                }
                                            } else if u.title_changed {
                                                ServerMessage::SessionTitle {
                                                    session: u.session,
                                                    title: u.title,
                                                    title_source: u.title_source,
                                                }
                                            } else {
                                                continue;
                                            };
                                            if out.send(msg).await.is_err() {
                                                return;
                                            }
                                        }
                                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                        Err(broadcast::error::RecvError::Closed) => return,
                                    },
                                }
                            }
                        }));
                    }
                    if capabilities.iter().any(|c| c == CAP_WORK) {
                        let mut rx = self.daemon.subscribe_work();
                        let out = self.out.clone();
                        let shutdown = self.daemon.shutdown_token();
                        self.work_push = Some(tokio::spawn(async move {
                            loop {
                                tokio::select! {
                                    _ = shutdown.cancelled() => return,
                                    changed = rx.recv() => {
                                        if matches!(changed, Err(broadcast::error::RecvError::Closed))
                                            || out.send(ServerMessage::WorkChanged).await.is_err()
                                        {
                                            return;
                                        }
                                    }
                                }
                            }
                        }));
                    }
                    self.send(ServerMessage::Ack { req_id }).await
                }
                Op::Hello {
                    protocol_version, ..
                } => {
                    self.error(
                        Some(req_id),
                        ErrorCode::ProtocolMismatch,
                        format!("daemon speaks protocol v{PROTOCOL_VERSION}, client sent v{protocol_version}"),
                    )
                    .await;
                    false
                }
                _ => {
                    self.error(Some(req_id), ErrorCode::Unauthorized, "send hello first")
                        .await;
                    false
                }
            };
        }

        if let Some(token) = &self.agent {
            let Op::WorkTool { name, args } = op else {
                return self
                    .error(
                        Some(req_id),
                        ErrorCode::Unauthorized,
                        "a coding agent's connection can only call its tools",
                    )
                    .await;
            };
            // A call may wait for the user: never in this loop.
            let (daemon, token) = (self.daemon.clone(), token.clone());
            let (out, gone) = (self.out.clone(), self.gone.clone());
            tokio::spawn(async move {
                let result = crate::work::calls::handle(&daemon, &token, &name, args, gone).await;
                let (ok, output) = match result {
                    Ok(output) => (true, output),
                    Err(output) => (false, output),
                };
                let reply = ServerMessage::WorkTool { req_id, ok, output };
                let _ = out.send(reply).await;
            });
            return true;
        }

        if matches!(self.access, Access::Phone) && !allowed_remotely(&op) {
            return self
                .error(
                    Some(req_id),
                    ErrorCode::Unauthorized,
                    "a paired phone cannot do this; do it on the computer",
                )
                .await;
        }

        match op {
            Op::Hello { .. } => self.send(ServerMessage::Ack { req_id }).await,
            Op::WorkTool { .. } => {
                self.error(
                    Some(req_id),
                    ErrorCode::Unauthorized,
                    "only a coding agent can call this",
                )
                .await
            }
            op if crate::work::owns(&op) => {
                match crate::work::handle(&self.daemon, &mut self.work, &self.out, req_id, op).await
                {
                    Some(reply) => self.send(reply).await,
                    None => true,
                }
            }
            op @ (Op::GetRemote | Op::SetRemote { .. } | Op::RevokeDevice { .. }) => {
                match crate::remote::handle(&self.daemon, op).await {
                    Ok(remote) => self.send(ServerMessage::Remote { req_id, remote }).await,
                    Err(e) => self.error(Some(req_id), e.code, e.message).await,
                }
            }
            Op::CheckRemote => {
                let (ok, message) = match self.daemon.remote.check().await {
                    Ok(m) => (true, m),
                    Err(m) => (false, m),
                };
                self.send(ServerMessage::RemoteCheck {
                    req_id,
                    ok,
                    message,
                })
                .await
            }
            Op::PairDevice { request } => match self.daemon.remote.link(request.as_deref()) {
                Ok((link, expires_at_ms)) => {
                    self.send(ServerMessage::Pairing {
                        req_id,
                        link,
                        expires_at_ms,
                    })
                    .await
                }
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::Subscribe { session, since_seq } => {
                self.subscribe(req_id, session, since_seq).await
            }
            Op::ListModels => {
                let models = self.daemon.list_model_infos().await;
                self.send(ServerMessage::Models { req_id, models }).await
            }
            Op::ListProviders { refresh } => {
                let providers = self.daemon.list_providers(refresh).await;
                self.send(ServerMessage::Providers { req_id, providers })
                    .await
            }
            Op::GetGoUsage => {
                let usage = self.daemon.go_usage().await;
                self.send(ServerMessage::GoUsage {
                    req_id,
                    windows: usage.windows,
                    fetched_at_ms: usage.fetched_at_ms,
                    error: usage.error,
                    message: usage.message,
                })
                .await
            }
            Op::GetGreetings => {
                let made = self.daemon.greetings();
                self.send(ServerMessage::Greetings {
                    req_id,
                    name: made.name,
                    lines: made.lines,
                })
                .await
            }
            Op::CheckApiKey { key } => {
                let (ok, status, message, models) = self.daemon.check_api_key(&key).await;
                self.send(ServerMessage::ApiKeyCheck {
                    req_id,
                    ok,
                    status,
                    message,
                    models,
                })
                .await
            }
            Op::Dream { bot } => match self.daemon.dream(&bot).await {
                Ok(report) => self.send(ServerMessage::Dreamed { req_id, report }).await,
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::ListMemory { bot, query } => {
                match self.daemon.list_memory(&bot, query.as_deref()).await {
                    Ok(Reply::Memory {
                        blocks,
                        facts,
                        history,
                        stats,
                    }) => {
                        self.send(ServerMessage::Memory {
                            req_id,
                            blocks,
                            facts,
                            history,
                            stats,
                        })
                        .await
                    }
                    Ok(_) => true,
                    Err(e) => self.error(Some(req_id), e.code, e.message).await,
                }
            }
            op @ (Op::ListMcp { .. }
            | Op::SetMcp { .. }
            | Op::RemoveMcp { .. }
            | Op::SetMcpEnabled { .. }
            | Op::McpSignOut { .. }
            | Op::RefreshMcp { .. }) => match self.daemon.mcp_op(op).await {
                Ok(servers) => self.send(ServerMessage::Mcp { req_id, servers }).await,
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::McpAuth { bot, name } => match self.daemon.mcp_auth(&bot, &name).await {
                Ok(url) => self.send(ServerMessage::McpAuth { req_id, url }).await,
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::McpAuthCallback { url } => match self.daemon.mcp_auth_callback(&url).await {
                Ok(_) => self.send(ServerMessage::Ack { req_id }).await,
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::Compact { session, focus } => match self.daemon.compact(session, focus).await {
                Ok(()) => self.send(ServerMessage::Ack { req_id }).await,
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
            Op::Unsubscribe { session } => {
                if let Some(handle) = self.subs.remove(&session) {
                    handle.abort();
                }
                self.send(ServerMessage::Ack { req_id }).await
            }
            op @ (Op::StartChat { .. } | Op::SendMessage { .. }) if has_attachments(&op) => {
                match self.daemon.send_with_attachments(op).await {
                    Ok(Reply::SessionCreated(session)) => {
                        self.send(ServerMessage::SessionCreated { req_id, session })
                            .await
                    }
                    Ok(_) => self.send(ServerMessage::Ack { req_id }).await,
                    Err(e) => self.error(Some(req_id), e.code, e.message).await,
                }
            }
            other => match self.daemon.handle(other) {
                Ok(Reply::Ack) => self.send(ServerMessage::Ack { req_id }).await,
                Ok(Reply::SessionCreated(session)) => {
                    self.send(ServerMessage::SessionCreated { req_id, session })
                        .await
                }
                Ok(Reply::Jobs(jobs)) => self.send(ServerMessage::Jobs { req_id, jobs }).await,
                Ok(Reply::Runs(runs)) => self.send(ServerMessage::Runs { req_id, runs }).await,
                Ok(Reply::Secrets(secrets)) => {
                    self.send(ServerMessage::Secrets { req_id, secrets }).await
                }
                Ok(Reply::Bots(bots)) => self.send(ServerMessage::Bots { req_id, bots }).await,
                Ok(Reply::GlobalPrompt(prompt)) => {
                    self.send(ServerMessage::GlobalPrompt { req_id, prompt })
                        .await
                }
                Ok(Reply::Tidied {
                    stale,
                    archived,
                    reverted,
                }) => {
                    self.send(ServerMessage::Tidied {
                        req_id,
                        stale,
                        archived,
                        reverted,
                    })
                    .await
                }
                Ok(Reply::Skills { skills, changes }) => {
                    self.send(ServerMessage::Skills {
                        req_id,
                        skills,
                        changes,
                    })
                    .await
                }
                Ok(Reply::Memory {
                    blocks,
                    facts,
                    history,
                    stats,
                }) => {
                    self.send(ServerMessage::Memory {
                        req_id,
                        blocks,
                        facts,
                        history,
                        stats,
                    })
                    .await
                }
                Ok(Reply::Sessions(sessions)) => {
                    self.send(ServerMessage::Sessions { req_id, sessions })
                        .await
                }
                Err(e) => self.error(Some(req_id), e.code, e.message).await,
            },
        }
    }

    async fn subscribe(
        &mut self,
        req_id: ReqId,
        session: SessionId,
        since_seq: Option<u64>,
    ) -> bool {
        let journal = self.daemon.journal().clone();
        if let Err(e) = journal.store().session_info(&session) {
            let e: crate::daemon::OpError = e.into();
            return self.error(Some(req_id), e.code, e.message).await;
        }

        // Subscribe to the live stream *before* reading the log so nothing falls in the gap;
        // duplicates are dropped below by sequence number.
        let live = journal.subscribe();

        let last_seq = match journal.store().last_seq(&session) {
            Ok(n) => n,
            Err(e) => {
                return self
                    .error(Some(req_id), ErrorCode::Internal, e.to_string())
                    .await;
            }
        };
        if since_seq.is_some_and(|n| n > last_seq) {
            return self
                .error(
                    Some(req_id),
                    ErrorCode::BadRequest,
                    "since_seq is ahead of the log; subscribe without it to get a snapshot",
                )
                .await;
        }
        if !self.send(ServerMessage::Ack { req_id }).await {
            return false;
        }

        let mut sent = match since_seq {
            None => {
                // Loading + folding the whole log (and enriching usage from
                // it) is blocking CPU/IO work; keep it off the async runtime.
                // The live subscription above is already registered, so
                // nothing falls in the gap while this runs.
                let daemon = self.daemon.clone();
                let session_in = session.clone();
                let loaded = tokio::task::spawn_blocking(move || {
                    // Cached by (session, seq) in the daemon: a repeat
                    // subscribe at the same seq folds and parses nothing.
                    daemon.subscribe_snapshot(&session_in)
                })
                .await;
                match loaded {
                    Ok(Ok((snapshot, seq))) => {
                        if !self
                            .send(ServerMessage::Snapshot {
                                session: snapshot,
                                seq,
                            })
                            .await
                        {
                            return false;
                        }
                        seq
                    }
                    Ok(Err(e)) => return self.error(None, ErrorCode::Internal, e).await,
                    Err(e) => {
                        return self
                            .error(None, ErrorCode::Internal, format!("snapshot failed: {e}"))
                            .await;
                    }
                }
            }
            Some(n) => n,
        };
        if since_seq.is_some() {
            match replay(&journal, &session, sent, &self.out).await {
                Ok(seq) => sent = seq,
                Err(()) => return false,
            }
        }

        let handle = tokio::spawn(forward(
            live,
            journal,
            session.clone(),
            sent,
            self.out.clone(),
        ));
        if let Some(old) = self.subs.insert(session, handle) {
            old.abort();
        }
        true
    }
}

/// Prepare an event for clients: snap-compaction frames are megabytes of
/// base64 PNG the chat folds never render (the web UI keeps only a page
/// count, the desktop likewise), and `archive` is model-replay material.
/// Empty each frame in place so the count — and therefore the "N pages"
/// text clients show — is preserved, and clear the archive; every other
/// field (method, tokens, summary) is untouched. The stored log keeps
/// the full payload for history rebuilds; this only shapes the copy a
/// client receives. Snapshots need no stripping: they carry folded
/// messages/notices, never raw events.
fn strip_compaction_payloads(event: &mut SessionEvent) {
    if let SessionEvent::Compacted {
        frames, archive, ..
    } = event
    {
        for frame in frames.iter_mut() {
            frame.clear();
        }
        archive.clear();
    }
}

/// Send every logged event after `after`; returns the last sequence sent.
async fn replay(
    journal: &Journal,
    session: &SessionId,
    after: u64,
    out: &mpsc::Sender<ServerMessage>,
) -> Result<u64, ()> {
    let events = journal
        .store()
        .events_since(session, after)
        .map_err(|_| ())?;
    let mut last = after;
    for (seq, mut event) in events {
        strip_compaction_payloads(&mut event);
        let msg = ServerMessage::Delta {
            seq,
            session: session.clone(),
            event,
        };
        out.send(msg).await.map_err(|_| ())?;
        last = seq;
    }
    Ok(last)
}

/// Relay live events for one session. Falls back to re-reading the log when the
/// broadcast lags or skips, so a slow client never silently loses events.
async fn forward(
    mut live: broadcast::Receiver<Committed>,
    journal: Arc<Journal>,
    session: SessionId,
    mut last: u64,
    out: mpsc::Sender<ServerMessage>,
) {
    loop {
        match live.recv().await {
            Ok(c) if c.session != session || c.seq <= last => {}
            Ok(c) if c.seq == last + 1 => {
                let mut event = c.event;
                strip_compaction_payloads(&mut event);
                let msg = ServerMessage::Delta {
                    seq: c.seq,
                    session: c.session,
                    event,
                };
                if out.send(msg).await.is_err() {
                    return;
                }
                last = c.seq;
            }
            // A gap, or the receiver lagged: catch up from the durable log.
            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                match replay(&journal, &session, last, &out).await {
                    Ok(seq) => last = seq,
                    Err(()) => return,
                }
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wot_protocol::{CompactMethod, TurnId};

    fn compacted(frames: Vec<String>) -> SessionEvent {
        SessionEvent::Compacted {
            method: CompactMethod::Snap,
            summary: "reading guide".into(),
            first_kept_seq: 7,
            tokens_before: 90_000,
            tokens_after: 20_000,
            files_read: vec!["a.rs".into()],
            files_modified: vec![],
            frames,
            archive: "full archive text".repeat(1_000),
            saved_memories: 3,
            focus: Some("keep the plan".into()),
            manual: true,
        }
    }

    #[test]
    fn client_projection_strips_snap_payloads_but_keeps_the_count() {
        let mut event = compacted(vec!["A".repeat(200_000), "B".repeat(100_000)]);
        let before = serde_json::to_string(&event).unwrap();
        strip_compaction_payloads(&mut event);
        let after = serde_json::to_string(&event).unwrap();
        assert!(
            after.len() * 20 < before.len(),
            "stripped payload should be a fraction of the original ({} -> {})",
            before.len(),
            after.len()
        );
        match &event {
            SessionEvent::Compacted {
                method,
                summary,
                tokens_before,
                tokens_after,
                frames,
                archive,
                ..
            } => {
                assert_eq!(*method, CompactMethod::Snap);
                assert_eq!(summary, "reading guide");
                assert_eq!((*tokens_before, *tokens_after), (90_000, 20_000));
                assert_eq!(frames.len(), 2, "page count survives for clients");
                assert!(frames.iter().all(|f| f.is_empty()));
                assert!(archive.is_empty());
            }
            other => panic!("expected compacted, got {other:?}"),
        }

        // Non-compaction events pass through untouched.
        let plain = SessionEvent::AssistantTextDelta {
            turn: TurnId::new(),
            text: "hello".into(),
        };
        let mut copy = plain.clone();
        strip_compaction_payloads(&mut copy);
        assert_eq!(copy, plain);
    }
}
