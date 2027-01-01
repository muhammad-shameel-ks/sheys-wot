//! Reusable client for the `wotd` socket protocol (newline-delimited JSON).
//!
//! `Client` does the handshake, correlates requests with their replies by `req_id`,
//! and hands everything else (snapshots, deltas) to [`Client::recv`] in arrival order.

use std::collections::VecDeque;
use std::io;
use std::path::Path;

use futures_util::StreamExt;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};
use wot_protocol::{ClientMessage, ErrorCode, Op, PROTOCOL_VERSION, ReqId, ServerMessage};

/// Frames larger than this are treated as a protocol error.
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("bad message from the daemon: {0}")]
    Json(#[from] serde_json::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("the daemon closed the connection")]
    Closed,
    /// The daemon answered a request with an `Error`.
    #[error("{message}")]
    Server { code: ErrorCode, message: String },
}

pub type Result<T> = std::result::Result<T, ClientError>;

/// The connection to the daemon: a Unix socket, or a named pipe on Windows.
type Conn = Box<dyn Transport>;

trait Transport: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Transport for T {}

#[cfg(unix)]
async fn open(path: &Path) -> io::Result<(Conn, Option<String>)> {
    Ok((Box::new(tokio::net::UnixStream::connect(path).await?), None))
}

/// Windows: `path` is the endpoint file the daemon writes (`{"port": .., "token": ..}`).
#[cfg(windows)]
async fn open(path: &Path) -> io::Result<(Conn, Option<String>)> {
    let raw = std::fs::read(path)?;
    let v: serde_json::Value = serde_json::from_slice(&raw).map_err(io::Error::other)?;
    let port = v
        .get("port")
        .and_then(serde_json::Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .ok_or_else(|| io::Error::other("endpoint file has no port"))?;
    let token = v
        .get("token")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    stream.set_nodelay(true)?;
    Ok((Box::new(stream), token))
}

/// Is something accepting connections at `path`?
pub async fn is_listening(path: &Path) -> bool {
    open(path).await.is_ok()
}

pub struct Client {
    reader: FramedRead<ReadHalf<Conn>, LinesCodec>,
    writer: WriteHalf<Conn>,
    /// Messages that arrived while waiting for a reply.
    pending: VecDeque<ServerMessage>,
    server_version: String,
}

impl Client {
    /// Connect to the socket and complete the `Hello` handshake, advertising the default
    /// capabilities (automatic title pushes).
    pub async fn connect(path: &Path, client_name: &str) -> Result<Self> {
        Self::connect_with_capabilities(
            path,
            client_name,
            vec![wot_protocol::CAP_SESSION_TITLE.to_owned()],
        )
        .await
    }

    /// Connect to the socket, advertising exactly `capabilities` in `Op::Hello`.
    pub async fn connect_with_capabilities(
        path: &Path,
        client_name: &str,
        capabilities: Vec<String>,
    ) -> Result<Self> {
        Self::greet(path, client_name, capabilities, None).await
    }

    /// Connect as a coding agent: its own token in `Hello`, which limits the connection to
    /// `Op::WorkTool`.
    pub async fn connect_as_agent(path: &Path, token: &str) -> Result<Self> {
        Self::greet(path, "work-mcp", Vec::new(), Some(token.to_owned())).await
    }

    async fn greet(
        path: &Path,
        client_name: &str,
        capabilities: Vec<String>,
        agent_token: Option<String>,
    ) -> Result<Self> {
        let (conn, endpoint_token) = open(path).await?;
        let token = agent_token.or(endpoint_token);
        let (rd, writer) = tokio::io::split(conn);
        let mut client = Self {
            reader: FramedRead::new(rd, LinesCodec::new_with_max_length(MAX_FRAME_BYTES)),
            writer,
            pending: VecDeque::new(),
            server_version: String::new(),
        };

        match client.read_raw().await? {
            ServerMessage::Hello {
                protocol_version,
                server_version,
            } => {
                if protocol_version != PROTOCOL_VERSION {
                    return Err(ClientError::Protocol(format!(
                        "daemon speaks protocol v{protocol_version}, this client speaks v{PROTOCOL_VERSION}; \
                         restart the daemon after upgrading (wot daemon stop)"
                    )));
                }
                client.server_version = server_version;
            }
            other => {
                return Err(ClientError::Protocol(format!(
                    "expected hello, got {other:?}"
                )));
            }
        }

        client
            .request(Op::Hello {
                client: client_name.to_owned(),
                protocol_version: PROTOCOL_VERSION,
                token,
                capabilities,
            })
            .await?;
        Ok(client)
    }

    pub fn server_version(&self) -> &str {
        &self.server_version
    }

    async fn read_raw(&mut self) -> Result<ServerMessage> {
        match self.reader.next().await {
            None => Err(ClientError::Closed),
            Some(Ok(line)) => Ok(serde_json::from_str(&line)?),
            Some(Err(LinesCodecError::MaxLineLengthExceeded)) => {
                Err(ClientError::Protocol("message too large".into()))
            }
            Some(Err(LinesCodecError::Io(e))) => Err(e.into()),
        }
    }

    /// Send an op without waiting. Returns its request id.
    pub async fn send(&mut self, op: Op) -> Result<ReqId> {
        let req_id = ReqId::new();
        let mut line = serde_json::to_string(&ClientMessage {
            req_id: req_id.clone(),
            op,
        })?;
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await?;
        self.writer.flush().await?;
        Ok(req_id)
    }

    /// Send an op and wait for the reply carrying its `req_id`. Unrelated messages that
    /// arrive first are kept for [`Client::recv`]. A daemon `Error` becomes `Err(Server)`.
    pub async fn request(&mut self, op: Op) -> Result<ServerMessage> {
        let req_id = self.send(op).await?;
        loop {
            let msg = self.read_raw().await?;
            match &msg {
                ServerMessage::Error {
                    req_id: Some(r),
                    code,
                    message,
                } if *r == req_id => {
                    return Err(ClientError::Server {
                        code: *code,
                        message: message.clone(),
                    });
                }
                // An error not tied to a request (e.g. the daemon is closing us).
                ServerMessage::Error {
                    req_id: None,
                    code,
                    message,
                } => {
                    return Err(ClientError::Server {
                        code: *code,
                        message: message.clone(),
                    });
                }
                _ if reply_req_id(&msg) == Some(&req_id) => return Ok(msg),
                _ => self.pending.push_back(msg),
            }
        }
    }

    /// Next snapshot / delta / error, in arrival order.
    pub async fn recv(&mut self) -> Result<ServerMessage> {
        if let Some(msg) = self.pending.pop_front() {
            return Ok(msg);
        }
        self.read_raw().await
    }
}

/// Returns the request id carried by a daemon reply. Exhaustive so new
/// `ServerMessage` reply variants cannot silently hang `Client::request`.
fn reply_req_id(msg: &ServerMessage) -> Option<&ReqId> {
    match msg {
        ServerMessage::Hello { .. }
        | ServerMessage::Snapshot { .. }
        | ServerMessage::Delta { .. }
        | ServerMessage::SessionTitle { .. }
        | ServerMessage::SessionMeta { .. }
        | ServerMessage::WorkChanged
        | ServerMessage::TerminalOutput { .. } => None,
        ServerMessage::Error { req_id, .. } => req_id.as_ref(),
        ServerMessage::Ack { req_id }
        | ServerMessage::SessionCreated { req_id, .. }
        | ServerMessage::Bots { req_id, .. }
        | ServerMessage::GlobalPrompt { req_id, .. }
        | ServerMessage::Sessions { req_id, .. }
        | ServerMessage::Memory { req_id, .. }
        | ServerMessage::Dreamed { req_id, .. }
        | ServerMessage::Skills { req_id, .. }
        | ServerMessage::Tidied { req_id, .. }
        | ServerMessage::Secrets { req_id, .. }
        | ServerMessage::Mcp { req_id, .. }
        | ServerMessage::McpAuth { req_id, .. }
        | ServerMessage::Jobs { req_id, .. }
        | ServerMessage::Models { req_id, .. }
        | ServerMessage::Providers { req_id, .. }
        | ServerMessage::GoUsage { req_id, .. }
        | ServerMessage::Greetings { req_id, .. }
        | ServerMessage::ApiKeyCheck { req_id, .. }
        | ServerMessage::Remote { req_id, .. }
        | ServerMessage::RemoteCheck { req_id, .. }
        | ServerMessage::Pairing { req_id, .. }
        | ServerMessage::Work { req_id, .. }
        | ServerMessage::Branches { req_id, .. }
        | ServerMessage::WorkStarted { req_id, .. }
        | ServerMessage::WorkArchive { req_id, .. }
        | ServerMessage::WorkChanges { req_id, .. }
        | ServerMessage::WorkFiles { req_id, .. }
        | ServerMessage::WorkFile { req_id, .. }
        | ServerMessage::Media { req_id, .. }
        | ServerMessage::ContextUsage { req_id, .. }
        | ServerMessage::Terminal { req_id, .. }
        | ServerMessage::WorkTool { req_id, .. }
        | ServerMessage::Runs { req_id, .. } => Some(req_id),
    }
}
