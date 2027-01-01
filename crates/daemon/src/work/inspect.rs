//! What the side panel shows: changes, files, media and context usage.
//!
//! `runtime::directory` (which target maps to which folder) and `wot_core::work::git::changes`
//! belong to other modules; [`Seam`] keeps them replaceable in unit tests.

mod context;
mod files;
mod media;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use wot_protocol::{ErrorCode, Op, ReqId, ServerMessage, WorkChanges, WorkTarget};

use crate::Daemon;
use crate::daemon::OpError;

/// A target's folder.
#[derive(Debug, Clone)]
pub(crate) struct TargetInfo {
    pub dir: PathBuf,
}

type TargetFuture = Pin<Box<dyn Future<Output = Result<TargetInfo, OpError>> + Send>>;
type BaseFuture = Pin<Box<dyn Future<Output = Result<Option<String>, OpError>> + Send>>;
type ChangesFuture = Pin<Box<dyn Future<Output = Result<WorkChanges, String>> + Send>>;

/// The outside pieces inspect needs, injectable so tests do not depend on the stubs.
#[derive(Clone)]
pub(crate) struct Seam {
    pub target: Arc<dyn Fn(Arc<Daemon>, WorkTarget) -> TargetFuture + Send + Sync>,
    /// The base commit-ish of a workspace, for changes.
    pub base: Arc<dyn Fn(Arc<Daemon>, String) -> BaseFuture + Send + Sync>,
    pub changes: Arc<dyn Fn(PathBuf, Option<String>) -> ChangesFuture + Send + Sync>,
}

impl Seam {
    pub(crate) fn production() -> Self {
        Self {
            target: Arc::new(|daemon, target| {
                Box::pin(async move {
                    Ok(TargetInfo {
                        dir: super::runtime::directory(&daemon, &target)?,
                    })
                })
            }),
            base: Arc::new(|daemon, id| {
                Box::pin(async move {
                    match super::runtime::handle(&daemon, &ReqId(String::new()), Op::ListWork)
                        .await?
                    {
                        ServerMessage::Work { workspaces, .. } => Ok(workspaces
                            .into_iter()
                            .find(|w| w.id == id)
                            .and_then(|w| w.base)),
                        _ => Ok(None),
                    }
                })
            }),
            changes: Arc::new(|dir, base| {
                Box::pin(async move { wot_core::work::git::changes(&dir, base.as_deref()).await })
            }),
        }
    }
}

pub async fn handle(
    daemon: &Arc<Daemon>,
    req_id: &ReqId,
    op: Op,
) -> Result<ServerMessage, OpError> {
    handle_with(daemon, req_id, op, &Seam::production()).await
}

pub(crate) async fn handle_with(
    daemon: &Arc<Daemon>,
    req_id: &ReqId,
    op: Op,
    seam: &Seam,
) -> Result<ServerMessage, OpError> {
    match op {
        Op::GetWorkChanges { target } => {
            let info = (seam.target)(daemon.clone(), target.clone()).await?;
            let base = match target {
                WorkTarget::Workspace { id } => (seam.base)(daemon.clone(), id).await?,
                WorkTarget::Session { .. } => None,
            };
            let changes = files::work_changes(&info.dir, base.as_deref(), seam).await?;
            Ok(ServerMessage::WorkChanges {
                req_id: req_id.clone(),
                changes,
            })
        }
        Op::ListFiles { target, query } => {
            let info = (seam.target)(daemon.clone(), target).await?;
            let (files, truncated) = files::list_files(&info.dir, &query)
                .await
                .map_err(|e| OpError::new(ErrorCode::BadRequest, e))?;
            Ok(ServerMessage::WorkFiles {
                req_id: req_id.clone(),
                files,
                truncated,
            })
        }
        Op::ReadFile { target, path } => {
            let info = (seam.target)(daemon.clone(), target).await?;
            let (text, size, truncated) = files::read_file(&info.dir, daemon.vault.dir(), &path)?;
            Ok(ServerMessage::WorkFile {
                req_id: req_id.clone(),
                path,
                text,
                size,
                truncated,
            })
        }
        Op::ListMedia { session } => {
            let media = media::list_media(daemon, session, seam).await?;
            Ok(ServerMessage::Media {
                req_id: req_id.clone(),
                media,
            })
        }
        Op::GetContextUsage { session } => {
            let usage = context::context_usage(daemon, session)?;
            Ok(ServerMessage::ContextUsage {
                req_id: req_id.clone(),
                usage,
            })
        }
        _ => Err(OpError::new(ErrorCode::BadRequest, "not an inspect op")),
    }
}
