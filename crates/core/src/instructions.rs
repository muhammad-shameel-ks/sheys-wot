//! Cascading project instructions (`AGENTS.md` / `AGENTS.override.md`), Codex-style.
//!
//! Walks from the repository root (the nearest ancestor with `.git`, or just `workspace` when not
//! in a git repository) down to `workspace`. In each directory, `AGENTS.override.md` wins over
//! `AGENTS.md`. Combined output is capped at [`MAX_CASCADE_BYTES`] (32 KiB).

use std::path::{Path, PathBuf};

pub const MAX_CASCADE_BYTES: usize = 32 * 1024;
const AGENTS_FILE: &str = "AGENTS.md";
const OVERRIDE_FILE: &str = "AGENTS.override.md";

/// Find the ancestor chain from project root down to `workspace` (inclusive).
fn directory_chain(workspace: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut cur = Some(workspace);
    let mut found_git = false;
    while let Some(d) = cur {
        dirs.push(d.to_path_buf());
        if d.join(".git").exists() {
            found_git = true;
            break;
        }
        cur = d.parent();
    }
    if found_git {
        dirs.reverse();
        dirs
    } else {
        vec![workspace.to_path_buf()]
    }
}

/// Load cascading `AGENTS.md` / `AGENTS.override.md` for `workspace`, skipping `exclude_file`
/// (e.g. a wot's own `<bot>/AGENTS.md` when it is already loaded as the bot persona).
pub fn load_cascade(workspace: &Path, exclude_file: Option<&Path>) -> Option<String> {
    if !workspace.is_dir() {
        return None;
    }
    let exclude_canon = exclude_file.and_then(|p| std::fs::canonicalize(p).ok());
    let chain = directory_chain(workspace);
    let root = chain
        .first()
        .cloned()
        .unwrap_or_else(|| workspace.to_path_buf());

    let mut sections = Vec::new();
    let mut total_bytes = 0usize;
    let mut truncated = false;

    for dir in chain {
        let candidate = [dir.join(OVERRIDE_FILE), dir.join(AGENTS_FILE)]
            .into_iter()
            .find(|p| p.is_file());
        let Some(path) = candidate else {
            continue;
        };
        if let Some(ex) = &exclude_canon
            && std::fs::canonicalize(&path).ok().as_ref() == Some(ex)
        {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let text = raw.trim();
        if text.is_empty() {
            continue;
        }
        let rel = path
            .strip_prefix(&root)
            .ok()
            .and_then(|p| p.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(AGENTS_FILE)
                    .to_owned()
            });
        let section = format!("## {rel}\n\n{text}");
        let sep = if sections.is_empty() { 0 } else { 2 };
        if total_bytes + sep + section.len() > MAX_CASCADE_BYTES {
            let marker = "\n\n[...workspace instructions truncated at 32 KiB limit...]";
            let budget = MAX_CASCADE_BYTES.saturating_sub(total_bytes + sep + marker.len());
            if budget > 0 {
                let mut cut = budget.min(section.len());
                while cut > 0 && !section.is_char_boundary(cut) {
                    cut -= 1;
                }
                sections.push(format!("{}{}", &section[..cut], marker));
            }
            truncated = true;
            break;
        }
        total_bytes += sep + section.len();
        sections.push(section);
    }

    let _ = truncated;
    if sections.is_empty() {
        None
    } else {
        Some(sections.join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    #[test]
    fn cascades_from_git_root_and_prefers_override() {
        let d = TempDir::new();
        let root = d.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let sub = root.join("crates/api");
        std::fs::create_dir_all(&sub).unwrap();

        std::fs::write(root.join("AGENTS.md"), "root rules").unwrap();
        std::fs::write(root.join("crates/AGENTS.md"), "crates base").unwrap();
        std::fs::write(root.join("crates/AGENTS.override.md"), "crates override").unwrap();
        std::fs::write(sub.join("AGENTS.md"), "api rules").unwrap();

        let out = load_cascade(&sub, None).unwrap();
        assert!(out.contains("root rules"));
        assert!(out.contains("crates override"));
        assert!(
            !out.contains("crates base"),
            "override replaces AGENTS.md in same dir"
        );
        assert!(out.contains("api rules"));

        let i_root = out.find("root rules").unwrap();
        let i_crates = out.find("crates override").unwrap();
        let i_api = out.find("api rules").unwrap();
        assert!(i_root < i_crates && i_crates < i_api);
    }

    #[test]
    fn enforces_32_kib_cap_and_excludes_bot_persona() {
        let d = TempDir::new();
        let root = d.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();

        std::fs::write(root.join("AGENTS.md"), "bot persona").unwrap();
        std::fs::write(sub.join("AGENTS.md"), "x".repeat(MAX_CASCADE_BYTES + 2000)).unwrap();

        let out = load_cascade(&sub, Some(&root.join("AGENTS.md"))).unwrap();
        assert!(!out.contains("bot persona"));
        assert!(out.len() <= MAX_CASCADE_BYTES);
        assert!(out.contains("truncated at 32 KiB limit"));
    }
}
