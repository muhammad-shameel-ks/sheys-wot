//! Work: projects, workspaces, coding agents and terminals.
//!
//! - [`calls`]: the tools coding agents call.
//! - [`runtime`]: projects, workspaces and agents; feeds `AgentEvent`s into the session log.
//! - [`inspect`]: what the side panel shows (changes, files, media, context usage).
//! - [`terminals`]: shells and their screens.
//!
//! [`handle`] answers every Work op, so `server.rs` only forwards them.

pub mod calls;
pub mod inspect;
pub mod runtime;
pub mod terminals;

use std::sync::Arc;

use tokio::sync::mpsc;
use wot_protocol::{ErrorCode, Op, ReqId, ServerMessage};

use crate::Daemon;
use crate::daemon::OpError;

/// What one client connection has open in Work. Dropped with the connection.
#[derive(Default)]
pub struct Conn {
    pub terminals: terminals::Watching,
}

/// Whether [`handle`] answers this op.
pub fn owns(op: &Op) -> bool {
    matches!(
        op,
        Op::ListWork
            | Op::AddProject { .. }
            | Op::RemoveProject { .. }
            | Op::ListBranches { .. }
            | Op::StartWork { .. }
            | Op::RenameWorkspace { .. }
            | Op::ArchiveWorkspace { .. }
            | Op::ArchiveWorkAgent { .. }
            | Op::AnswerQuestion { .. }
            | Op::GetWorkChanges { .. }
            | Op::ListFiles { .. }
            | Op::ReadFile { .. }
            | Op::ListMedia { .. }
            | Op::GetContextUsage { .. }
            | Op::OpenTerminal { .. }
            | Op::WatchTerminal { .. }
            | Op::UnwatchTerminal { .. }
            | Op::TerminalInput { .. }
            | Op::ResizeTerminal { .. }
            | Op::ScrollTerminal { .. }
            | Op::CloseTerminal { .. }
            | Op::WorkTool { .. }
    )
}

/// The reply to a Work op; `None` when there is nothing to say (`Op::TerminalInput`).
pub async fn handle(
    daemon: &Arc<Daemon>,
    conn: &mut Conn,
    out: &mpsc::Sender<ServerMessage>,
    req_id: ReqId,
    op: Op,
) -> Option<ServerMessage> {
    let reply = match op {
        Op::OpenTerminal { .. }
        | Op::WatchTerminal { .. }
        | Op::UnwatchTerminal { .. }
        | Op::TerminalInput { .. }
        | Op::ResizeTerminal { .. }
        | Op::ScrollTerminal { .. }
        | Op::CloseTerminal { .. } => {
            terminals::handle(daemon, &mut conn.terminals, out, &req_id, op).await
        }
        op @ (Op::GetWorkChanges { .. }
        | Op::ListFiles { .. }
        | Op::ReadFile { .. }
        | Op::ListMedia { .. }
        | Op::GetContextUsage { .. }) => inspect::handle(daemon, &req_id, op).await.map(Some),
        op => runtime::handle(daemon, &req_id, op).await.map(Some),
    };
    reply.unwrap_or_else(|e| {
        Some(ServerMessage::Error {
            req_id: Some(req_id),
            code: e.code,
            message: e.message,
        })
    })
}

pub(crate) fn not_built() -> OpError {
    OpError::new(ErrorCode::BadRequest, "not built yet")
}
