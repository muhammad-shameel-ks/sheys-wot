//! Changes, the file list and one file's text.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use wot_protocol::{ErrorCode, WorkChanges};

use super::Seam;
use crate::daemon::OpError;

const MAX_RESULTS: usize = 200;
const MAX_TEXT_BYTES: u64 = 512 * 1024;
const MAX_GIT_BYTES: usize = 8 * 1024 * 1024;
const MAX_WALK_FILES: usize = 20_000;
const MAX_WALK_DIRS: usize = 4_000;
const MAX_WALK_DEPTH: usize = 24;

fn bad(message: impl Into<String>) -> OpError {
    OpError::new(ErrorCode::BadRequest, message)
}

/// Whether `dir` (or an ancestor) has a `.git` entry: a folder, or a file in a worktree.
pub(super) fn is_git_checkout(dir: &Path) -> bool {
    let Ok(mut current) = dir.canonicalize() else {
        return false;
    };
    loop {
        if current.join(".git").exists() {
            return true;
        }
        if !current.pop() {
            return false;
        }
    }
}

pub(super) async fn work_changes(
    dir: &Path,
    base: Option<&str>,
    seam: &Seam,
) -> Result<WorkChanges, OpError> {
    if !is_git_checkout(dir) {
        return Ok(WorkChanges::default());
    }
    (seam.changes)(dir.to_path_buf(), base.map(str::to_owned))
        .await
        .map_err(|e| OpError::new(ErrorCode::BadRequest, e))
}

pub(super) async fn list_files(dir: &Path, query: &str) -> Result<(Vec<String>, bool), String> {
    let dir = dir.to_path_buf();
    let query = query.to_owned();
    tokio::task::spawn_blocking(move || list_files_blocking(&dir, &query))
        .await
        .map_err(|e| format!("listing files failed: {e}"))?
}

fn list_files_blocking(dir: &Path, query: &str) -> Result<(Vec<String>, bool), String> {
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
    let (files, list_truncated) = if is_git_checkout(&dir) {
        match git_files(&dir) {
            Ok(found) => found,
            // A `.git` entry that git itself cannot read (a plain directory, no git):
            // fall back to the bounded walk rather than failing the panel.
            Err(_) => walk_files(&dir),
        }
    } else {
        walk_files(&dir)
    };
    Ok(rank_files(files, query, list_truncated))
}

fn git_files(dir: &Path) -> Result<(Vec<String>, bool), String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("running git: {e}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "git has no stdout".to_owned())?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    let mut truncated = false;
    loop {
        let n = stdout
            .read(&mut chunk)
            .map_err(|e| format!("reading git output: {e}"))?;
        if n == 0 {
            break;
        }
        let room = MAX_GIT_BYTES.saturating_sub(buf.len());
        let take = room.min(n);
        buf.extend_from_slice(&chunk[..take]);
        if take < n {
            truncated = true;
            let _ = child.kill();
            break;
        }
    }
    drop(stdout);
    let status = child.wait().map_err(|e| format!("waiting for git: {e}"))?;
    if !truncated && !status.success() {
        return Err("git ls-files failed".to_owned());
    }
    let mut parts: Vec<&[u8]> = buf.split(|b| *b == 0).collect();
    if truncated && !buf.ends_with(&[0]) {
        parts.pop();
    }
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let path = String::from_utf8_lossy(part).into_owned();
        if seen.insert(path.clone()) {
            files.push(path);
        }
    }
    Ok((files, truncated))
}

fn walk_files(root: &Path) -> (Vec<String>, bool) {
    let mut files = Vec::new();
    let mut truncated = false;
    let mut dirs_seen = 0usize;
    let mut stack: Vec<(PathBuf, PathBuf, usize)> = vec![(PathBuf::new(), root.to_path_buf(), 0)];
    while let Some((rel, abs, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&abs) else {
            continue;
        };
        for entry in rd.filter_map(Result::ok) {
            let name_os = entry.file_name();
            let name = name_os.to_string_lossy().into_owned();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target") {
                    continue;
                }
                if depth >= MAX_WALK_DEPTH || dirs_seen >= MAX_WALK_DIRS {
                    truncated = true;
                    continue;
                }
                dirs_seen += 1;
                let next_rel = if rel.as_os_str().is_empty() {
                    PathBuf::from(&name)
                } else {
                    rel.join(&name)
                };
                stack.push((next_rel, entry.path(), depth + 1));
            } else if ft.is_file() {
                if files.len() >= MAX_WALK_FILES {
                    truncated = true;
                    return (files, truncated);
                }
                let path = if rel.as_os_str().is_empty() {
                    name
                } else {
                    format!("{}/{}", slash(&rel), name)
                };
                files.push(path);
            }
        }
    }
    (files, truncated)
}

fn slash(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

fn rank_files(files: Vec<String>, query: &str, list_truncated: bool) -> (Vec<String>, bool) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        let mut files: Vec<String> = files
            .into_iter()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        files.sort();
        let truncated = list_truncated || files.len() > MAX_RESULTS;
        files.truncate(MAX_RESULTS);
        return (files, truncated);
    }
    let needle: Vec<char> = q.chars().collect();
    let mut scored: Vec<(i64, String)> = Vec::new();
    let mut seen = HashSet::new();
    for path in files {
        if !seen.insert(path.clone()) {
            continue;
        }
        if let Some(score) = score(&path, &q, &needle) {
            scored.push((score, path));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let truncated = list_truncated || scored.len() > MAX_RESULTS;
    scored.truncate(MAX_RESULTS);
    (scored.into_iter().map(|(_, p)| p).collect(), truncated)
}

fn fuzzy(hay: &str, needle: &[char]) -> Option<(usize, usize)> {
    let mut matched = 0usize;
    let mut first = None;
    let mut last = 0usize;
    for (pos, c) in hay.chars().enumerate() {
        if matched < needle.len() && c == needle[matched] {
            if first.is_none() {
                first = Some(pos);
            }
            last = pos;
            matched += 1;
        }
    }
    (matched == needle.len()).then(|| (first.unwrap_or(0), last.saturating_sub(first.unwrap_or(0))))
}

fn score(path: &str, query: &str, needle: &[char]) -> Option<i64> {
    let lower = path.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    if let Some((first, spread)) = fuzzy(name, needle) {
        let base = if name == query {
            1_000_000
        } else if name.starts_with(query) {
            800_000
        } else if name.contains(query) {
            600_000
        } else {
            400_000
        };
        return Some(base - (first as i64) * 10 - (spread as i64) - name.chars().count() as i64);
    }
    let (first, spread) = fuzzy(&lower, needle)?;
    let base = if lower.contains(query) {
        100_000
    } else {
        50_000
    };
    Some(base - (first as i64) * 4 - (spread as i64) - lower.chars().count() as i64 / 4)
}

pub(super) fn read_file(
    dir: &Path,
    vault: &Path,
    raw_path: &str,
) -> Result<(Option<String>, u64, bool), OpError> {
    if raw_path.is_empty() || raw_path.contains('\0') {
        return Err(bad("invalid file path"));
    }
    let raw = Path::new(raw_path);
    let bytes = raw_path.as_bytes();
    let looks_absolute = raw.is_absolute()
        || raw_path.starts_with('/')
        || raw_path.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
    if looks_absolute {
        return Err(bad("path must be relative to the target"));
    }
    let mut rel = PathBuf::new();
    for component in raw.components() {
        match component {
            Component::ParentDir => return Err(bad("path may not contain '..'")),
            Component::RootDir | Component::Prefix(_) => {
                return Err(bad("path must be relative to the target"));
            }
            Component::CurDir => {}
            Component::Normal(part) => rel.push(part),
        }
    }
    if rel.as_os_str().is_empty() {
        return Err(bad("path must name a file"));
    }
    let root = dir
        .canonicalize()
        .map_err(|e| bad(format!("target directory unavailable: {e}")))?;
    let joined = root.join(&rel);
    let real = match joined.canonicalize() {
        Ok(real) => real,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(OpError::new(
                ErrorCode::NotFound,
                format!("no such file: {raw_path}"),
            ));
        }
        Err(e) => return Err(bad(format!("cannot open {raw_path}: {e}"))),
    };
    if !real.starts_with(&root) {
        return Err(bad("path escapes the target"));
    }
    let vault = wot_core::paths::canonical_lenient(vault);
    if real.starts_with(&vault) {
        return Err(bad("the secret vault is off limits"));
    }
    let meta = std::fs::metadata(&real).map_err(|e| bad(format!("cannot read {raw_path}: {e}")))?;
    if !meta.is_file() {
        return Err(bad("not a regular file"));
    }
    let size = meta.len();
    let truncated = size > MAX_TEXT_BYTES;
    let mut data = Vec::with_capacity(size.min(MAX_TEXT_BYTES) as usize);
    std::fs::File::open(&real)
        .map_err(|e| bad(format!("cannot read {raw_path}: {e}")))?
        .take(MAX_TEXT_BYTES)
        .read_to_end(&mut data)
        .map_err(|e| bad(format!("cannot read {raw_path}: {e}")))?;
    let text = if data.contains(&0) {
        None
    } else {
        match std::str::from_utf8(&data) {
            Ok(text) => Some(text.to_owned()),
            Err(e) if truncated && e.error_len().is_none() && e.valid_up_to() > 0 => {
                // The byte limit split a multi-byte character: keep the clean prefix.
                std::str::from_utf8(&data[..e.valid_up_to()])
                    .ok()
                    .map(str::to_owned)
            }
            Err(_) => None,
        }
    };
    Ok((text, size, truncated))
}
