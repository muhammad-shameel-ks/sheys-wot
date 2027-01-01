//! Projects, workspaces and coding agents.

use std::path::PathBuf;
use std::sync::Arc;

use wot_protocol::{Op, ReqId, ServerMessage, WorkTarget};

use super::not_built;
use crate::Daemon;
use crate::daemon::OpError;

pub async fn handle(
    _daemon: &Arc<Daemon>,
    _req_id: &ReqId,
    _op: Op,
) -> Result<ServerMessage, OpError> {
    Err(not_built())
}

/// The directory of a workspace or chat that still exists. Every side-panel op and terminal goes
/// through this, so none of them can name a path of its own.
pub fn directory(_daemon: &Daemon, _target: &WorkTarget) -> Result<PathBuf, OpError> {
    Err(not_built())
}
