//! The Review tab: what changed in the folder this conversation works in, as unified diffs.
//!
//! All files share one virtual list of rows, so a large diff only builds what is on screen.

use super::side_panel::{self, PAD, Tab};
use super::tool_detail::{DiffKind, DiffLine, parse_diff};
use super::*;

#[derive(Debug, Default)]
pub(crate) struct Review {
    files: Vec<Change>,
    truncated: bool,
    rows: Vec<Row>,
    /// Bumped with `rows`.
    rows_gen: u64,
}

#[derive(Debug)]
struct Change {
    path: String,
    old_path: Option<String>,
    status: String,
    added: u64,
    removed: u64,
    lines: Vec<DiffLine>,
    /// Per line, whether it starts inside a block comment.
    in_block: Vec<bool>,
    /// Digits of the largest line number.
    digits: usize,
}

/// File index, and line index within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Head(usize),
    Line(usize, usize),
    /// A file without a text diff.
    NoDiff(usize),
}

impl Review {
    pub(crate) fn parse(v: &serde_json::Value) -> Self {
        let files = get(v, "files").as_array().into_iter().flatten();
        Review {
            files: files.map(Change::parse).collect(),
            truncated: get(v, "truncated").as_bool().unwrap_or(false),
            ..Default::default()
        }
    }
}

impl Change {
    fn parse(v: &serde_json::Value) -> Self {
        let path = get_str(v, "path");
        let diff = get(v, "diff").as_str().unwrap_or("");
        // Git's own header repeats what the row above the diff says.
        let body = if diff.starts_with("@@") {
            diff
        } else {
            diff.find("\n@@").map_or("", |i| &diff[i + 1..])
        };
        let lines = parse_diff(body);
        let in_block = code::block_flags(code::lang(&path), lines.iter().map(|l| l.text.as_str()));
        let last = lines.iter().filter_map(|l| l.new.max(l.old)).max();
        Change {
            old_path: get(v, "old_path").as_str().map(String::from),
            status: get_str(v, "status"),
            added: get(v, "added").as_u64().unwrap_or(0),
            removed: get(v, "removed").as_u64().unwrap_or(0),
            digits: last.unwrap_or(1).to_string().len(),
            path,
            lines,
            in_block,
        }
    }
}

pub(crate) fn load(s: &mut State) -> bool {
    let Some(target) = side_panel::target(s) else {
        return false;
    };
    let key = target.json().to_string();
    if s.demo {
        let seeded = side_panel::seed(&mut s.side.review, key, demo);
        if seeded {
            build_rows(s);
        }
        return seeded;
    }
    let op = serde_json::json!({ "type": "get_work_changes", "target": target.json() });
    let rev = s.side.turns;
    side_panel::load(s, |side| &mut side.review, key, rev, op)
}

/// The list's rows: every file, and its lines unless it is collapsed.
pub(crate) fn build_rows(s: &mut State) {
    let side = &mut s.side;
    let Some(review) = side.review.data.as_mut() else {
        return;
    };
    review.rows.clear();
    for (f, file) in review.files.iter().enumerate() {
        review.rows.push(Row::Head(f));
        if side.folded.contains(&file.path) {
            continue;
        }
        if file.lines.is_empty() {
            review.rows.push(Row::NoDiff(f));
        }
        // A diff that starts at the top has nothing above it to skip over.
        let from_top = file
            .lines
            .iter()
            .take(2)
            .any(|l| l.new.or(l.old) == Some(1));
        review
            .rows
            .extend((from_top as usize..file.lines.len()).map(|l| Row::Line(f, l)));
    }
    review.rows_gen += 1;
}

fn toggle(s: &mut State, path: &str) {
    if !s.side.folded.remove(path) {
        s.side.folded.insert(path.to_string());
    }
    build_rows(s);
}

fn all_folded(s: &State, review: &Review) -> bool {
    review.files.iter().all(|f| s.side.folded.contains(&f.path))
}

fn toggle_all(s: &mut State) {
    let Some(review) = &s.side.review.data else {
        return;
    };
    s.side.folded = if all_folded(s, review) {
        HashSet::new()
    } else {
        review.files.iter().map(|f| f.path.clone()).collect()
    };
    build_rows(s);
}

// ---------------------------------------------------------------- view

fn counts(key: &str, added: u64, removed: u64) -> El {
    let count = |sign: &str, n: u64, ink: &str| {
        text(format!("{sign}{n}"))
            .font(body(12.0, 500.0).features("'tnum' 1"))
            .color(c(ink))
    };
    row()
        .key(key.to_string())
        .gap(6.0)
        .shrink_by(0.0)
        .children((added > 0).then(|| count("+", added, tool_detail::ADD_FG)))
        .children((removed > 0).then(|| count("−", removed, tool_detail::DEL_FG)))
}

pub(crate) fn view(s: &State) -> El {
    if side_panel::target(s).is_none() {
        return side_panel::no_chat("review", icons::Icon::Diff, "No changes yet");
    }
    let review = match side_panel::ready(&s.side.review, Tab::Review) {
        Ok(review) => review,
        Err(stand_in) => return stand_in,
    };
    if review.files.is_empty() {
        return side_panel::empty(
            "side-review-empty",
            icons::Icon::Diff,
            "No changes",
            "Files changed since the last commit show up here.",
        );
    }
    let n = review.files.len();
    let (added, removed) = review
        .files
        .iter()
        .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    let folded = all_folded(s, review);
    let head = row()
        .key("review-summary")
        .w_full()
        .h(44.0)
        .pl(PAD)
        .pr(8.0)
        .gap(10.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            text(format!("{n} file{}", if n == 1 { "" } else { "s" }))
                .font(body(13.0, 600.0))
                .color(c(TEXT)),
        )
        .child(counts("review-total", added, removed))
        .child(el().key("review-summary-grow").grow(1.0))
        .child(side_panel::text_button(
            "review-fold-all",
            if folded { "Expand all" } else { "Collapse all" },
            |st, _| toggle_all(st),
        ));
    let heads: Vec<usize> = review
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r, Row::Head(_)))
        .map(|(i, _)| i)
        .collect();
    let list = code::rows(
        "review",
        review.rows.len(),
        (s.side.review.version, review.rows_gen, s.appearance_gen),
        |s, i| match row_at(s, i) {
            Some((f, Row::Head(_))) => format!("review-file/{}", f.path),
            Some((f, Row::Line(_, l))) => format!("review-line/{}/{l}", f.path),
            Some((f, Row::NoDiff(_))) => format!("review-none/{}", f.path),
            None => format!("review-row/{i}"),
        },
        |s, i| match row_at(s, i) {
            Some((f, Row::Head(_))) => file_head(s, f),
            Some((f, Row::Line(_, l))) => line(f, l),
            Some((_, Row::NoDiff(_))) => el().px(PAD).py(10.0).child(code::caption(
                "review-no-diff",
                "No text to compare.".into(),
            )),
            None => el(),
        },
    )
    .virtual_sticky_headers(heads);
    let mut body = side_panel::scroller("side-review-scroll").child(list);
    if review.truncated {
        body = body.child(el().px(PAD).py(12.0).child(code::caption(
            "review-truncated",
            "There is more: the largest diffs are cut off here.".into(),
        )));
    }
    col()
        .key("side-review")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(head)
        .child(body)
}

fn row_at(s: &State, i: usize) -> Option<(&Change, Row)> {
    let review = s.side.review.data.as_ref()?;
    let row = *review.rows.get(i)?;
    let (Row::Head(f) | Row::Line(f, _) | Row::NoDiff(f)) = row;
    Some((review.files.get(f)?, row))
}

fn file_head(s: &State, file: &Change) -> El {
    let folded = s.side.folded.contains(&file.path);
    let status = match file.status.as_str() {
        "added" | "untracked" => "New",
        "deleted" => "Deleted",
        "renamed" => "Renamed",
        _ => "",
    };
    let path = file.path.clone();
    let mut head = row()
        .key(format!("review-head/{}", file.path))
        .role("button")
        .label(format!(
            "{} {}",
            if folded { "Expand" } else { "Collapse" },
            file.path
        ))
        .w_full()
        .h(36.0)
        .pl(10.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .fill(c(SURFACE))
        .hover_fill(c(SURFACE2))
        .focus_ring(1.5, -2.0, c(TEXT))
        .on_press(move |st: &mut State| toggle(st, &path))
        .child(icons::icon(
            "review-chevron",
            if folded {
                icons::Icon::ChevronRight
            } else {
                icons::Icon::ChevronDown
            },
            14.0,
            c(TEXT3),
        ))
        .child(file_view::path_label(&file.path));
    if let Some(old) = &file.old_path {
        head = head.help(format!("Renamed from {old}"));
    }
    if !status.is_empty() {
        head = head.child(
            text(status)
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .shrink_by(0.0),
        );
    }
    head = head.child(counts("review-counts", file.added, file.removed));
    if file.status != "deleted" {
        let path = file.path.clone();
        head = head.child(
            el().key(format!("review-open/{}", file.path))
                .role("button")
                .label(format!("Open {}", file.path))
                .help("Open file")
                .size(26.0, 26.0)
                .center()
                .shrink_by(0.0)
                .radius(8.0)
                .hover_fill(c(BUBBLE_BOT))
                .focus_ring(1.5, 0.0, c(TEXT))
                .on_press(move |st: &mut State| {
                    if let Some(target) = side_panel::target(st) {
                        side_panel::open_file(st, target, &path);
                    }
                })
                .child(icons::icon(
                    "review-open-icon",
                    icons::Icon::FileText,
                    14.0,
                    c(TEXT3),
                )),
        );
    }
    head
}

fn line(file: &Change, l: usize) -> El {
    let d = &file.lines[l];
    let (sign, ink, fill) = match d.kind {
        DiffKind::Add => ("+", tool_detail::ADD_FG, Some(tool_detail::ADD_BG)),
        DiffKind::Del => ("−", tool_detail::DEL_FG, Some(tool_detail::DEL_BG)),
        DiffKind::Ctx => (" ", TEXT3, None),
        DiffKind::Hunk | DiffKind::Note => {
            // `@@ -1,2 +3,4 @@ fn name()` says where; the numbers are in the gutter already.
            let words = match d.kind {
                DiffKind::Hunk => d.text.splitn(3, "@@").nth(2).unwrap_or("").trim(),
                _ => d.text.as_str(),
            };
            return row()
                .w_full()
                .min_h(code::row_h() + 6.0)
                .px(PAD)
                .gap(8.0)
                .center_y()
                .fill(c(SURFACE).alpha(0.5))
                .child(
                    text(if words.is_empty() { "⋯" } else { words }.to_string())
                        .font(body(12.0, 400.0).mono())
                        .color(c(TEXT3))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                );
        }
    };
    let mut row = row()
        .w_full()
        .pl(8.0)
        .pr(12.0)
        .child(code::gutter(d.new.or(d.old), file.digits))
        .child(
            text(sign)
                .font(body_lh(12.0, 400.0, code::LINE_H).mono())
                .color(c(ink))
                .w(20.0)
                .shrink_by(0.0)
                .align(Align::Center)
                .selectable(false),
        )
        .child(code::line_el(
            code::lang(&file.path),
            &d.text,
            file.in_block[l],
            TEXT,
        ));
    if let Some(fill) = fill {
        row = row.fill(c(fill));
    }
    row
}

// ---------------------------------------------------------------- demo

fn demo() -> Review {
    let session = "@@ -12,9 +12,14 @@ impl Session\n pub struct Session {\n     id: String,\n-    idle: u64,\n+    /// Seconds since the last message.\n+    idle_secs: u64,\n+    pinned: bool,\n }\n \n impl Session {\n-    pub fn stale(&self) -> bool { self.idle > 3600 }\n+    pub fn stale(&self) -> bool {\n+        // Pinned sessions never expire.\n+        !self.pinned && self.idle_secs > 3_600\n+    }\n }\n@@ -48,4 +53,4 @@ fn sweep(list: &mut Vec<Session>)\n     let before = list.len();\n-    list.retain(|s| !s.stale());\n+    list.retain(|s| !s.stale() || s.pinned);\n     log::info!(\"swept {}\", before - list.len());\n }\n";
    let test = "@@ -0,0 +1,8 @@\n+use wot::Session;\n+\n+#[test]\n+fn pinned_sessions_stay() {\n+    let mut s = Session::new(\"a\");\n+    s.pin();\n+    assert!(!s.stale());\n+}\n";
    Review::parse(&serde_json::json!({ "truncated": false, "files": [
        { "path": "crates/core/src/session.rs", "status": "modified", "added": 9, "removed": 3, "diff": session },
        { "path": "crates/core/tests/pinned.rs", "status": "untracked", "added": 8, "removed": 0, "diff": test },
        { "path": "assets/pin.png", "status": "added", "added": 0, "removed": 0, "diff": "" },
        { "path": "docs/old-sessions.md", "status": "deleted", "added": 0, "removed": 2,
          "diff": "@@ -1,2 +0,0 @@\n-# Sessions\n-They expire after an hour.\n" },
    ]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn new_file_hunk_at_line_one_is_dropped_and_collapse_hides_lines() {
        let mut s = crate::demo_state();
        s.side.review.fill(demo());
        build_rows(&mut s);
        let rows = &s.side.review.data.as_ref().unwrap().rows;
        assert_eq!(rows.first(), Some(&Row::Head(0)));
        assert!(
            rows.contains(&Row::Line(0, 0)),
            "mid-file hunk context stays"
        );
        assert!(rows.contains(&Row::Line(1, 1)), "new file starts at line 1");
        assert!(
            !rows.contains(&Row::Line(1, 0)),
            "leading new-file hunk is noise"
        );
        // Collapsing a file keeps its header and drops its lines.
        s.side.folded.insert("crates/core/src/session.rs".into());
        build_rows(&mut s);
        let rows = &s.side.review.data.as_ref().unwrap().rows;
        assert!(rows.contains(&Row::Head(0)));
        assert!(!rows.iter().any(|r| matches!(r, Row::Line(0, _))));
        assert!(rows.iter().any(|r| matches!(r, Row::Line(1, _))));
    }

    #[test]
    fn a_large_diff_builds_only_the_visible_rows() {
        let added: String = (1..=600).map(|i| format!("+line {i}\n")).collect();
        let diff = format!("@@ -0,0 +1,600 @@\n{added}");
        let review = Review::parse(&json!({
            "files": [{ "path": "big.txt", "status": "added", "added": 600, "removed": 0, "diff": diff }]
        }));
        let mut s = crate::demo_state();
        crate::open_session_by_id(&mut s, "demo-chat-1");
        let key = side_panel::target(&s).unwrap().json().to_string();
        s.side.review.fill(review);
        s.side.review.key = key;
        build_rows(&mut s);
        assert_eq!(s.side.review.data.as_ref().unwrap().rows.len(), 601);
        s.side.open = true;
        s.side.tabs = vec![Tab::Review];
        s.side.active = Some(Tab::Review);
        let env = rune::Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = rune::Runtime::new(s, crate::view, (1280.0, 800.0), env);
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..10 {
            r.frame(1.0 / 60.0);
        }
        let mounted = r
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("review-line/"))
            })
            .count();
        assert!(mounted > 0, "visible lines are built");
        assert!(
            mounted < 120,
            "only the visible window is built: {mounted} of 601"
        );
    }

    #[test]
    fn diff_lines_keep_their_add_del_and_context_kinds() {
        let r = demo();
        let file = &r.files[0];
        assert!(file.lines.iter().any(|l| l.kind == DiffKind::Add));
        assert!(file.lines.iter().any(|l| l.kind == DiffKind::Del));
        assert_eq!(file.in_block.len(), file.lines.len());
        assert!(r.files[2].lines.is_empty(), "binary file has no diff lines");
    }
}
