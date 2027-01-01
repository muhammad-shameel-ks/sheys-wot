//! Images, video, audio and PDFs a session attached or its tools wrote.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use wot_core::llm::MediaKind;
use wot_protocol::{Attachment, ErrorCode, SessionEvent, SessionId, WorkTarget};

use super::Seam;
use crate::Daemon;
use crate::daemon::OpError;

const MAX_MEDIA: usize = 200;

struct Entry {
    seq: u64,
    sub: u64,
    real: PathBuf,
    attachment: Attachment,
}

struct Pending {
    path: String,
    seq: u64,
}

pub(super) async fn list_media(
    daemon: &Arc<Daemon>,
    session: SessionId,
    seam: &Seam,
) -> Result<Vec<Attachment>, OpError> {
    let store = daemon.journal.store();
    store.session_info(&session)?; // NotFound for an unknown session
    let info = (seam.target)(
        daemon.clone(),
        WorkTarget::Session {
            id: session.clone(),
        },
    )
    .await?;
    let dir = info.dir.canonicalize().map_err(|e| {
        OpError::new(
            ErrorCode::BadRequest,
            format!("session directory unavailable: {e}"),
        )
    })?;
    let events = store.events_since(&session, 0)?;
    let active = wot_core::state::active_view(&events);
    let mut entries: Vec<Entry> = Vec::new();
    let mut pending: HashMap<String, Pending> = HashMap::new();

    for (seq, event) in active.iter() {
        match event {
            SessionEvent::UserMessage { attachments, .. }
            | SessionEvent::MessageQueued { attachments, .. } => {
                for (i, attachment) in attachments.iter().enumerate() {
                    if let Some(entry) = from_attachment(&dir, attachment, *seq, i as u64) {
                        entries.push(entry);
                    }
                }
            }
            SessionEvent::ToolCallStarted {
                call, tool, args, ..
            } if matches!(tool.as_str(), "write" | "edit") => {
                if let Some(path) = tool_path(args) {
                    pending.insert(call.0.clone(), Pending { path, seq: *seq });
                }
            }
            SessionEvent::ToolCallFinished { call, ok, .. } => {
                if let Some(p) = pending.remove(&call.0)
                    && *ok
                    && let Some(entry) = from_tool(&dir, &p.path, *seq)
                {
                    entries.push(entry);
                }
            }
            _ => {}
        }
    }
    // A call still running may have already written the file; it exists on disk, so show it.
    for p in pending.into_values() {
        if let Some(entry) = from_tool(&dir, &p.path, p.seq) {
            entries.push(entry);
        }
    }

    entries.sort_by(|a, b| b.seq.cmp(&a.seq).then_with(|| b.sub.cmp(&a.sub)));
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in entries {
        if !seen.insert(entry.real.clone()) {
            continue;
        }
        out.push(entry.attachment);
        if out.len() >= MAX_MEDIA {
            break;
        }
    }
    Ok(out)
}

fn tool_path(args: &serde_json::Value) -> Option<String> {
    let object = match args {
        serde_json::Value::String(raw) => serde_json::from_str::<serde_json::Value>(raw).ok()?,
        other => other.clone(),
    };
    let pick = |key: &str| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    pick("path")
        .or_else(|| pick("file_path"))
        .or_else(|| pick("filePath"))
}

fn from_attachment(dir: &Path, attachment: &Attachment, seq: u64, sub: u64) -> Option<Entry> {
    let (real, meta) = resolve_inside(dir, &attachment.path)?;
    let mime = if MediaKind::of(&attachment.mime).is_some() {
        attachment.mime.clone()
    } else {
        sniff(&real, &attachment.name)?
    };
    MediaKind::of(&mime)?;
    Some(Entry {
        seq,
        sub,
        real: real.clone(),
        attachment: Attachment {
            name: attachment.name.clone(),
            mime,
            size: meta.len(),
            path: real.to_string_lossy().into_owned(),
        },
    })
}

fn from_tool(dir: &Path, raw: &str, seq: u64) -> Option<Entry> {
    let (real, meta) = resolve_inside(dir, raw)?;
    let name = real.file_name()?.to_string_lossy().into_owned();
    let mime = sniff(&real, &name)?;
    MediaKind::of(&mime)?;
    Some(Entry {
        seq,
        sub: 0,
        real: real.clone(),
        attachment: Attachment {
            name,
            mime,
            size: meta.len(),
            path: real.to_string_lossy().into_owned(),
        },
    })
}

/// Resolve `raw` under `dir`, returning it only when the symlink-resolved path is a regular file
/// still inside `dir`.
fn resolve_inside(dir: &Path, raw: &str) -> Option<(PathBuf, std::fs::Metadata)> {
    let raw_path = Path::new(raw);
    let joined = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        dir.join(raw_path)
    };
    let real = joined.canonicalize().ok()?;
    if !real.starts_with(dir) {
        return None;
    }
    let meta = std::fs::metadata(&real).ok()?;
    meta.is_file().then_some((real, meta))
}

fn sniff(real: &Path, name: &str) -> Option<String> {
    let file = std::fs::File::open(real).ok()?;
    let mut head = Vec::with_capacity(512);
    file.take(512).read_to_end(&mut head).ok()?;
    let mime = wot_core::attachments::sniff_mime(&head, name);
    MediaKind::of(mime).is_some().then(|| mime.to_owned())
}
