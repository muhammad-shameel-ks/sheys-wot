//! `read`, `write` and `edit` (hashline) tools.

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};

use super::hashline::{self, EditError, EditOp};
use std::path::Path;

use super::{
    MAX_OUTPUT_BYTES, Risk, Tool, ToolCtx, ToolResult, bound, resolve_path, resolve_path_for,
    safe_bash::is_credential_path,
};
use crate::llm::ToolSpec;

/// Shared `path` parameter description for the fs tools.
const PATH_DESC: &str = "Path relative to the workspace (absolute/outside paths allowed only in \
    quick chats; the secret vault is always off limits)";

/// True when the `path` argument names a credential file (`.env*` beyond the
/// templates, keys, `.ssh/…`, the daemon's own `memory.db`/vault files), by
/// its literal path or after resolving symlinks — the same predicate the
/// bash classifier demotes, so `read` cannot evade `cat`'s guard.
fn credential_path_for(args: &Value, workspace: &Path) -> bool {
    let Some(p) = args.get("path").and_then(Value::as_str) else {
        return false;
    };
    if is_credential_path(Path::new(p)) {
        return true;
    }
    resolve_path_for(workspace, p, true).is_ok_and(|resolved| is_credential_path(&resolved))
}

const MAX_READ_BYTES: u64 = 2 * 1024 * 1024;
const MAX_READ_LINES: usize = 2000;

fn parse<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, ToolResult> {
    serde_json::from_value(args).map_err(|e| ToolResult::err(format!("invalid arguments: {e}")))
}

async fn read_text(path: &std::path::Path) -> Result<String, ToolResult> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|e| ToolResult::err(format!("cannot read file: {e}")))?;
    if !meta.is_file() {
        return Err(ToolResult::err("not a regular file"));
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(ToolResult::err(format!(
            "file is {} bytes; too large to read whole (limit {MAX_READ_BYTES}). Use bash (head/sed/grep) for a slice.",
            meta.len()
        )));
    }
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|e| ToolResult::err(format!("cannot read file: {e}")))?;
    if bytes.contains(&0) {
        return Err(ToolResult::err("binary file; not shown"));
    }
    String::from_utf8(bytes).map_err(|_| ToolResult::err("file is not valid UTF-8"))
}

// ---------------------------------------------------------------- read

pub struct ReadTool;

#[derive(Deserialize)]
struct ReadArgs {
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

impl Tool for ReadTool {
    fn name(&self) -> &str {
        "read"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read".into(),
            description: "Read a text file. Every line is returned as `LINE:HASH|text`; use those \
                          anchors with the edit tool. Long files are paged with offset/limit."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": PATH_DESC},
                    "offset": {"type": "integer", "description": "1-based first line (default 1)"},
                    "limit": {"type": "integer", "description": "Max lines (default and max 2000)"}
                },
                "required": ["path"]
            }),
        }
    }

    fn approval_summary(&self, _: &Value) -> Option<String> {
        None
    }

    fn risk(&self, args: &Value, workspace: &Path) -> Risk {
        // Reading most files is free, but a credential path asks — in every
        // mode and even with global access (parity with the bash guard).
        if credential_path_for(args, workspace) {
            Risk::Other
        } else {
            Risk::ReadOnly
        }
    }

    fn is_parallel_safe(&self, _: &Value, _: &Path) -> bool {
        true
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let a: ReadArgs = match parse(args) {
                Ok(a) => a,
                Err(e) => return e,
            };
            let path = match resolve_path_for(&ctx.workspace, &a.path, ctx.global_access) {
                Ok(p) => p,
                Err(e) => return ToolResult::err(e),
            };
            let text = match read_text(&path).await {
                Ok(t) => t,
                Err(e) => return e,
            };
            let (lines, _) = hashline::split_lines(&text);
            let total = lines.len();
            if total == 0 {
                return ToolResult::ok("(empty file)");
            }
            let start = a.offset.unwrap_or(1).max(1);
            if start > total {
                return ToolResult::err(format!("offset {start} is past the end ({total} lines)"));
            }
            let limit = a.limit.unwrap_or(MAX_READ_LINES).clamp(1, MAX_READ_LINES);
            let end = (start - 1 + limit).min(total);
            let mut out = hashline::render(&lines[start - 1..end], start);
            if end < total {
                out.push_str(&format!(
                    "[showing lines {start}-{end} of {total}; use offset={} to continue]\n",
                    end + 1
                ));
            }
            ToolResult::ok(bound(&out, MAX_OUTPUT_BYTES))
        })
    }
}

// ---------------------------------------------------------------- write

/// Largest existing file `write` reads back to diff against.
const WRITE_DIFF_MAX_OLD: u64 = 1024 * 1024;

pub struct WriteTool;

#[derive(Deserialize)]
struct WriteArgs {
    path: String,
    content: String,
}

impl Tool for WriteTool {
    fn name(&self) -> &str {
        "write"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "write".into(),
            description: "Create or overwrite a file with the given content. Prefer edit for \
                          changing existing files."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": PATH_DESC},
                    "content": {"type": "string"}
                },
                "required": ["path", "content"]
            }),
        }
    }

    fn risk(&self, args: &Value, workspace: &Path) -> Risk {
        write_risk(args, workspace)
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let path = args.get("path").and_then(Value::as_str).unwrap_or("?");
        let n = args
            .get("content")
            .and_then(Value::as_str)
            .map_or(0, str::len);
        Some(format!("write {path} ({n} bytes)"))
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let a: WriteArgs = match parse(args) {
                Ok(a) => a,
                Err(e) => return e,
            };
            let path = match resolve_path_for(&ctx.workspace, &a.path, ctx.global_access) {
                Ok(p) => p,
                Err(e) => return ToolResult::err(e),
            };
            if let Some(parent) = path.parent()
                && let Err(e) = tokio::fs::create_dir_all(parent).await
            {
                return ToolResult::err(format!("cannot create directory: {e}"));
            }
            // Display-only diff against what was there (skipped for big
            // or non-text files: an overwrite then shows as all-new).
            let before = match tokio::fs::metadata(&path).await {
                Ok(m) if m.len() <= WRITE_DIFF_MAX_OLD => tokio::fs::read(&path)
                    .await
                    .ok()
                    .and_then(|b| String::from_utf8(b).ok())
                    .unwrap_or_default(),
                _ => String::new(),
            };
            match tokio::fs::write(&path, a.content.as_bytes()).await {
                Ok(()) => ToolResult::ok(format!(
                    "wrote {} bytes ({} lines) to {}",
                    a.content.len(),
                    hashline::split_lines(&a.content).0.len(),
                    a.path
                ))
                .with_diff(hashline::text_diff(&before, &a.content)),
                Err(e) => ToolResult::err(format!("write failed: {e}")),
            }
        })
    }
}

// ---------------------------------------------------------------- edit

pub struct EditTool;

#[derive(Deserialize)]
struct EditArgs {
    path: String,
    edits: Vec<EditOp>,
}

impl Tool for EditTool {
    fn name(&self) -> &str {
        "edit"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "edit".into(),
            description: "Edit an existing file using LINE:HASH anchors from read. All anchors refer \
                          to the file as you last read it; edits are validated together and applied \
                          atomically. If any anchor is stale nothing changes and the current lines are \
                          shown. On success the response contains fresh anchors for the changed region."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": PATH_DESC},
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {"type": "string", "enum": ["replace", "insert_after"]},
                                "anchor": {"type": "string", "description": "LINE:HASH, e.g. 12:ab. For insert_after, 0 means start of file"},
                                "end": {"type": "string", "description": "replace only: inclusive range end LINE:HASH"},
                                "text": {"type": "string", "description": "New lines. Empty string deletes (replace)"}
                            },
                            "required": ["op", "anchor", "text"]
                        }
                    }
                },
                "required": ["path", "edits"]
            }),
        }
    }

    fn risk(&self, args: &Value, workspace: &Path) -> Risk {
        write_risk(args, workspace)
    }

    fn approval_summary(&self, args: &Value) -> Option<String> {
        let path = args.get("path").and_then(Value::as_str).unwrap_or("?");
        let n = args
            .get("edits")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        Some(format!("edit {path} ({n} edit(s))"))
    }

    fn call<'a>(&'a self, ctx: &'a ToolCtx, args: Value) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let a: EditArgs = match parse(args) {
                Ok(a) => a,
                Err(e) => return e,
            };
            let path = match resolve_path_for(&ctx.workspace, &a.path, ctx.global_access) {
                Ok(p) => p,
                Err(e) => return ToolResult::err(e),
            };
            let text = match read_text(&path).await {
                Ok(t) => t,
                Err(e) => return e,
            };
            match hashline::apply(&text, &a.edits) {
                Ok(applied) => match tokio::fs::write(&path, applied.content.as_bytes()).await {
                    Ok(()) => ToolResult::ok(bound(
                        &format!(
                            "ok: applied {} edit(s) to {}\n{}",
                            a.edits.len(),
                            a.path,
                            applied.fresh
                        ),
                        MAX_OUTPUT_BYTES,
                    ))
                    .with_diff(applied.diff),
                    Err(e) => ToolResult::err(format!("write failed: {e}")),
                },
                Err(e @ EditError::Stale(_)) => ToolResult::err(format!(
                    "{e}\nRe-read the file or use the current anchors shown above."
                )),
                Err(e) => ToolResult::err(e.to_string()),
            }
        })
    }
}

/// A write inside the workspace is `WorkspaceWrite`; anywhere else (only reachable with global
/// access) it is `Other`, so `auto` mode still asks first. A credential target
/// (`.env*` beyond the templates, keys, `.ssh/…`) is always `Other`.
fn write_risk(args: &Value, workspace: &Path) -> Risk {
    if credential_path_for(args, workspace) {
        return Risk::Other;
    }
    match args.get("path").and_then(Value::as_str) {
        Some(p) if resolve_path(workspace, p).is_ok() => Risk::WorkspaceWrite,
        _ => Risk::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::TempDir;

    fn ctx(d: &TempDir) -> ToolCtx {
        ToolCtx {
            workspace: d.path().to_path_buf(),
            global_access: false,
            vault: None,
            jobs: None,
            delegator: None,
            background: None,
            wots: None,
            remote: None,
            sessions: None,
            memory: None,
        }
    }

    #[tokio::test]
    async fn write_read_edit_roundtrip() {
        let d = TempDir::new();
        let c = ctx(&d);

        let r = WriteTool
            .call(
                &c,
                json!({"path": "src/a.txt", "content": "one\ntwo\nthree\n"}),
            )
            .await;
        assert!(r.ok, "{}", r.output);
        assert_eq!(r.diff, "@@ -1,0 +1,3 @@\n+one\n+two\n+three\n");

        let r = ReadTool.call(&c, json!({"path": "src/a.txt"})).await;
        assert!(r.diff.is_empty());
        assert!(r.ok);
        let second = r.output.lines().nth(1).unwrap().to_owned();
        assert!(
            second.starts_with("2:") && second.ends_with("|two"),
            "{second}"
        );
        let anchor = second.split('|').next().unwrap().to_owned();

        let r = EditTool
            .call(&c, json!({"path": "src/a.txt", "edits": [{"op": "replace", "anchor": anchor, "text": "TWO"}]}))
            .await;
        assert!(r.ok, "{}", r.output);
        assert_eq!(r.diff, "@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n");
        assert!(!r.output.contains("-two"), "diff stays out of model output");
        assert_eq!(
            std::fs::read_to_string(d.path().join("src/a.txt")).unwrap(),
            "one\nTWO\nthree\n"
        );

        // The same (now stale) anchor must be rejected and leave the file alone.
        let r = EditTool
            .call(&c, json!({"path": "src/a.txt", "edits": [{"op": "replace", "anchor": anchor, "text": "X"}]}))
            .await;
        assert!(!r.ok && r.output.contains("|TWO"), "{}", r.output);
        assert_eq!(
            std::fs::read_to_string(d.path().join("src/a.txt")).unwrap(),
            "one\nTWO\nthree\n"
        );
    }

    #[tokio::test]
    async fn read_pages_and_rejects_bad_input() {
        let d = TempDir::new();
        let c = ctx(&d);
        let body: String = (1..=10).map(|i| format!("l{i}\n")).collect();
        std::fs::write(d.path().join("f"), body).unwrap();

        let r = ReadTool
            .call(&c, json!({"path": "f", "offset": 3, "limit": 2}))
            .await;
        assert!(
            r.ok && r.output.contains("3:") && r.output.contains("use offset=5"),
            "{}",
            r.output
        );
        assert!(
            !ReadTool
                .call(&c, json!({"path": "f", "offset": 99}))
                .await
                .ok
        );
        assert!(!ReadTool.call(&c, json!({"path": "../x"})).await.ok);
        assert!(!ReadTool.call(&c, json!({"nope": 1})).await.ok);

        std::fs::write(d.path().join("bin"), [0u8, 1, 2]).unwrap();
        assert!(!ReadTool.call(&c, json!({"path": "bin"})).await.ok);
    }

    #[test]
    fn credential_paths_are_other_for_read_write_and_edit() {
        let d = TempDir::new();
        let ws = d.path();
        let read_risk = |p: &str| ReadTool.risk(&json!({"path": p}), ws);
        let read_risk_global = |p: &str| ReadTool.risk_for(&json!({"path": p}), ws, true);
        assert_eq!(read_risk("src/main.rs"), Risk::ReadOnly);
        assert_eq!(read_risk(".env.example"), Risk::ReadOnly);
        assert_eq!(read_risk(".env"), Risk::Other);
        assert_eq!(read_risk("sub/.env.production"), Risk::Other);
        assert_eq!(read_risk("cert.pem"), Risk::Other);
        // An absolute SSH key path stays Other even with global access.
        assert_eq!(read_risk_global("/home/u/.ssh/id_rsa"), Risk::Other);
        assert_eq!(read_risk_global("~/.ssh/id_rsa"), Risk::Other);
        assert_eq!(
            read_risk_global("/home/u/project/src/main.rs"),
            Risk::ReadOnly
        );

        assert_eq!(
            WriteTool.risk(&json!({"path": "src/a.txt", "content": "x"}), ws),
            Risk::WorkspaceWrite
        );
        assert_eq!(
            WriteTool.risk(&json!({"path": ".env.example", "content": "x"}), ws),
            Risk::WorkspaceWrite,
            "the template stays a plain workspace write"
        );
        assert_eq!(
            WriteTool.risk(&json!({"path": ".env", "content": "x"}), ws),
            Risk::Other
        );
        assert_eq!(
            EditTool.risk(&json!({"path": ".env", "edits": []}), ws),
            Risk::Other
        );
        assert_eq!(
            EditTool.risk(&json!({"path": "vault.key", "edits": []}), ws),
            Risk::Other
        );

        // Every fs spec carries the same path clause.
        for spec in [ReadTool.spec(), WriteTool.spec(), EditTool.spec()] {
            let desc = spec.parameters["properties"]["path"]["description"]
                .as_str()
                .unwrap();
            assert!(
                desc.contains("absolute/outside paths allowed only in quick chats")
                    && desc.contains("the secret vault is always off limits"),
                "{}: {desc}",
                spec.name
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn credential_guard_follows_symlinks() {
        let d = TempDir::new();
        let outside = TempDir::new();
        std::fs::write(outside.path().join(".env"), "TOKEN=x\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join(".env"), d.path().join("link")).unwrap();
        assert_eq!(
            ReadTool.risk_for(&json!({"path": "link"}), d.path(), true),
            Risk::Other,
            "a symlink to a credential file demotes the read"
        );
    }

    #[tokio::test]
    async fn write_cannot_escape_workspace() {
        let d = TempDir::new();
        let r = WriteTool
            .call(&ctx(&d), json!({"path": "../evil", "content": "x"}))
            .await;
        assert!(!r.ok && r.output.contains("escapes"));
    }
}
