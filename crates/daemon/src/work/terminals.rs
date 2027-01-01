//! Shells in workspaces: the daemon owns the PTY and the screen, clients draw frames.

use std::sync::Arc;

use tokio::sync::mpsc;
use wot_protocol::{Op, ReqId, ServerMessage, TerminalInfo, WorkTarget};

use super::not_built;
use crate::Daemon;
use crate::daemon::OpError;

/// Terminals one connection watches.
#[derive(Default)]
pub struct Watching {}

pub async fn handle(
    _daemon: &Arc<Daemon>,
    _watching: &mut Watching,
    _out: &mpsc::Sender<ServerMessage>,
    _req_id: &ReqId,
    _op: Op,
) -> Result<Option<ServerMessage>, OpError> {
    Err(not_built())
}

/// Every terminal, for `ServerMessage::Work`.
pub fn list(_daemon: &Daemon) -> Vec<TerminalInfo> {
    Vec::new()
}

/// Close every terminal of a target and wait for its processes to end (it is being removed).
pub async fn close_all(_daemon: &Arc<Daemon>, _target: &WorkTarget) {}
