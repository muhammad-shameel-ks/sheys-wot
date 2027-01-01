//! The Files tab: find a file in the conversation's folder, then read it.

use super::side_panel::{self, PAD, Tab};
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Debug, Default)]
pub(crate) struct Files {
    paths: Vec<String>,
    truncated: bool,
}

impl Files {
    pub(crate) fn parse(v: &serde_json::Value) -> Self {
        let paths = get(v, "files").as_array().into_iter().flatten();
        Files {
            paths: paths.filter_map(|p| Some(p.as_str()?.into())).collect(),
            truncated: get(v, "truncated").as_bool().unwrap_or(false),
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct File {
    /// `None` when it is not text.
    text: Option<String>,
    size: u64,
    truncated: bool,
    /// Byte range of each line.
    lines: Vec<(usize, usize)>,
    /// Per line, whether it starts inside a block comment.
    in_block: Vec<bool>,
}

impl File {
    pub(crate) fn parse(v: &serde_json::Value) -> Self {
        let text = get(v, "text").as_str().map(String::from);
        let body = text.as_deref().unwrap_or("");
        let mut at = 0;
        let lines: Vec<(usize, usize)> = body
            .split_inclusive('\n')
            .map(|line| {
                let start = at;
                at += line.len();
                (start, start + line.trim_end_matches(['\n', '\r']).len())
            })
            .collect();
        let in_block = code::block_flags(
            code::lang(&get_str(v, "path")),
            lines.iter().map(|(a, b)| &body[*a..*b]),
        );
        File {
            size: get(v, "size").as_u64().unwrap_or(0),
            truncated: get(v, "truncated").as_bool().unwrap_or(false),
            text,
            lines,
            in_block,
        }
    }
}

/// Back to an empty search.
pub(crate) fn reset(s: &mut State) {
    s.side.opened = None;
    s.side.query = TextEdit::new("");
    s.side.file_sel = 0;
}

pub(crate) fn load(s: &mut State) -> bool {
    if let Some((target, path)) = s.side.opened.clone() {
        let key = format!("{}{path}", target.json());
        if s.demo {
            return side_panel::seed(&mut s.side.file, key, demo_file);
        }
        let op = serde_json::json!({ "type": "read_file", "target": target.json(), "path": path });
        let rev = s.side.turns;
        return side_panel::load(s, |side| &mut side.file, key, rev, op);
    }
    let Some(target) = side_panel::target(s) else {
        return false;
    };
    let query = s.side.query.text.trim().to_string();
    if s.demo {
        let key = format!("{}{query}", target.json());
        if !side_panel::seed(&mut s.side.files, key, demo_files) {
            return false;
        }
        if let Some(files) = s.side.files.data.as_mut() {
            files.paths.retain(|p| p.contains(&query));
        }
        s.side.file_sel = 0;
        return true;
    }
    // The query is part of the revision, not of the key: the last matches stay while typing.
    let mut rev = DefaultHasher::new();
    (s.side.turns, &query).hash(&mut rev);
    let op = serde_json::json!({ "type": "list_files", "target": target.json(), "query": query });
    side_panel::load(
        s,
        |side| &mut side.files,
        target.json().to_string(),
        rev.finish(),
        op,
    )
}

/// Folder in a quiet ink, then the name, which is the last to be cut.
pub(crate) fn path_label(path: &str) -> El {
    let (dir, name) = path.rsplit_once('/').map_or(("", path), |(d, n)| (d, n));
    let mut label = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child(
            text(name.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT))
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if !dir.is_empty() {
        label = label.child(
            text(dir.to_string())
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .shrink_by(1000.0)
                .min_w(0.0)
                .truncate(),
        );
    }
    label
}

// ---------------------------------------------------------------- search

fn search_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let n = s.side.files.data.as_ref().map_or(0, |f| f.paths.len());
    match ev.key {
        Key::Down if n > 0 => s.side.file_sel = (s.side.file_sel + 1).min(n - 1),
        Key::Up if n > 0 => s.side.file_sel = s.side.file_sel.saturating_sub(1),
        Key::Escape if !s.side.query.text.is_empty() => {
            s.side.query = TextEdit::new("");
            s.side.query.focused = true;
            return true;
        }
        _ => return false,
    }
    let row = file_key(s, s.side.file_sel);
    tx.scroll_into_view_in("side-files-scroll", row);
    true
}

fn file_key(s: &State, i: usize) -> String {
    let files = s.side.files.data.as_ref();
    match files.and_then(|f| f.paths.get(i)) {
        Some(path) => format!("side-file/{path}"),
        None => format!("side-file-row/{i}"),
    }
}

fn open_at(s: &mut State, i: usize) {
    let files = s.side.files.data.as_ref();
    let path = files.and_then(|f| f.paths.get(i)).cloned();
    if let Some((target, path)) = side_panel::target(s).zip(path) {
        side_panel::open_file(s, target, &path);
    }
}

pub(crate) fn view(s: &State) -> El {
    if let Some((_, path)) = &s.side.opened {
        return file(s, path);
    }
    if side_panel::target(s).is_none() {
        return side_panel::no_chat("file", icons::Icon::Folder, "No files yet");
    }
    let search = el().w_full().px(PAD).py(PAD).pb(8.0).shrink_by(0.0).child(
        side_panel::field(&s.side.query, "side-file-search", "Search files")
            .autofocus()
            .on_edit(|st: &mut State| &mut st.side.query)
            .on_input_key(search_key)
            .on_submit(|st: &mut State, _tx: &mut Tx| open_at(st, st.side.file_sel)),
    );
    let page = col()
        .key("side-files")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(search);
    let files = match side_panel::ready(&s.side.files, Tab::File) {
        Ok(files) => files,
        Err(stand_in) => return page.child(stand_in),
    };
    if files.paths.is_empty() {
        let (title, hint) = if s.side.query.text.trim().is_empty() {
            ("No files here", "This conversation's folder is empty.")
        } else {
            ("No match", "Try fewer letters, or part of the folder name.")
        };
        return page.child(side_panel::empty(
            "side-files-empty",
            icons::Icon::Search,
            title,
            hint,
        ));
    }
    let list = code::rows(
        "files",
        files.paths.len(),
        (s.side.files.version, s.side.file_sel, s.appearance_gen),
        file_key,
        |s, i| {
            let files = s.side.files.data.as_ref();
            let path = files
                .and_then(|f| f.paths.get(i))
                .map_or("", |p| p.as_str());
            let on = i == s.side.file_sel;
            row()
                .role("button")
                .label(format!("Open {path}"))
                .a11y_selected(on)
                .w_full()
                .h(32.0 * theme::text_scale())
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .fill(c(if on { SURFACE2 } else { SHELL_BG }))
                .hover_fill(c(SURFACE2))
                .on_press(move |st: &mut State| open_at(st, i))
                .child(icons::icon(
                    "side-file-icon",
                    icons::Icon::FileText,
                    14.0,
                    c(TEXT3),
                ))
                .child(path_label(path))
        },
    );
    let mut body = side_panel::scroller("side-files-scroll")
        .px(8.0)
        .pb(8.0)
        .child(list);
    if files.truncated {
        body = body.child(el().px(10.0).py(8.0).child(code::caption(
            "side-files-more",
            "More files match. Type to narrow it down.".into(),
        )));
    }
    page.child(body)
}

// ---------------------------------------------------------------- file

fn file(s: &State, path: &str) -> El {
    let head = row()
        .key("side-file-head")
        .w_full()
        .h(44.0)
        .pl(8.0)
        .pr(PAD)
        .gap(6.0)
        .center_y()
        .shrink_by(0.0)
        .child(
            el().key("side-file-back")
                .role("button")
                .label("Back to search")
                .help("Back to search")
                .size(28.0, 28.0)
                .center()
                .shrink_by(0.0)
                .radius(R_CHIP)
                .hover_fill(c(SURFACE2))
                .focus_ring(1.5, 2.0, c(TEXT))
                .on_press(|st: &mut State| st.side.opened = None)
                .child(icons::icon(
                    "side-file-back-icon",
                    icons::Icon::ChevronLeft,
                    16.0,
                    c(TEXT2),
                )),
        )
        .child(path_label(path));
    let page = col()
        .key("side-file")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(head);
    let file = match side_panel::ready(&s.side.file, Tab::File) {
        Ok(file) => file,
        Err(stand_in) => return page.child(stand_in),
    };
    if file.text.is_none() || file.lines.is_empty() {
        let (title, hint) = match &file.text {
            Some(_) => ("Empty file", "There is nothing in it.".to_string()),
            None => (
                "Not a text file",
                format!("{} that can't be shown as text.", size_label(file.size)),
            ),
        };
        return page.child(side_panel::empty(
            "side-file-empty",
            icons::Icon::FileText,
            title,
            &hint,
        ));
    }
    let lang = code::lang(path);
    let digits = file.lines.len().to_string().len();
    let list = code::rows(
        "file",
        file.lines.len(),
        (s.side.file.version, s.appearance_gen),
        |_, i| format!("side-line/{i}"),
        move |s, i| {
            let Some(file) = &s.side.file.data else {
                return el();
            };
            let (a, b) = file.lines.get(i).copied().unwrap_or_default();
            let line = file.text.as_deref().and_then(|t| t.get(a..b)).unwrap_or("");
            let in_block = file.in_block.get(i).copied().unwrap_or(false);
            row()
                .w_full()
                .pl(8.0)
                .pr(12.0)
                .gap(12.0)
                .child(code::gutter(Some(i + 1), digits))
                .child(code::line_el(lang, line, in_block, TEXT))
        },
    );
    let mut body = side_panel::scroller("side-file-scroll")
        .pb(16.0)
        .child(list);
    if file.truncated {
        body = body.child(el().px(PAD).pt(12.0).child(code::caption(
            "side-file-truncated",
            format!(
                "Only the start of this {} file is shown.",
                size_label(file.size)
            ),
        )));
    }
    page.child(body)
}

fn size_label(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_999 => format!("{} KB", bytes / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

// ---------------------------------------------------------------- demo

fn demo_files() -> Files {
    Files::parse(&serde_json::json!({ "truncated": false, "files": [
        "AGENTS.md", "Cargo.toml", "crates/core/src/session.rs", "crates/core/src/store.rs",
        "crates/core/src/tools/bash.rs", "crates/core/tests/pinned.rs",
        "crates/daemon/src/server.rs", "docs/design.md", "justfile", "README.md",
    ]}))
}

fn demo_file() -> File {
    File::parse(&serde_json::json!({
        "path": "session.rs", "size": 1_204, "truncated": false,
        "text": "//! One conversation with a wot.\n\nuse std::time::Duration;\n\n/* Sessions are swept once an hour,\n   unless someone pinned them. */\nconst SWEEP: Duration = Duration::from_secs(3_600);\n\npub struct Session {\n    id: String,\n    /// Seconds since the last message.\n    idle_secs: u64,\n    pinned: bool,\n}\n\nimpl Session {\n    pub fn new(id: &str) -> Self {\n        Self { id: id.to_string(), idle_secs: 0, pinned: false }\n    }\n\n    pub fn stale(&self) -> bool {\n        !self.pinned && self.idle_secs > SWEEP.as_secs()\n    }\n\n    pub fn title(&self) -> String {\n        format!(\"Session {}\", self.id)\n    }\n}\n",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_are_split_without_their_endings() {
        let file = File::parse(&json!({ "path": "a.rs", "text": "a\r\n/* b\n\nc */", "size": 9 }));
        let text = file.text.as_deref().unwrap();
        let lines: Vec<&str> = file.lines.iter().map(|(a, b)| &text[*a..*b]).collect();
        assert_eq!(lines, ["a", "/* b", "", "c */"]);
        assert_eq!(file.in_block, [false, false, true, true]);
        assert!(
            File::parse(&json!({ "path": "x.bin", "size": 3 }))
                .text
                .is_none()
        );
    }
}
