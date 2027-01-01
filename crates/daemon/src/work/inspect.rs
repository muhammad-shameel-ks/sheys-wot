//! What the side panel shows: changes, files, media and context usage.

use std::sync::Arc;

use wot_protocol::{Op, ReqId, ServerMessage};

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
