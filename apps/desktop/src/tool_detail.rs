//! Expanded tool-step detail: per-tool formatting of a call's args and
//! output instead of raw JSON and spaced-out paragraphs.
//!
//! - `bash`: `$ command` panel; output split into stdout / stderr with the
//!   exit code on the status line.
//! - `read`: path line; output with the `LINE:HASH|` anchors turned into a
//!   line-number gutter.
//! - `edit` / `write`: path line and a red/green diff with old/new line
//!   gutters (from `ToolCallFinished.diff`; while running, or from an older
//!   daemon, the proposed new text shows as added lines).
//! - `http`: `METHOD url`, headers and body; response meta lines as rows,
//!   body in a panel.
//! - everything else: one row per argument (strings mono, multi-line text
//!   in a panel, other values compact JSON) and the output in a panel.
//!
//! Panels cap at [`PANEL_MAX_LINES`] visual rows; a "Show all" row toggles
//! `s.expanded` under `{item key}-all`. Pure parsers below are unit tested.

use crate::R_CHIP;
use rune::{Color, El, col, el, row, text};
use serde_json::Value;

use crate::{
    BORDER2, GREEN_OK, RED, SURFACE2, State, TEXT, TEXT2, TEXT3, body, c, chat_md, markdown, pane,
    toggle_expanded_key,
};

/// Visual rows a panel shows before "Show all".
pub(crate) const PANEL_MAX_LINES: usize = 30;
/// Chars per visual row inside a panel: the detail column is ~560pt
/// at its narrowest (640 group − two 24pt indents) minus padding and a
/// gutter; a 12pt mono char advances ~7.4pt.
const CHUNK: usize = 64;
/// Panel / diff palette (GitHub-dark-like tints on the near-black panel).
const PANEL_BG: &str = "#101010";
pub(crate) const ADD_BG: &str = "#0f2418";
pub(crate) const ADD_FG: &str = "#8ee6a9";
pub(crate) const DEL_BG: &str = "#2b1416";
pub(crate) const DEL_FG: &str = "#ff9b95";
const GUTTER: &str = "#5c5c61";

// ------------------------------------------------------------- parsing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiffKind {
    Ctx,
    Add,
    Del,
    Hunk,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffLine {
    pub kind: DiffKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

/// Parse a unified diff (`@@ -a,n +b,m @@` hunks of ` `/`-`/`+` lines,
/// `\` notes) into numbered lines.
pub(crate) fn parse_diff(diff: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let (mut old, mut new) = (1usize, 1usize);
    for line in diff.lines() {
        let line_out = |kind, old, new, text: &str| DiffLine {
            kind,
            old,
            new,
            text: text.to_string(),
        };
        if let Some(rest) = line.strip_prefix("@@") {
            let nums: Vec<usize> = rest
                .split_whitespace()
                .filter(|t| t.starts_with('-') || t.starts_with('+'))
                .filter_map(|t| t[1..].split(',').next()?.parse().ok())
                .collect();
            if let [o, n] = nums[..] {
                old = o.max(1);
                new = n.max(1);
            }
            out.push(line_out(DiffKind::Hunk, None, None, line));
            continue;
        }
        let mut chars = line.chars();
        match chars.next() {
            Some('+') => {
                out.push(line_out(DiffKind::Add, None, Some(new), chars.as_str()));
                new += 1;
            }
            Some('-') => {
                out.push(line_out(DiffKind::Del, Some(old), None, chars.as_str()));
                old += 1;
            }
            Some('\\') => out.push(line_out(DiffKind::Note, None, None, chars.as_str().trim())),
            Some(' ') => {
                out.push(line_out(
                    DiffKind::Ctx,
                    Some(old),
                    Some(new),
                    chars.as_str(),
                ));
                old += 1;
                new += 1;
            }
            _ => {
                out.push(line_out(DiffKind::Ctx, Some(old), Some(new), line));
                old += 1;
                new += 1;
            }
        }
    }
    out
}

/// `(added, removed)` line counts of a parsed diff.
pub(crate) fn diff_counts(lines: &[DiffLine]) -> (usize, usize) {
    lines.iter().fold((0, 0), |(a, d), l| match l.kind {
        DiffKind::Add => (a + 1, d),
        DiffKind::Del => (a, d + 1),
        _ => (a, d),
    })
}

/// `read` output lines `N:HH|text` → `(Some(N), text)`; other lines
/// (paging notes, "(empty file)") → `(None, line)`. `None` overall when
/// no line carries an anchor (an error message, say).
pub(crate) fn parse_read_output(out: &str) -> Option<Vec<(Option<usize>, String)>> {
    let mut any = false;
    let lines: Vec<_> = out
        .lines()
        .map(|l| {
            let anchored = l.split_once('|').and_then(|(head, rest)| {
                let (n, h) = head.split_once(':')?;
                let ok = h.len() == 2 && h.bytes().all(|b| b.is_ascii_hexdigit());
                Some((n.parse::<usize>().ok().filter(|_| ok)?, rest))
            });
            match anchored {
                Some((n, rest)) => {
                    any = true;
                    (Some(n), rest.to_string())
                }
                None => (None, l.to_string()),
            }
        })
        .collect();
    any.then_some(lines)
}

/// `bash` output `exit: N\n--- stdout ---\n…\n--- stderr ---\n…` →
/// `(exit, stdout, stderr)`. Unrecognised output is all stdout.
pub(crate) fn split_bash_output(out: &str) -> (Option<String>, String, String) {
    let Some(rest) = out.strip_prefix("exit: ") else {
        return (None, out.to_string(), String::new());
    };
    let (code, rest) = rest.split_once('\n').unwrap_or((rest, ""));
    let (mut stdout, mut stderr) = (String::new(), String::new());
    let mut cur: Option<&mut String> = None;
    for line in rest.split_inclusive('\n') {
        match line.trim_end() {
            "--- stdout ---" => cur = Some(&mut stdout),
            "--- stderr ---" => cur = Some(&mut stderr),
            _ => {
                if let Some(buf) = cur.as_deref_mut() {
                    buf.push_str(line);
                }
            }
        }
    }
    (
        Some(code.trim().to_string()),
        stdout.trim_end().to_string(),
        stderr.trim_end().to_string(),
    )
}

/// `http` output: `key: value` meta lines up to a `---` line, then the
/// body. No `---` → no meta, all body.
pub(crate) fn split_http_output(out: &str) -> (Vec<(String, String)>, String) {
    let Some((head, body)) = out.split_once("\n---\n").or_else(|| {
        out.strip_suffix("\n---")
            .map(|h| (h, ""))
            .or_else(|| out.strip_prefix("---\n").map(|b| ("", b)))
    }) else {
        return (Vec::new(), out.to_string());
    };
    let meta = head
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    (meta, body.to_string())
}

/// Visual rows of one logical line (chunked at [`CHUNK`] chars; a blank
/// line keeps one row).
fn chunks(line: &str) -> Vec<String> {
    let line = line.replace('\t', "    ");
    if line.chars().count() <= CHUNK {
        return vec![if line.is_empty() { " ".into() } else { line }];
    }
    let chars: Vec<char> = line.chars().collect();
    chars.chunks(CHUNK).map(|c| c.iter().collect()).collect()
}

/// Compact one-line rendering of a JSON value for an argument row.
fn value_inline(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        other => other.to_string(),
    }
}

// ------------------------------------------------------------- panels

/// One panel row: optional gutter numbers, a sign column, text chunks.
struct PanelLine {
    gutter: [Option<usize>; 2],
    sign: Option<char>,
    text: String,
    fg: &'static str,
    bg: Option<&'static str>,
}

impl PanelLine {
    fn plain(text: &str, fg: &'static str) -> Self {
        Self {
            gutter: [None, None],
            sign: None,
            text: text.to_string(),
            fg,
            bg: None,
        }
    }
}

/// Code panel: near-black box, mono 12pt rows with no paragraph gaps,
/// capped at [`PANEL_MAX_LINES`] visual rows unless `{item_key}-all` is
/// expanded. `gutters` = how many number columns to reserve (0–2).
fn panel(
    s: &State,
    key: &str,
    item_key: &str,
    lines: Vec<PanelLine>,
    gutters: usize,
    show_toggle: bool,
) -> El {
    let all_key = format!("{item_key}-all");
    let show_all = s.expanded.contains(&all_key);
    let total_rows: usize = lines.iter().map(|l| chunks(&l.text).len()).sum();
    let mut boxed = markdown::one_selection(col())
        .key(key.to_string())
        .w_full()
        .fill(c(PANEL_BG))
        .border(1.0, c(BORDER2))
        .radius(R_CHIP)
        .py(6.0)
        .gap(0.0);
    let mut shown = 0usize;
    'lines: for (li, l) in lines.iter().enumerate() {
        let parts = chunks(&l.text);
        for (ci, part) in parts.into_iter().enumerate() {
            if !show_all && shown >= PANEL_MAX_LINES {
                break 'lines;
            }
            let mut r = row()
                .key(format!("{key}-l{li}-{ci}"))
                .w_full()
                .px(10.0)
                .gap(8.0);
            if let Some(bg) = l.bg {
                r = r.fill(c(bg));
            }
            for &num in l.gutter.iter().take(gutters) {
                let n = if ci == 0 { num } else { None };
                r = r.child(
                    text(n.map(|n| n.to_string()).unwrap_or_default())
                        .font(body(12.0, 400.0).mono())
                        .color(c(GUTTER))
                        .w(28.0)
                        .shrink(),
                );
            }
            if l.sign.is_some() {
                let sign = if ci == 0 { l.sign.unwrap_or(' ') } else { ' ' };
                r = r.child(
                    text(sign.to_string())
                        .font(body(12.0, 400.0).mono())
                        .color(c(l.fg))
                        .w(8.0)
                        .shrink(),
                );
            }
            r = r.child(
                text(part)
                    .key(format!(
                        "md-code0-chunk{li}.{ci}{}",
                        if ci > 0 { "+" } else { "" }
                    ))
                    .selectable(true)
                    .font(body(12.0, 400.0).mono())
                    .color(c(l.fg))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            );
            boxed = boxed.child(r);
            shown += 1;
        }
    }
    if show_toggle && total_rows > PANEL_MAX_LINES {
        let label = if show_all {
            "Show less".to_string()
        } else {
            format!("Show all {total_rows} lines")
        };
        let toggle = all_key.clone();
        boxed = boxed.child(
            row()
                .key(format!("{key}-more"))
                .role("button")
                .label(label.clone())
                .w_full()
                .px(10.0)
                .pt(4.0)
                .on_press(pane::press(move |st: &mut State| {
                    toggle_expanded_key(st, &toggle);
                }))
                .child(text(label).font(body(12.0, 500.0)).color(c(TEXT2))),
        );
    }
    boxed
}

fn text_lines(text: &str, fg: &'static str) -> Vec<PanelLine> {
    text.lines().map(|l| PanelLine::plain(l, fg)).collect()
}

/// Mono path / meta line (`src/main.rs`, `GET https://…`).
fn mono_line(key: String, t: String, fg: &str) -> El {
    text(t)
        .key(key)
        .font(body(12.5, 500.0).mono())
        .color(c(fg))
        .w_full()
        .shrink()
        .min_w(0.0)
}

/// Small section caption above a panel ("stdout", "Headers").
fn caption(key: String, t: &str, fg: &str) -> El {
    text(t.to_string())
        .key(key)
        .font(body(11.5, 600.0))
        .color(c(fg))
}

/// `key  value` argument row: muted key column, mono value.
fn kv_row(key: String, k: &str, v: &str, vfg: &str) -> El {
    row()
        .key(key)
        .w_full()
        .gap(10.0)
        .child(
            text(k.to_string())
                .font(body(12.5, 400.0))
                .color(c(TEXT3))
                .w(88.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(v.to_string())
                .font(body(12.5, 400.0).mono())
                .color(c(vfg))
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
}

fn diff_panel(s: &State, key: &str, item_key: &str, diff: &[DiffLine]) -> El {
    let lines = diff
        .iter()
        .map(|d| match d.kind {
            DiffKind::Add => PanelLine {
                gutter: [None, d.new],
                sign: Some('+'),
                text: d.text.clone(),
                fg: ADD_FG,
                bg: Some(ADD_BG),
            },
            DiffKind::Del => PanelLine {
                gutter: [d.old, None],
                sign: Some('-'),
                text: d.text.clone(),
                fg: DEL_FG,
                bg: Some(DEL_BG),
            },
            DiffKind::Ctx => PanelLine {
                gutter: [d.old, d.new],
                sign: Some(' '),
                text: d.text.clone(),
                fg: TEXT2,
                bg: None,
            },
            DiffKind::Hunk => PanelLine {
                gutter: [None, None],
                sign: None,
                text: d.text.clone(),
                fg: GUTTER,
                bg: Some(SURFACE2),
            },
            DiffKind::Note => PanelLine::plain(&d.text, TEXT3),
        })
        .collect();
    panel(s, key, item_key, lines, 2, true)
}

/// Path + `+N −M` summary line of a file change.
fn change_header(call: &str, path: &str, counts: Option<(usize, usize)>) -> El {
    let mut r = row()
        .key(format!("tool-path/{call}"))
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            text(path.to_string())
                .font(body(12.5, 500.0).mono())
                .color(c(TEXT))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some((a, d)) = counts {
        r = r
            .child(
                text(format!("+{a}"))
                    .key(format!("tool-adds/{call}"))
                    .font(body(12.5, 600.0).mono())
                    .color(c(GREEN_OK))
                    .shrink(),
            )
            .child(
                text(format!("\u{2212}{d}"))
                    .key(format!("tool-dels/{call}"))
                    .font(body(12.5, 600.0).mono())
                    .color(c(RED))
                    .shrink(),
            );
    }
    r
}

// ------------------------------------------------------------- views

/// Everything a detail view needs from one `Item::Tool`.
pub(crate) struct ToolView<'a> {
    pub key: &'a str,
    pub call: &'a str,
    pub tool: &'a str,
    pub args: &'a str,
    pub ok: Option<bool>,
    pub output: &'a str,
    pub diff: &'a str,
}

/// Extra status text for the header row (`exit 1`, `200`).
pub(crate) fn status_extra(t: &ToolView) -> Option<String> {
    match t.tool {
        "bash" => split_bash_output(t.output)
            .0
            .filter(|_| t.ok.is_some())
            .map(|code| format!("exit {code}")),
        "http" => split_http_output(t.output)
            .0
            .into_iter()
            .find(|(k, _)| k == "status")
            .map(|(_, v)| v),
        _ => None,
    }
}

/// The args + output blocks of an expanded tool step, in order.
pub(crate) fn detail_blocks(s: &State, t: &ToolView) -> Vec<El> {
    let parsed: Option<serde_json::Map<String, Value>> = serde_json::from_str::<Value>(t.args)
        .ok()
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        });
    let Some(args) = parsed else {
        return generic_raw(s, t);
    };
    let str_arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
    let mut out = Vec::new();
    let call = t.call;
    match t.tool {
        "bash" => {
            let mut lines = Vec::new();
            for (i, l) in str_arg("command").lines().enumerate() {
                lines.push(PanelLine {
                    gutter: [None, None],
                    sign: Some(if i == 0 { '$' } else { ' ' }),
                    text: l.to_string(),
                    fg: TEXT,
                    bg: None,
                });
            }
            let id = format!("tool-cmd/{call}");
            let md = chat_md(s, s.cur(), &id);
            out.push(
                el().key(format!("{id}/box"))
                    .w_full()
                    .child(panel(s, &id, t.key, lines, 0, false).pr(76.0))
                    .child(
                        el().key(format!("{id}/copy"))
                            .pin(None, Some(4.0), Some(4.0), None)
                            .child(markdown::copy_button(&id, str_arg("command"), &md)),
                    ),
            );
            let mut meta = Vec::new();
            if args.get("background").and_then(Value::as_bool) == Some(true) {
                meta.push("background".to_string());
            }
            if let Some(n) = args.get("timeout_secs").and_then(Value::as_u64) {
                meta.push(format!("timeout {n}s"));
            }
            if let Some(sec) = args.get("secrets").and_then(Value::as_array)
                && !sec.is_empty()
            {
                let names: Vec<_> = sec.iter().filter_map(Value::as_str).collect();
                meta.push(format!("secrets {}", names.join(", ")));
            }
            if !meta.is_empty() {
                out.push(caption(
                    format!("tool-meta/{call}"),
                    &meta.join(" · "),
                    TEXT3,
                ));
            }
            if t.ok.is_some() {
                let (exit, stdout, stderr) = split_bash_output(t.output);
                if exit.is_none() {
                    out.push(output_panel(s, t, text_lines(t.output, TEXT2)));
                } else {
                    if !stdout.is_empty() {
                        out.push(output_panel(s, t, text_lines(&stdout, TEXT2)));
                    }
                    if !stderr.is_empty() {
                        out.push(caption(format!("tool-stderr-cap/{call}"), "stderr", TEXT3));
                        out.push(panel(
                            s,
                            &format!("tool-stderr/{call}"),
                            t.key,
                            text_lines(&stderr, DEL_FG),
                            0,
                            true,
                        ));
                    }
                }
            }
        }
        "read" => {
            let mut path = str_arg("path").to_string();
            let off = args.get("offset").and_then(Value::as_u64);
            let lim = args.get("limit").and_then(Value::as_u64);
            match (off, lim) {
                (Some(o), Some(l)) => path.push_str(&format!("  · lines {o}–{}", o + l - 1)),
                (Some(o), None) => path.push_str(&format!("  · from line {o}")),
                (None, Some(l)) => path.push_str(&format!("  · first {l} lines")),
                _ => {}
            }
            out.push(mono_line(format!("tool-path/{call}"), path, TEXT));
            if t.ok == Some(true)
                && let Some(lines) = parse_read_output(t.output)
            {
                let lines = lines
                    .into_iter()
                    .map(|(n, text)| PanelLine {
                        gutter: [n, None],
                        sign: None,
                        fg: if n.is_some() { TEXT2 } else { TEXT3 },
                        text,
                        bg: None,
                    })
                    .collect();
                out.push(panel(s, &format!("tool-out/{call}"), t.key, lines, 1, true));
            } else if t.ok.is_some() {
                out.push(output_panel(s, t, text_lines(t.output, TEXT2)));
            }
        }
        "edit" | "write" => {
            let path = str_arg("path");
            if !t.diff.is_empty() {
                let diff = parse_diff(t.diff);
                out.push(change_header(call, path, Some(diff_counts(&diff))));
                out.push(diff_panel(s, &format!("tool-diff/{call}"), t.key, &diff));
            } else {
                // No diff (running, failed, or an older daemon): the
                // proposed new text as added lines.
                let mut proposed = Vec::new();
                if t.tool == "write" {
                    for (i, l) in str_arg("content").lines().enumerate() {
                        proposed.push(DiffLine {
                            kind: DiffKind::Add,
                            old: None,
                            new: Some(i + 1),
                            text: l.to_string(),
                        });
                    }
                } else if let Some(edits) = args.get("edits").and_then(Value::as_array) {
                    for e in edits {
                        let op = e.get("op").and_then(Value::as_str).unwrap_or("replace");
                        let anchor = e.get("anchor").and_then(Value::as_str).unwrap_or("?");
                        let at = anchor.split(':').next().unwrap_or(anchor);
                        let end = e
                            .get("end")
                            .and_then(Value::as_str)
                            .and_then(|x| x.split(':').next())
                            .map(|x| format!("–{x}"))
                            .unwrap_or_default();
                        let what = if op == "insert_after" {
                            format!("@@ insert after line {at} @@")
                        } else {
                            format!("@@ replace line {at}{end} @@")
                        };
                        proposed.push(DiffLine {
                            kind: DiffKind::Hunk,
                            old: None,
                            new: None,
                            text: what,
                        });
                        let body = e.get("text").and_then(Value::as_str).unwrap_or("");
                        for l in body.lines() {
                            proposed.push(DiffLine {
                                kind: DiffKind::Add,
                                old: None,
                                new: None,
                                text: l.to_string(),
                            });
                        }
                    }
                }
                out.push(change_header(call, path, None));
                if !proposed.is_empty() {
                    out.push(diff_panel(
                        s,
                        &format!("tool-diff/{call}"),
                        t.key,
                        &proposed,
                    ));
                }
                if t.ok == Some(false) {
                    out.push(output_panel(s, t, text_lines(t.output, DEL_FG)));
                }
            }
        }
        "http" => {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_ascii_uppercase();
            out.push(
                row()
                    .key(format!("tool-req/{call}"))
                    .w_full()
                    .gap(8.0)
                    .child(
                        text(method)
                            .font(body(12.5, 700.0).mono())
                            .color(c(TEXT))
                            .shrink(),
                    )
                    .child(
                        text(str_arg("url").to_string())
                            .font(body(12.5, 400.0).mono())
                            .color(c(TEXT2))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    ),
            );
            if let Some(h) = args.get("headers").and_then(Value::as_object) {
                for (i, (k, v)) in h.iter().enumerate() {
                    out.push(kv_row(
                        format!("tool-hdr/{call}-{i}"),
                        k,
                        &value_inline(v),
                        TEXT2,
                    ));
                }
            }
            if let Some(b) = args.get("body").filter(|b| !b.is_null()) {
                out.push(caption(
                    format!("tool-body-cap/{call}"),
                    "Request body",
                    TEXT3,
                ));
                out.push(panel(
                    s,
                    &format!("tool-body/{call}"),
                    t.key,
                    text_lines(&value_inline(b), TEXT2),
                    0,
                    false,
                ));
            }
            if t.ok.is_some() {
                let (meta, resp) = split_http_output(t.output);
                for (i, (k, v)) in meta.iter().enumerate() {
                    if k == "status" {
                        continue; // shown on the status row
                    }
                    out.push(kv_row(format!("tool-resp/{call}-{i}"), k, v, TEXT2));
                }
                if !resp.trim().is_empty() {
                    out.push(output_panel(s, t, text_lines(resp.trim_end(), TEXT2)));
                }
            }
        }
        _ => {
            for (i, (k, v)) in args.iter().enumerate() {
                match v {
                    Value::String(sv) if sv.contains('\n') => {
                        out.push(caption(format!("tool-arg-cap/{call}-{i}"), k, TEXT3));
                        out.push(panel(
                            s,
                            &format!("tool-arg/{call}-{i}"),
                            t.key,
                            text_lines(sv, TEXT2),
                            0,
                            false,
                        ));
                    }
                    _ => out.push(kv_row(
                        format!("tool-arg/{call}-{i}"),
                        k,
                        &value_inline(v),
                        TEXT2,
                    )),
                }
            }
            if t.ok.is_some() && !t.output.trim().is_empty() {
                let fg = if t.ok == Some(false) { DEL_FG } else { TEXT2 };
                out.push(output_panel(s, t, text_lines(t.output.trim_end(), fg)));
            }
        }
    }
    out
}

/// The step's main output panel (key `tool-out/{call}`).
fn output_panel(s: &State, t: &ToolView, lines: Vec<PanelLine>) -> El {
    panel(s, &format!("tool-out/{}", t.call), t.key, lines, 0, true)
}

/// Non-JSON args (plain string args): the text as a panel, then output.
fn generic_raw(s: &State, t: &ToolView) -> Vec<El> {
    let mut out = Vec::new();
    if !t.args.trim().is_empty() {
        out.push(panel(
            s,
            &format!("tool-arg/{}-raw", t.call),
            t.key,
            text_lines(t.args.trim(), TEXT2),
            0,
            false,
        ));
    }
    if t.ok.is_some() && !t.output.trim().is_empty() {
        let fg = if t.ok == Some(false) { DEL_FG } else { TEXT2 };
        out.push(output_panel(s, t, text_lines(t.output.trim_end(), fg)));
    }
    out
}

/// Status colour for the header row.
pub(crate) fn status_colour(ok: Option<bool>) -> Color {
    match ok {
        Some(false) => c(RED),
        _ => c(TEXT3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_parses_numbers_and_kinds() {
        let d = parse_diff("@@ -3,3 +3,4 @@\n a\n-b\n+B\n+C\n c\n\\ diff truncated\n");
        let kinds: Vec<_> = d.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            [
                DiffKind::Hunk,
                DiffKind::Ctx,
                DiffKind::Del,
                DiffKind::Add,
                DiffKind::Add,
                DiffKind::Ctx,
                DiffKind::Note
            ]
        );
        assert_eq!((d[1].old, d[1].new), (Some(3), Some(3)));
        assert_eq!((d[2].old, d[2].new), (Some(4), None));
        assert_eq!((d[3].old, d[3].new), (None, Some(4)));
        assert_eq!((d[5].old, d[5].new), (Some(5), Some(6)));
        assert_eq!(d[3].text, "B");
        assert_eq!(diff_counts(&d), (2, 1));
    }

    #[test]
    fn read_output_strips_anchors() {
        let r = parse_read_output("1:ab|fn main() {\n2:0f|}\n[showing lines 1-2 of 9]\n")
            .expect("anchored");
        assert_eq!(r[0], (Some(1), "fn main() {".into()));
        assert_eq!(r[1], (Some(2), "}".into()));
        assert_eq!(r[2].0, None);
        assert!(parse_read_output("file not found").is_none());
        assert!(parse_read_output("a:zz|x").is_none());
    }

    #[test]
    fn bash_output_splits_streams() {
        let (code, out, err) =
            split_bash_output("exit: 1\n--- stdout ---\nhi\nthere\n\n--- stderr ---\noops\n");
        assert_eq!(code.as_deref(), Some("1"));
        assert_eq!(out, "hi\nthere");
        assert_eq!(err, "oops");
        let (code, out, _) = split_bash_output("cancelled");
        assert!(code.is_none());
        assert_eq!(out, "cancelled");
    }

    #[test]
    fn http_output_splits_meta_and_body() {
        let (meta, body) =
            split_http_output("status: 200\ncontent-type: text/html\n---\n<!DOCTYPE html>\n");
        assert_eq!(meta[0], ("status".into(), "200".into()));
        assert_eq!(meta[1].0, "content-type");
        assert_eq!(body, "<!DOCTYPE html>\n");
        let (meta, body) = split_http_output("blocked: private address");
        assert!(meta.is_empty());
        assert_eq!(body, "blocked: private address");
    }

    #[test]
    fn long_lines_chunk_and_tabs_expand() {
        assert_eq!(chunks(""), vec![" ".to_string()]);
        assert_eq!(chunks("\tx"), vec!["    x".to_string()]);
        let long = "y".repeat(CHUNK * 2 + 1);
        assert_eq!(chunks(&long).len(), 3);
    }
}
