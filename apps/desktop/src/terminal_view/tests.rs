//! The view in a running window, with the test standing in for the daemon.

use super::scenes::{dense, run};
use super::*;
use rune::{Env, Mods, Runtime};
use serde_json::Value;
use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

thread_local! {
    /// What the window shows: pane key and width of each mounted view of terminal "t".
    static PANES: RefCell<Vec<(&'static str, f32)>> = const { RefCell::new(Vec::new()) };
    static SCALE: Cell<f32> = const { Cell::new(1.0) };
    /// Width of a sidebar beside the terminal in the test window; 0 for none.
    static SIDEBAR: Cell<f32> = const { Cell::new(0.0) };
}

fn panes(panes: &[(&'static str, f32)]) {
    PANES.with_borrow_mut(|p| *p = panes.to_vec());
}

fn window(s: &State, cx: &mut Cx<State>) -> El {
    theme::activate(&s.appearance);
    cx.zoom(SCALE.get());
    let sidebar = SIDEBAR.get();
    let body = PANES.with_borrow(|panes| {
        panes.iter().fold(row().w_full().h_full(), |r, &(pane, w)| {
            r.child(
                el().key(pane)
                    .w(w)
                    .h_full()
                    .shrink()
                    .child(view(s, "t", pane)),
            )
        })
    });
    if sidebar > 0.0 {
        row()
            .w_full()
            .h_full()
            .child(el().w(sidebar).h_full().shrink_by(0.0))
            .child(view(s, "t", "a"))
    } else {
        body
    }
}

struct Rig {
    r: Runtime<State>,
    sent: Receiver<Value>,
}

const CELL_H: f32 = 17.0;

impl Rig {
    fn new() -> Rig {
        Rig::with_sidebar(0.0)
    }

    fn with_sidebar(sidebar: f32) -> Rig {
        SCALE.set(1.0);
        SIDEBAR.set(sidebar);
        panes(&[("a", 400.0)]);
        let mut s = demo_state();
        let (mine, peer) = crate::ipc::stream_pair();
        *s.writer.lock().unwrap() = Some(mine);
        (s.demo, s.connected) = (false, true);
        // Keep the periodic desktop re-list out of the terminal requests under test.
        s.last_list_t = 1e12;
        let (tx, sent) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(peer).lines().map_while(Result::ok) {
                let _ = tx.send(serde_json::from_str::<Value>(&line).unwrap());
            }
        });
        sync(&mut s, &[info("t")]);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(s, window, (900.0, 316.0), env);
        r.poll = Some(poll);
        r.hooks.on_ime = Some(on_ime);
        let mut rig = Rig { r, sent };
        rig.frames(5);
        rig
    }

    /// Mounted, sized, showing text, with the first requests out of the way.
    fn shell(rows: &[&str]) -> Rig {
        let mut rig = Rig::new();
        rig.show(rows, json!({}));
        rig.ops();
        rig
    }

    fn focused(rows: &[&str]) -> Rig {
        let mut rig = Rig::shell(rows);
        rig.focus("a");
        rig.ops();
        rig
    }

    fn focus(&mut self, pane: &str) {
        let key = focus_key(&self.r.state, "t", pane);
        self.r.update(|_, tx| tx.focus(key, false));
        self.frames(3);
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.r.frame(1.0 / 60.0);
        }
    }

    fn message(&mut self, msg: Value) {
        self.r.update(|s, _| {
            apply_message(s, &msg);
        });
        self.frames(2);
    }

    fn show(&mut self, rows: &[&str], extra: Value) {
        let lines: Vec<Value> = (0..)
            .zip(rows)
            .map(|(i, t)| json!({"row": i, "runs": [run(t, "")]}))
            .collect();
        let mut frame =
            json!({"full": true, "cols": 40, "rows": 10, "cursor": [2, 0], "lines": lines});
        for (k, v) in extra.as_object().unwrap() {
            frame[k] = v.clone();
        }
        self.message(json!({"type": "terminal_output", "terminal": "t", "frame": frame}));
    }

    /// Everything sent since the last call.
    fn ops(&mut self) -> Vec<Value> {
        let mut ops = Vec::new();
        while let Ok(msg) = self.sent.recv_timeout(Duration::from_millis(60)) {
            let op = msg["op"].clone();
            if is_term_op(&op) {
                ops.push(op);
            }
        }
        ops
    }

    fn kinds(&mut self) -> Vec<String> {
        self.ops().iter().map(|op| get_str(op, "type")).collect()
    }

    /// What was typed into the shell since the last call, still base64.
    fn typed(&mut self) -> Vec<String> {
        let ops = self.ops();
        ops.iter()
            .filter(|op| op["type"] == "terminal_input")
            .map(|op| get_str(op, "data"))
            .collect()
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.r.key(KeyEvent { key, mods });
        self.frames(2);
    }

    /// Holds modifiers down for the pointer, as the host reports them.
    fn mods(&mut self, m: Mods) {
        self.r.physical_input(rune::PhysicalInput::Modifiers(m));
    }

    fn wheel(&mut self, x: f32, y: f32, dy: f32) {
        self.r.pointer_move(x, y);
        self.frames(1);
        let ev = WheelEvent::new(0.0, dy)
            .at(x, y)
            .phase(rune::GesturePhase::Moved);
        self.r.wheel_event(ev);
        self.frames(2);
    }

    /// Window position of a cell's middle, in pane "a".
    fn at(&self, col: u16, row: u16) -> (f32, f32) {
        let w = self.r.state.terminals.cell_w;
        (
            PAD + (f32::from(col) + 0.5) * w,
            PAD + (f32::from(row) + 0.5) * CELL_H,
        )
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.r.pointer_move(from.0, from.1);
        self.r.pointer_down(from.0, from.1);
        self.frames(1);
        self.r.pointer_move(to.0, to.1);
        self.frames(1);
        self.r.pointer_up(to.0, to.1);
        self.frames(2);
    }

    fn selected(&self) -> Option<String> {
        let term = &self.r.state.terminals.terms["t"];
        term.selection.as_ref().map(|s| s.text(term.screen.cols))
    }

    fn rect(&self, key: &str) -> Option<[f32; 4]> {
        let all = self.r.elements();
        let found = all
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key));
        found.map(|e| e.rect)
    }

    fn click(&mut self, key: &str) {
        self.r.click(key);
        self.frames(3);
    }
}

fn is_term_op(op: &Value) -> bool {
    let kind = get_str(op, "type");
    kind.ends_with("terminal") || kind == "terminal_input"
}

fn info(id: &str) -> Value {
    json!({"id": id, "target": {"project": "p"}, "title": "zsh", "cols": 80, "rows": 24})
}

fn b64(text: &str) -> String {
    keys::base64(text.as_bytes())
}

const NONE: Mods = Mods::NONE;
const CMD: Mods = Mods::CMD;
const SHIFT: Mods = Mods::SHIFT;
const CTRL: Mods = Mods::CTRL;

fn text(s: &str) -> Key {
    Key::Text(s.into())
}

/// A letter key as the platform sends it with Control held: `Text` on macOS, `Command` off it.
fn ctrl_chord(c: char) -> KeyEvent {
    if cfg!(target_os = "macos") {
        KeyEvent {
            key: text(&c.to_string()),
            mods: CTRL,
        }
    } else {
        let mods = Mods {
            ctrl: true,
            cmd: true,
            ..NONE
        };
        KeyEvent {
            key: Key::Command(c),
            mods,
        }
    }
}

/// Copy and paste as this platform spells them.
fn app_mods() -> Mods {
    if cfg!(target_os = "macos") {
        CMD
    } else {
        Mods {
            ctrl: true,
            shift: true,
            ..NONE
        }
    }
}

fn link_mods() -> Mods {
    if cfg!(target_os = "macos") { CMD } else { CTRL }
}

#[test]
fn mounting_sizes_then_watches_and_unmounting_stops() {
    let mut rig = Rig::new();
    let ops = rig.ops();
    let w = rig.r.state.terminals.cell_w;
    assert!(
        (7.0..9.0).contains(&w),
        "13 pt mono is about 7.8 wide, got {w}"
    );
    let cols = ((400.0 - 2.0 * PAD) / w).floor() as u64;
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert_eq!(
        ops[0],
        json!({"type": "resize_terminal", "terminal": "t", "cols": cols, "rows": 17})
    );
    assert_eq!(ops[1], json!({"type": "watch_terminal", "terminal": "t"}));
    rig.frames(30);
    assert!(rig.ops().is_empty());

    panes(&[]);
    rig.r.update(|_, _| {});
    rig.frames(3);
    assert_eq!(rig.kinds(), ["unwatch_terminal"]);
}

#[test]
fn a_size_is_sent_once_it_settles() {
    let mut rig = Rig::shell(&["$"]);
    for w in 401..430 {
        panes(&[("a", w as f32)]);
        rig.r.update(|_, _| {});
        rig.frames(1);
    }
    assert!(rig.ops().is_empty(), "nothing while the divider moves");
    rig.frames(20);
    let ops = rig.ops();
    assert_eq!(ops.len(), 1, "{ops:?}");
    let cols = ((429.0 - 2.0 * PAD) / rig.r.state.terminals.cell_w).floor() as u64;
    assert_eq!(ops[0]["cols"], cols);
    // A change that is not a whole cell is not a new size.
    panes(&[("a", 429.9)]);
    rig.r.update(|_, _| {});
    rig.frames(20);
    assert!(rig.ops().is_empty());
}

#[test]
fn zoom_counts_cells_in_view_points() {
    let mut rig = Rig::shell(&["$"]);
    let before = rig.r.state.terminals.cell_w;
    SCALE.set(1.25);
    rig.r.update(|_, _| {});
    rig.frames(20);
    let after = rig.r.state.terminals.cell_w;
    assert!((before - after).abs() < 0.1, "{before} {after}");
    // The pane is as wide as before in view points, and a fifth less tall.
    let ops = rig.ops();
    let size = ops
        .iter()
        .rfind(|op| op["type"] == "resize_terminal")
        .expect("a new size");
    assert_eq!(size["rows"], ((316.0 / 1.25 - 2.0 * PAD) / CELL_H) as u64);
}

#[test]
fn two_mounts_share_one_watch_and_the_focused_one_sizes() {
    let mut rig = Rig::shell(&["$"]);
    panes(&[("a", 400.0), ("b", 200.0)]);
    rig.r.update(|_, _| {});
    rig.frames(20);
    let ops = rig.ops();
    assert!(
        ops.iter().all(|op| op["type"] == "resize_terminal"),
        "{ops:?}"
    );
    rig.focus("a");
    rig.frames(20);
    let w = rig.r.state.terminals.cell_w;
    let ops = rig.ops();
    assert_eq!(ops.len(), 1, "{ops:?}");
    assert_eq!(ops[0]["cols"], ((400.0 - 2.0 * PAD) / w) as u64);
    // One of them going away keeps the other watched.
    panes(&[("b", 200.0)]);
    rig.r.update(|_, _| {});
    rig.frames(20);
    let ops = rig.ops();
    assert_eq!(ops.len(), 1, "{ops:?}");
    assert_eq!(ops[0]["cols"], ((200.0 - 2.0 * PAD) / w) as u64);
}

#[test]
fn a_new_connection_watches_again() {
    let mut rig = Rig::shell(&["$"]);
    rig.r.update(|s, _| reconnected(s));
    rig.frames(3);
    assert_eq!(rig.kinds(), ["resize_terminal", "watch_terminal"]);
}

#[test]
fn keys_reach_the_shell_and_cmd_stays_with_the_app() {
    let mut rig = Rig::focused(&["$ "]);
    rig.key(text("l"), NONE);
    rig.r.key(ctrl_chord('c'));
    rig.frames(2);
    rig.key(Key::Escape, NONE);
    rig.key(Key::Up, NONE);
    assert_eq!(
        rig.typed(),
        [b64("l"), b64("\x03"), b64("\x1b"), b64("\x1b[A")]
    );
    rig.show(&["$ "], json!({"app_cursor": true}));
    rig.key(Key::Up, NONE);
    assert_eq!(rig.typed(), [b64("\x1bOA")]);
    // A command shortcut is left for the app. Off macOS, `cmd` is just how Ctrl arrives, so the
    // app's shortcuts there are the ones with Shift.
    if cfg!(target_os = "macos") {
        rig.key(Key::Command('k'), CMD);
        assert!(rig.typed().is_empty());
    } else {
        let chord = Mods {
            ctrl: true,
            cmd: true,
            shift: true,
            ..NONE
        };
        rig.key(Key::Command('k'), chord);
        assert!(rig.typed().is_empty());
    }
}

#[test]
fn unfocused_terminals_get_no_keys() {
    let mut rig = Rig::shell(&["$ "]);
    rig.key(text("l"), NONE);
    assert!(rig.typed().is_empty());
}

#[test]
fn composed_text_is_sent_once_committed() {
    let mut rig = Rig::focused(&["$ "]);
    rig.r.ime(Ime::Preedit("にほ".into(), None, Vec::new()));
    rig.frames(2);
    assert_eq!(rig.r.state.terminals.preedit, "にほ");
    assert!(rig.typed().is_empty());
    rig.r.ime(Ime::Commit("日本".into()));
    rig.frames(2);
    assert_eq!(rig.typed(), [b64("日本")]);
    assert_eq!(rig.r.state.terminals.preedit, "");
}

#[test]
fn select_copy_paste() {
    let mut rig = Rig::focused(&["cargo test --lib", "ok"]);
    let (from, to) = (rig.at(6, 0), rig.at(1, 1));
    rig.drag((from.0 - 3.0, from.1), (to.0 + 3.0, to.1));
    assert_eq!(rig.selected().as_deref(), Some("test --lib\nok"));
    rig.key(Key::Command('c'), app_mods());
    let copied = rig.r.take_copy_request().expect("copied");
    assert_eq!(copied.content().text(), "test --lib\nok");
    assert!(rig.typed().is_empty(), "copying is not ^C");

    rig.show(&["$ "], json!({"bracketed_paste": true}));
    rig.key(Key::Command('v'), app_mods());
    let asked = rig.r.take_clipboard_read_requests();
    assert_eq!(asked.len(), 1);
    rig.r
        .complete_clipboard_read(asked[0].id, rune::ClipboardContent::new("a\nb"));
    rig.frames(2);
    assert_eq!(rig.typed(), [b64("\x1b[200~a\rb\x1b[201~")]);
}

#[test]
fn clicks_select_words_and_lines_and_typing_lets_go() {
    let mut rig = Rig::focused(&["cargo test --lib", "ok"]);
    let (x, y) = rig.at(7, 0);
    rig.r.pointer_move(x, y);
    for want in [None, Some("test"), Some("cargo test --lib")] {
        rig.r.pointer_down(x, y);
        rig.r.pointer_up(x, y);
        rig.frames(2);
        assert_eq!(rig.selected().as_deref(), want);
    }
    rig.key(text("x"), NONE);
    assert_eq!(rig.selected(), None);
}

#[test]
fn a_large_paste_goes_in_parts() {
    let mut rig = Rig::focused(&["$ "]);
    let text = "x".repeat(INPUT_CHUNK * 2 + 5);
    rig.r.update(|s, _| {
        input(s, "t", text.as_bytes());
    });
    let typed = rig.typed();
    assert_eq!(typed.len(), 3);
    assert_eq!(typed[2], b64("xxxxx"));
}

#[test]
fn the_wheel_scrolls_back_and_there_is_a_way_home() {
    let mut rig = Rig::focused(&["$ "]);
    let (x, y) = rig.at(3, 3);
    rig.wheel(x, y, CELL_H * 3.0);
    assert!(rig.ops().is_empty(), "no scrollback yet");

    rig.show(&["$ "], json!({"scrollback": 50}));
    rig.wheel(x, y, CELL_H * 3.0);
    let ops = rig.ops();
    assert_eq!(
        ops.last().unwrap(),
        &json!({"type": "scroll_terminal", "terminal": "t", "lines": 3})
    );
    assert!(rig.rect("term/a/t/live").is_none());

    // The daemon keeps the place while output arrives, so its number is the one to go on from.
    rig.show(&["old"], json!({"scrollback": 54, "scroll": 7}));
    rig.frames(30);
    rig.key(Key::PageUp, SHIFT);
    assert_eq!(rig.ops().last().unwrap()["lines"], 16);
    rig.show(&["old"], json!({"scrollback": 54, "scroll": 16}));
    rig.frames(10);
    rig.click("term/a/t/live");
    assert_eq!(rig.ops().last().unwrap()["lines"], 0);

    // Typing goes home too.
    rig.show(&["old"], json!({"scrollback": 54, "scroll": 0}));
    rig.frames(30);
    rig.key(Key::PageUp, SHIFT);
    rig.show(&["old"], json!({"scrollback": 54, "scroll": 9}));
    rig.ops();
    rig.key(text("a"), NONE);
    let kinds = rig.kinds();
    assert!(
        kinds.contains(&"terminal_input".into()) && kinds.contains(&"scroll_terminal".into()),
        "{kinds:?}"
    );
}

#[test]
fn dragging_past_the_top_scrolls_along() {
    let mut rig = Rig::focused(&["one", "two", "three"]);
    rig.show(&["one", "two", "three"], json!({"scrollback": 50}));
    rig.ops();
    let (x, y) = rig.at(2, 1);
    rig.r.pointer_move(x, y);
    rig.r.pointer_down(x, y);
    rig.frames(1);
    rig.r.pointer_move(x, -20.0);
    rig.frames(30);
    rig.r.pointer_up(x, -20.0);
    rig.frames(2);
    let scrolls = rig.ops();
    assert!(scrolls.len() > 3, "keeps scrolling while held: {scrolls:?}");
    assert!(scrolls.iter().all(|op| op["type"] == "scroll_terminal"));
}

#[test]
fn links_show_and_open_only_with_the_modifier() {
    let mut rig = Rig::focused(&["see https://a.io now"]);
    let (x, y) = rig.at(6, 0);
    rig.r.pointer_move(x, y);
    rig.frames(2);
    assert!(rig.r.state.terminals.link.is_none());
    rig.mods(link_mods());
    rig.r.pointer_move(x + 1.0, y);
    rig.frames(2);
    assert!(rig.r.state.terminals.link.is_some());
    assert!(rig.rect("term/a/t/link/0").is_some());
    let (away, _) = rig.at(1, 0);
    rig.r.pointer_move(away, y);
    rig.frames(2);
    assert!(rig.r.state.terminals.link.is_none());
    rig.mods(NONE);
}

#[test]
fn an_ended_shell_restarts_in_place_and_closes() {
    let mut rig = Rig::focused(&["bye"]);
    let mut ended = info("t");
    ended["exit_code"] = json!(3);
    rig.r.update(|s, _| sync(s, &[ended]));
    rig.frames(3);
    let all = rig.r.elements();
    let label = all
        .iter()
        .find(|e| e.key.as_deref() == Some("term/a/t/ended-label"));
    assert_eq!(
        label.unwrap().text.as_deref(),
        Some("Shell ended with exit code 3")
    );
    rig.key(text("x"), NONE);
    assert!(rig.typed().is_empty(), "nobody is listening");
    let close = rig.rect("term/a/t/close").unwrap();
    assert!(close[0] + close[2] <= 400.0, "inside the pane: {close:?}");

    rig.click("term/a/t/restart");
    let reqs: Vec<Value> =
        std::iter::from_fn(|| rig.sent.recv_timeout(Duration::from_millis(60)).ok())
            .filter(|r| is_term_op(&r["op"]))
            .collect();
    let kinds: Vec<_> = reqs
        .iter()
        .map(|r| r["op"]["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["close_terminal", "open_terminal"]);
    assert_eq!(reqs[1]["op"]["target"], json!({"project": "p"}));
    assert_eq!(reqs[1]["op"]["rows"], 17);

    rig.message(json!({"type": "terminal", "req_id": reqs[1]["req_id"], "terminal": info("t2")}));
    rig.frames(5);
    assert_eq!(current_id(&rig.r.state, "t"), "t2");
    assert!(rig.rect("term/a/t2").is_some());
    assert!(
        rig.ops()
            .iter()
            .any(|op| *op == json!({"type": "watch_terminal", "terminal": "t2"}))
    );
    rig.key(text("x"), NONE);
    assert_eq!(rig.typed(), [b64("x")], "the new shell has the keyboard");
}

#[test]
fn a_refused_request_says_why() {
    let mut rig = Rig::new();
    let req = rig
        .r
        .state
        .pending
        .iter()
        .find(|(_, (kind, _))| kind == "term_watch");
    let req = req.expect("asked to watch").0.clone();
    rig.message(
        json!({"type": "error", "req_id": req, "code": "not_found", "message": "no such terminal"}),
    );
    let term = &rig.r.state.terminals.terms["t"];
    assert!(term.ended);
    assert_eq!(term.error, "no such terminal");
    assert_eq!(rig.r.state.error_note, "");
}

#[test]
fn nothing_happens_while_nothing_changes() {
    let mut rig = Rig::focused(&["$ "]);
    rig.r.check_live_only(false);
    // Rune shapes newly added text over a few frames (slower in debug builds); let that settle.
    for _ in 0..300 {
        if !rig.r.animating() {
            break;
        }
        rig.frames(1);
    }
    assert!(!rig.r.animating(), "the terminal settles");
    let before = rig.r.stats.commits;
    let busy = (0..120).filter(|_| rig.r.frame(1.0 / 60.0)).count();
    assert_eq!(rig.r.stats.commits, before, "no commits at rest");
    assert_eq!(busy, 0, "no frames at rest, so no blinking either");
    // Nor for a terminal nobody looks at.
    let frame = json!({"type": "terminal_output", "terminal": "other", "frame": {}});
    assert!(!apply_message(&mut rig.r.state, &frame));
}

#[test]
fn mounted_beside_a_sidebar_it_fits_the_rest() {
    let mut rig = Rig::with_sidebar(260.0);
    let ops = rig.ops();
    let rect = rig.rect("term/a/t").expect("mounted");
    assert_eq!(
        rect,
        [260.0, 0.0, 640.0, 316.0],
        "the view stays inside the window"
    );
    let w = rig.r.state.terminals.cell_w;
    let cols = ((640.0 - 2.0 * PAD) / w).floor() as u64;
    let size = ops
        .iter()
        .find(|op| op["type"] == "resize_terminal")
        .expect("resize");
    assert_eq!(size["cols"], cols);
}

#[test]
fn terminal_focus_keeps_escape_and_app_shortcuts_work() {
    let mut rig = Rig::focused(&["$ "]);
    rig.r.update(|s, tx| {
        let ev = KeyEvent {
            key: Key::Escape,
            mods: NONE,
        };
        assert!(
            !crate::root_preview_key(s, &ev, tx),
            "Escape is the shell's"
        );
    });
    rig.key(Key::Escape, NONE);
    assert_eq!(rig.typed(), [b64("\x1b")]);
    // A command key never types into the shell.
    if cfg!(target_os = "macos") {
        rig.key(Key::Command('t'), CMD);
    } else {
        let chord = Mods {
            ctrl: true,
            cmd: true,
            shift: true,
            ..NONE
        };
        rig.key(Key::Command('t'), chord);
    }
    assert!(rig.typed().is_empty());
}

/// `cargo test --release flood -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn flood() {
    let (cols, rows) = (160, 50);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    for (name, one_row) in [("every row changes", false), ("one row changes", true)] {
        let mut s = demo_state();
        scenes::tui(&mut s);
        let mut r = Runtime::new(s, crate::view, (1700.0, 1000.0), env);
        r.poll = Some(poll);
        (0..10).for_each(|_| _ = r.frame(1.0 / 60.0));
        let mut times = Vec::new();
        for tick in 0..400 {
            let mut lines: Vec<Value> = (0..)
                .zip(dense(cols, rows, tick))
                .map(|(row, runs)| json!({"row": row, "runs": runs}))
                .collect();
            if one_row && tick > 0 {
                lines = vec![lines.swap_remove(3)];
            }
            let frame = json!({"full": !one_row || tick == 0, "cols": cols, "rows": rows,
                "cursor": [tick % 100, 3], "lines": lines});
            let msg =
                json!({"type": "terminal_output", "terminal": "demo", "frame": frame}).to_string();
            let start = Instant::now();
            let msg: Value = serde_json::from_str(&msg).unwrap();
            let parsed = start.elapsed();
            let fold_start = Instant::now();
            r.update(|s, _| _ = apply_message(s, &msg));
            let folded = fold_start.elapsed();
            let commit_start = Instant::now();
            r.frame(1.0 / 60.0);
            let committed = commit_start.elapsed();
            times.push((start.elapsed(), parsed, folded + committed, committed));
        }
        // (total, parse, fold+commit, commit)
        let mut all: Vec<_> = times.split_off(20);
        all.sort_by_key(|x| x.3);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let commit_p50 = ms(all[all.len() / 2].3);
        let commit_p95 = ms(all[(all.len() - 1) * 95 / 100].3);
        let commit_max = ms(all[all.len() - 1].3);
        let total_p50 = {
            let mut t: Vec<_> = all.iter().map(|x| x.0).collect();
            t.sort();
            ms(t[t.len() / 2])
        };
        let parse_p50 = {
            let mut t: Vec<_> = all.iter().map(|x| x.1).collect();
            t.sort();
            ms(t[t.len() / 2])
        };
        println!(
            "{name}: {cols}x{rows}, commit p50 {commit_p50:.2} p95 {commit_p95:.2} max {commit_max:.2} ms; total p50 {total_p50:.2} ms (parse {parse_p50:.2})",
        );
    }
}
