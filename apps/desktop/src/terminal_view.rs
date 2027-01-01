//! A shell the daemon runs, drawn from the frames it sends. [`view`] can be mounted at any size,
//! in several places at once; the daemon is asked for output only while one of them is.
//!
//! Hosts: `view` to show a terminal, [`focus_key`] to focus it, [`sync`] with every terminal list
//! the daemon sends, and [`current_id`] because Restart puts a new shell in the old one's place.

mod keys;
mod paint;
pub(crate) mod scenes;
mod screen;
#[cfg(test)]
mod tests;

use crate::*;
use paint::{Inks, Look, run_style};
use rune::{Cursor, Drag, Ime, ImePurpose, OptionAsAlt, Phase, Spring, WakeKey, WheelEvent, grid};
use screen::{LinkCells, Screen, Selection};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// Space around the cells.
const PAD: f32 = 8.0;
/// A new size is sent once it has held this long, so dragging a divider is one resize.
const SETTLE: f64 = 0.12;
const RESIZE_WAKE: WakeKey = WakeKey::new(0x7465_726d);
/// Characters measured to learn the width of one.
const PROBE: usize = 64;
/// Raw bytes per input message; a large paste is several.
const INPUT_CHUNK: usize = 48 * 1024;

#[derive(Default)]
pub(crate) struct Terminals {
    terms: HashMap<String, Term>,
    /// Ended shells that were restarted, to the shell that took their place.
    replaced: HashMap<String, String>,
    /// Width of one character at the current font and size; 0 until measured.
    cell_w: f32,
    look: RefCell<Option<Rc<Look>>>,
    /// The terminal and pane with the keyboard.
    focused: Option<(String, String)>,
    /// Takes the keyboard once it is mounted: it replaces a shell that had it.
    focus_next: Option<String>,
    /// What the input method is composing.
    preedit: String,
    /// The link under the pointer while the modifier is held.
    link: Option<Link>,
    /// Fills the window in snapshot scenes.
    pub scene: Option<String>,
}

#[derive(PartialEq)]
struct Link {
    terminal: String,
    pane: String,
    cells: LinkCells,
}

#[derive(Default)]
struct Term {
    /// Where the shell runs, to start another one there.
    target: serde_json::Value,
    ended: bool,
    exit_code: Option<i64>,
    /// Why the last request failed.
    error: String,
    /// A frame arrived since this connection watches.
    live: bool,
    watched: bool,
    screen: Screen,
    panes: Vec<Pane>,
    /// The size last asked for, and when to ask for a new one.
    asked: (u16, u16),
    resize_at: Option<f64>,
    /// Lines above the live screen the user wants and the daemon was told, and when.
    scroll: u32,
    scroll_sent: u32,
    scrolled_at: f64,
    /// Scrolled distance that is not yet a whole line.
    wheel: f32,
    selection: Option<Selection>,
}

/// One place a terminal is mounted. The last one resized or focused decides the shell's size.
struct Pane {
    key: String,
    size: [f32; 2],
}

// ---------------------------------------------------------------- daemon

/// The terminal shown for `id`: itself, or what replaced it.
pub(crate) fn current_id<'a>(s: &'a State, mut id: &'a str) -> &'a str {
    while let Some(next) = s.terminals.replaced.get(id) {
        id = next;
    }
    id
}

/// Key of the element to `Tx::focus`.
pub(crate) fn focus_key(s: &State, id: &str, pane: &str) -> String {
    format!("term/{pane}/{}", current_id(s, id))
}

/// A terminal has the keyboard, so keys like Escape are the shell's.
pub(crate) fn has_focus(s: &State) -> bool {
    s.terminals.focused.is_some()
}

fn set_info(s: &mut State, info: &serde_json::Value) {
    let term = s.terminals.terms.entry(get_str(info, "id")).or_default();
    term.target = get(info, "target").clone();
    term.exit_code = get(info, "exit_code").as_i64();
    term.ended = term.exit_code.is_some();
}

/// Take a complete list of terminals (`Work.terminals`). One that is missing is gone.
pub(crate) fn sync(s: &mut State, list: &[serde_json::Value]) {
    for info in list {
        set_info(s, info);
    }
    s.terminals.terms.retain(|id, term| {
        let listed = list.iter().any(|t| get(t, "id").as_str() == Some(id));
        term.ended |= !listed;
        listed || !term.panes.is_empty()
    });
}

/// Fold a `terminal` or `terminal_output` message. Returns whether the view changed.
pub(crate) fn handle(s: &mut State, msg: &serde_json::Value) -> bool {
    let Some(info) = msg.get("terminal") else {
        return false;
    };
    if let Some(id) = info.as_str() {
        let Some(term) = s.terminals.terms.get_mut(id) else {
            return false;
        };
        term.screen.apply(get(msg, "frame"));
        term.live = true;
        let screen = &term.screen;
        if term.selection.as_mut().is_some_and(|sel| !sel.keep(screen)) {
            term.selection = None;
        }
        return !term.panes.is_empty();
    }
    set_info(s, info);
    let req = get_str(msg, "req_id");
    let asked = s.pending.get(&req).cloned();
    if let Some((kind, old)) = asked
        && matches!(kind.as_str(), "term_open" | "term_new" | "term_tab")
    {
        s.pending.remove(&req);
        let id = get_str(info, "id");
        match kind.as_str() {
            "term_tab" => {
                panes::assign_terminal(s, &old, &id);
            }
            _ => {
                s.terminals.focus_next = Some(id.clone());
                if !old.is_empty() {
                    s.terminals.replaced.insert(old, id);
                }
            }
        }
    }
    true
}

#[cfg(test)]
/// Put a terminal of `target` into the state, as a `Terminal` reply would.
pub(crate) fn set_info_for_test(s: &mut State, id: &str, target: serde_json::Value) {
    let mut info = json!({"id": id, "target": target, "title": "shell", "cols": 80, "rows": 24});
    if let Some(obj) = info.as_object_mut() {
        obj.insert("exit_code".into(), serde_json::Value::Null);
    }
    set_info(s, &info);
}

/// A terminal opened in `target` (its wire `WorkTarget` JSON), if there is one.
pub(crate) fn for_target(s: &State, target: &serde_json::Value) -> Option<String> {
    let same = |t: &&Term| t.target == *target;
    s.terminals
        .terms
        .iter()
        .filter(|(_, t)| t.target == *target && !t.ended)
        .chain(s.terminals.terms.iter().filter(|(_, t)| same(t)))
        .map(|(id, _)| id.clone())
        .next()
}

/// Start a new shell in `target`; the daemon's `Terminal` reply adds it.
pub(crate) fn open_target(s: &mut State, target: serde_json::Value) {
    let req = s.next_req();
    let op = json!({"type": "open_terminal", "target": target, "cols": 80, "rows": 24});
    if send_op_with_id(s, req.clone(), op) {
        s.pending.insert(req, ("term_new".into(), String::new()));
    }
}

/// Start a shell for a pane tab `tab`; its reply gives that tab its terminal id.
pub(crate) fn request_open_tab(s: &mut State, target: serde_json::Value, tab: &str) {
    let req = s.next_req();
    let op = json!({"type": "open_terminal", "target": target, "cols": 80, "rows": 24});
    if send_op_with_id(s, req.clone(), op) {
        s.pending.insert(req, ("term_tab".into(), tab.to_string()));
    }
}

/// A request of this module failed.
pub(crate) fn failed(s: &mut State, kind: &str, id: &str, why: &str) {
    if let Some(term) = s.terminals.terms.get_mut(id) {
        term.error = why.to_string();
        // Nothing to watch: the shell is gone.
        term.ended |= kind == "term_watch";
    }
}

/// A new connection knows nothing of what the last one watched.
pub(crate) fn reconnected(s: &mut State) {
    for term in s.terminals.terms.values_mut() {
        (term.watched, term.live) = (false, false);
        (term.asked, term.scroll, term.scroll_sent) = ((0, 0), 0, 0);
        term.resize_at = Some(0.0);
    }
}

fn request(s: &mut State, kind: &str, id: &str, op: serde_json::Value) {
    let req = s.next_req();
    if send_op_with_id(s, req.clone(), op) {
        s.pending.insert(req, (kind.into(), id.into()));
    }
}

/// Bring the daemon in line with what is mounted: who is watched, the size, the scroll place.
pub(crate) fn tick(s: &mut State, t: f64, tx: &mut Tx) {
    if !s.connected || s.terminals.terms.is_empty() {
        return;
    }
    let cell = cell(s);
    let mut ops = Vec::new();
    for (id, term) in &mut s.terminals.terms {
        let mounted = !term.panes.is_empty();
        // The newest pane with a measured size decides the shell's size.
        let size = mounted
            .then(|| term.panes.iter().rev().find_map(|p| cells(p.size, cell)))
            .flatten();
        if let (Some(at), Some(size)) = (
            term.resize_at.filter(|_| !term.ended),
            size.filter(|_| !term.ended),
        ) {
            if t < at {
                tx.wake_at_key(RESIZE_WAKE, at);
            } else {
                term.resize_at = None;
                if size != term.asked {
                    term.asked = size;
                    let op = json!({"type": "resize_terminal", "terminal": id, "cols": size.0, "rows": size.1});
                    ops.push(("term_size", id.clone(), op));
                }
            }
        } else if size.is_none() {
            term.resize_at = None;
        }
        // A pane waits for its measured size, so the first frame from the daemon already fits.
        let watch = mounted && size.is_some();
        if watch != term.watched {
            term.watched = watch;
            let (kind, op) = if watch {
                ("term_watch", "watch_terminal")
            } else {
                // The text stays for a quick return; what it was drawn as need not.
                term.screen.lines.iter().for_each(|l| l.forget());
                ("term_unwatch", "unwatch_terminal")
            };
            ops.push((kind, id.clone(), json!({"type": op, "terminal": id})));
        }
        if term.scroll != term.scroll_sent {
            term.scroll_sent = term.scroll;
            let op = json!({"type": "scroll_terminal", "terminal": id, "lines": term.scroll});
            ops.push(("term_scroll", id.clone(), op));
        }
    }
    for (kind, id, op) in ops {
        request(s, kind, &id, op);
    }
}

/// Type bytes into the shell. Returns whether the view changed: typing goes back to the live
/// screen and drops the selection.
fn input(s: &mut State, id: &str, bytes: &[u8]) -> bool {
    let usable = s.connected && s.terminals.terms.get(id).is_some_and(|t| !t.ended);
    if !usable || bytes.is_empty() {
        return false;
    }
    for chunk in bytes.chunks(INPUT_CHUNK) {
        send_op(
            s,
            json!({"type": "terminal_input", "terminal": id, "data": keys::base64(chunk)}),
        );
    }
    s.terminals.terms.get_mut(id).is_some_and(|term| {
        term.scroll = 0;
        term.selection.take().is_some() || term.scroll_sent != 0
    })
}

fn restart(s: &mut State, id: &str) {
    let Some(term) = s.terminals.terms.get_mut(id) else {
        return;
    };
    term.error.clear();
    let (cols, rows) = match term.asked {
        (0, 0) => (80, 24),
        size => size,
    };
    let op = json!({"type": "open_terminal", "target": term.target, "cols": cols, "rows": rows});
    send_op(s, json!({"type": "close_terminal", "terminal": id}));
    request(s, "term_open", id, op);
}

fn close(s: &mut State, id: &str) {
    request(
        s,
        "term_close",
        id,
        json!({"type": "close_terminal", "terminal": id}),
    );
}

// ---------------------------------------------------------------- input

fn cell(s: &State) -> [f32; 2] {
    [s.terminals.cell_w, (font().size * 1.3).round()]
}

fn font() -> TextStyle {
    TextStyle::new(13.0 * theme::text_scale(), 400.0).mono()
}

/// How many cells fit a pane.
fn cells(size: [f32; 2], cell: [f32; 2]) -> Option<(u16, u16)> {
    let fit = |i: usize| ((size[i] - 2.0 * PAD) / cell[i]).floor();
    (cell[0] > 0.0 && fit(0) >= 1.0 && fit(1) >= 1.0).then(|| (fit(0) as u16, fit(1) as u16))
}

fn link_modifier(m: rune::Mods) -> bool {
    if cfg!(target_os = "macos") {
        m.cmd
    } else {
        m.ctrl
    }
}

fn copy(s: &State, id: &str, tx: &mut Tx) -> bool {
    let term = s.terminals.terms.get(id);
    let text = term.and_then(|t| Some(t.selection.as_ref()?.text(t.screen.cols)));
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return false;
    };
    tx.copy(text);
    true
}

fn paste(id: &str, tx: &mut Tx) {
    let id = id.to_string();
    tx.read_clipboard(move |s: &mut State, content, tx| {
        let bracketed = s
            .terminals
            .terms
            .get(&id)
            .is_some_and(|t| t.screen.bracketed_paste);
        if !content.text().is_empty() {
            let bytes = keys::paste(content.text(), bracketed);
            if input(s, &id, &bytes) {
                return;
            }
        }
        tx.live_only();
    });
}

fn on_key(s: &mut State, id: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mac = cfg!(target_os = "macos");
    let m = ev.mods;
    // Copy and paste: Cmd on macOS, Ctrl+Shift elsewhere, where Shift+Insert pastes too.
    let app_chord = if mac {
        m.cmd && !m.ctrl && !m.alt && !m.shift
    } else {
        (m.ctrl || m.cmd) && m.shift && !m.alt
    };
    if app_chord && ev.is_command('c') && copy(s, id, tx) {
        tx.live_only();
        return true;
    }
    if (app_chord && ev.is_command('v')) || (!mac && m.shift && !m.ctrl && ev.key == Key::Insert) {
        paste(id, tx);
        tx.live_only();
        return true;
    }
    let Some(term) = s.terminals.terms.get_mut(id) else {
        return false;
    };
    // Shift turns the paging keys to the scrollback, where there is one.
    if m.shift && !m.ctrl && !m.alt && !m.cmd && term.screen.scrollback > 0 {
        let page = i64::from(term.screen.rows.max(2)) - 1;
        let lines = match ev.key {
            Key::PageUp => page,
            Key::PageDown => -page,
            Key::Home => i64::from(u32::MAX),
            Key::End => -i64::from(u32::MAX),
            _ => 0,
        };
        if lines != 0 {
            scroll_by(term, lines, tx);
            return true;
        }
    }
    let app_cursor = term.screen.app_cursor;
    let Some(bytes) = keys::encode(ev, tx.key_base(), app_cursor, mac) else {
        return false;
    };
    if !input(s, id, &bytes) {
        tx.live_only();
    }
    true
}

/// Text from an input method: composed characters, dictation, the emoji picker.
pub(crate) fn on_ime(s: &mut State, ime: &Ime, _tx: &mut Tx) -> bool {
    let Some((id, _)) = s.terminals.focused.clone() else {
        return false;
    };
    match ime {
        Ime::Preedit(text, ..) => s.terminals.preedit = text.clone(),
        Ime::Commit(text) => {
            s.terminals.preedit.clear();
            input(s, &id, text.as_bytes());
        }
        _ => s.terminals.preedit.clear(),
    }
    true
}

/// Move through the scrollback, up for positive `lines`. The daemon's frame shows the result.
fn scroll_by(term: &mut Term, lines: i64, tx: &mut Tx) {
    // While frames are on their way, go on from where the user already is.
    if tx.clock() - term.scrolled_at > 0.3 {
        term.scroll = term.screen.scroll;
        term.scroll_sent = term.scroll;
    }
    term.scrolled_at = tx.clock();
    let max = i64::from(term.screen.scrollback);
    term.scroll = (i64::from(term.scroll) + lines).clamp(0, max) as u32;
    tx.live_only();
    tx.request_poll();
}

fn on_wheel(s: &mut State, id: &str, ev: WheelEvent, tx: &mut Tx) -> bool {
    let cell_h = cell(s)[1];
    let Some(term) = s.terminals.terms.get_mut(id) else {
        return false;
    };
    // The terminal keeps the wheel even at the live screen, so nothing outside scrolls.
    if term.ended {
        return false;
    }
    if term.screen.scrollback == 0 {
        return true;
    }
    term.wheel += ev.dy / cell_h;
    let lines = term.wheel.trunc();
    term.wheel -= lines;
    tx.live_only();
    if lines != 0.0 {
        scroll_by(term, lines as i64, tx);
    }
    true
}

/// A point in a pane as a row, counted from the top one, and a column, both fractional.
fn place(s: &State, id: &str, x: f32, y: f32) -> (f32, f32) {
    let [w, h] = cell(s);
    let up = s
        .terminals
        .terms
        .get(id)
        .map_or(0.0, |t| hidden_above(t, h));
    ((y - PAD + up) / h, (x - PAD) / w.max(1.0))
}

fn link_under(s: &State, id: &str, x: f32, y: f32) -> Option<(String, LinkCells)> {
    let (row, col) = place(s, id, x, y);
    let screen = &s.terminals.terms.get(id)?.screen;
    (row >= 0.0 && col >= 0.0).then(|| screen.link_at(row as usize, col as u16))?
}

fn on_drag(s: &mut State, id: &str, d: &mut Drag, tx: &mut Tx) {
    let (row, col) = place(s, id, d.x, d.y);
    if d.phase == Phase::Down
        && link_modifier(d.press_mods)
        && let Some((url, _)) = link_under(s, id, d.x, d.y)
    {
        links::open(s, tx, &url);
        return;
    }
    let Some(term) = s.terminals.terms.get_mut(id) else {
        return;
    };
    let screen = &term.screen;
    let line = screen.top() + row.floor().clamp(0.0, f32::from(screen.rows.max(1) - 1)) as i64;
    match d.phase {
        Phase::Down => match &mut term.selection {
            Some(sel) if d.press_mods.shift => sel.extend(screen, line, col),
            sel => *sel = Some(Selection::start(screen, line, col, d.clicks)),
        },
        Phase::Move => {
            if let Some(sel) = &mut term.selection {
                sel.extend(screen, line, col);
            }
            // Past an edge the view scrolls along, faster further out.
            let rows = f32::from(screen.rows);
            let past = if row < 0.0 {
                (-row).ceil()
            } else {
                -(row - rows).ceil().max(0.0)
            };
            if past != 0.0 && screen.scrollback > 0 {
                scroll_by(term, past.clamp(-5.0, 5.0) as i64, tx);
                tx.drag_repeat_after(Duration::from_millis(50));
            }
        }
        _ => {
            if term.selection.as_ref().is_some_and(Selection::is_empty) {
                term.selection = None;
            }
        }
    }
}

fn on_pointer(s: &mut State, id: &str, pane: &str, at: Option<PointerEvent>, tx: &mut Tx) {
    let link = at
        .filter(|_| link_modifier(tx.mods()))
        .and_then(|p| link_under(s, id, p.x, p.y))
        .map(|(_, cells)| Link {
            terminal: id.into(),
            pane: pane.into(),
            cells,
        });
    if link == s.terminals.link {
        tx.live_only();
    }
    s.terminals.link = link;
}

// ---------------------------------------------------------------- mounting

fn mounted(s: &mut State, id: &str, pane: &str, tx: &mut Tx) {
    if s.terminals.focus_next.take_if(|next| next == id).is_some() {
        tx.focus(focus_key(s, id, pane), false);
    }
    let term = s.terminals.terms.entry(id.into()).or_default();
    term.panes.push(Pane {
        key: pane.into(),
        size: [0.0; 2],
    });
}

fn unmounted(s: &mut State, id: &str, pane: &str) {
    let t = &mut s.terminals;
    if let Some(term) = t.terms.get_mut(id)
        && let Some(i) = term.panes.iter().position(|p| p.key == pane)
    {
        term.panes.remove(i);
        // The size of whichever is left counts now.
        term.resize_at = Some(0.0);
    }
    focus_changed(s, id, pane, false);
}

fn resized(s: &mut State, id: &str, pane: &str, size: [f32; 2], tx: &mut Tx) {
    let Some(term) = s.terminals.terms.get_mut(id) else {
        return;
    };
    let first = term.asked == (0, 0);
    term.resize_at = Some(tx.clock() + if first { 0.0 } else { SETTLE });
    if let Some(i) = term.panes.iter().position(|p| p.key == pane) {
        let mut p = term.panes.remove(i);
        p.size = size;
        term.panes.push(p);
    }
    tx.request_poll();
}

fn measured(s: &mut State, width: f32, tx: &mut Tx) {
    let w = width / PROBE as f32;
    if (w - s.terminals.cell_w).abs() < 0.001 {
        tx.live_only();
        return;
    }
    s.terminals.cell_w = w;
    for term in s.terminals.terms.values_mut() {
        term.resize_at = Some(tx.clock());
    }
    tx.request_poll();
}

fn focus_changed(s: &mut State, id: &str, pane: &str, focused: bool) {
    let t = &mut s.terminals;
    if !focused {
        if t.focused.as_ref().is_some_and(|f| f.0 == id && f.1 == pane) {
            t.focused = None;
            t.preedit.clear();
        }
        return;
    }
    t.focused = Some((id.into(), pane.into()));
    if let Some(term) = t.terms.get_mut(id)
        && let Some(i) = term.panes.iter().position(|p| p.key == pane)
    {
        let p = term.panes.remove(i);
        term.panes.push(p);
        // Another client may have resized it meanwhile.
        if (term.screen.cols, term.screen.rows) != term.asked {
            term.asked = (0, 0);
        }
        term.resize_at = Some(0.0);
    }
}

// ---------------------------------------------------------------- view

fn look(s: &State) -> Rc<Look> {
    let (cell, made_for) = (cell(s), (theme::active_theme(), s.appearance_gen));
    let mut kept = s.terminals.look.borrow_mut();
    if let Some(look) = &*kept
        && look.cell == cell
        && look.made_for == made_for
    {
        return look.clone();
    }
    let rev = kept.as_ref().map_or(1, |l| l.rev + 1);
    let look = Rc::new(Look {
        rev,
        style: font().lh(cell[1]),
        cell,
        ink: Inks::new(made_for.0),
        made_for,
    });
    *kept = Some(look.clone());
    look
}

/// An ended shell has a bar under it: move its last lines above that.
fn hidden_above(term: &Term, cell_h: f32) -> f32 {
    let Some(pane) = term.panes.last().filter(|_| term.ended) else {
        return 0.0;
    };
    let used = term.screen.lines.iter().rposition(|l| !l.is_blank());
    let room = pane.size[1] - BAR_H - PAD;
    (used.map_or(0.0, |i| (i + 1) as f32 * cell_h) + PAD - room).max(0.0)
}

const BAR_H: f32 = 48.0;

/// A terminal filling its parent. `pane` tells apart the places that show the same one.
pub(crate) fn view(s: &State, id: &str, pane: &str) -> El {
    let key = focus_key(s, id, pane);
    let id: Rc<str> = current_id(s, id).into();
    let pane: Rc<str> = pane.into();
    let look = look(s);
    let t = &s.terminals;
    let term = t.terms.get(&*id);
    let focused = t
        .focused
        .as_ref()
        .is_some_and(|f| *f.0 == *id && *f.1 == *pane);
    let link = t
        .link
        .as_ref()
        .filter(|l| *l.terminal == *id && *l.pane == *pane);

    // A copy of the ids for each handler.
    let on = |f: fn(&mut State, &str, &str, &mut Tx)| {
        let (id, pane) = (id.clone(), pane.clone());
        move |s: &mut State, tx: &mut Tx| f(s, &id, &pane, tx)
    };
    let ids = || (id.clone(), pane.clone());
    let (k, _) = ids();
    let (d, _) = ids();
    let (w, _) = ids();
    let (m, mp) = ids();
    let (h, hp) = ids();
    let (f, fp) = ids();
    let (r, rp) = ids();
    let mut root = el()
        .key(key.clone())
        .w_full()
        .h_full()
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .fill(look.ink.back)
        .clip_rounded(0.0)
        // Cells move at once, never on a spring.
        .motion(Spring::NONE)
        .cursor(if link.is_some() {
            Cursor::Pointer
        } else {
            Cursor::Text
        })
        .label("Terminal")
        .focusable(true)
        .no_focus_ring()
        .on_mount(on(mounted))
        .on_unmount(on(|s, id, pane, tx| {
            unmounted(s, id, pane);
            tx.request_poll();
        }))
        .on_layout_tx(move |s: &mut State, [_, _, w, h], tx| resized(s, &r, &rp, [w, h], tx))
        .on_focus_change(move |s: &mut State, on, tx| {
            focus_changed(s, &f, &fp, on);
            tx.request_poll();
        })
        .on_key(move |s: &mut State, ev, tx| on_key(s, &k, ev, tx))
        .on_wheel(move |s: &mut State, ev, tx| on_wheel(s, &w, ev, tx))
        .on_drag(move |s: &mut State, drag, tx| on_drag(s, &d, drag, tx))
        .on_pointer_move_local(move |s: &mut State, at, tx| on_pointer(s, &m, &mp, Some(at), tx))
        .on_hover_change(move |s: &mut State, inside, tx| {
            if !inside {
                on_pointer(s, &h, &hp, None, tx);
            } else {
                tx.live_only();
            }
        })
        .child(
            // Never seen: its width tells how wide a character is.
            text("0".repeat(PROBE))
                .key(format!("{key}/probe"))
                .font(look.style)
                .pin(Some(0.0), Some(0.0), None, None)
                .opacity(0.0)
                .on_layout_tx(|s: &mut State, [_, _, w, _], tx| measured(s, w, tx)),
        );
    let Some(term) = term.filter(|_| look.cell[0] > 0.0) else {
        return root;
    };
    let shown = !term.screen.lines.is_empty();
    if shown {
        root = root.child(content(s, term, &look, focused, link, &key));
    }
    if term.ended {
        root.child(ended_bar(s, term, &id, &key))
    } else if !s.connected {
        root.child(notice(&key, "Disconnected. Reconnecting…"))
    } else if !term.error.is_empty() {
        root.child(notice(&key, &term.error))
    } else if !shown {
        root.child(notice(&key, "Starting…"))
    } else if term.screen.scroll > 0 {
        root.child(live_button(&id, &key))
    } else {
        root
    }
}

/// The cells with what lies over them: the cursor, a link's underline.
fn content(
    s: &State,
    term: &Term,
    look: &Look,
    focused: bool,
    link: Option<&Link>,
    key: &str,
) -> El {
    let screen = &term.screen;
    let [w, h] = look.cell;
    let rows = (screen.top()..)
        .zip(&screen.lines)
        .map(|(number, line)| {
            let selected = term.selection.as_ref();
            line.row(look, selected.and_then(|sel| sel.cols(number, screen.cols)))
        })
        .collect();
    let mut cells = grid(screen.cols, w, h, rows)
        .key(format!("{key}/cells"))
        .w_full()
        .h_full();
    let (col, row) = screen.cursor.unwrap_or_default();
    let at_cursor = screen.cursor.is_some() && screen.scroll == 0 && !term.ended;
    if at_cursor {
        cells = cells.grid_caret(col, row);
    }
    let over =
        |col: u16, row: usize| el().pin(Some(f32::from(col) * w), Some(row as f32 * h), None, None);
    let mut area = el()
        .key(format!("{key}/content"))
        .pin(Some(PAD), Some(PAD - hidden_above(term, h)), None, None)
        .size(f32::from(screen.cols) * w, f32::from(screen.rows) * h)
        // What is on screen may be out of date.
        .opacity(if s.connected && (term.live || term.ended) {
            1.0
        } else {
            0.5
        })
        .child(cells);
    if at_cursor {
        let line = screen.lines.get(usize::from(row));
        let glyph = line.and_then(|l| l.glyph_at(col));
        let mut cursor = over(col, row.into())
            .key(format!("{key}/cursor"))
            .size(glyph.map_or(1, |g| g.width) as f32 * w, h);
        if focused && ambient_animations() {
            cursor = cursor.fill(look.ink.text);
            if let Some(glyph) = glyph {
                let run = line.and_then(|l| l.run_at(col));
                let style = run.map_or(look.style, |r| run_style(r, look.style));
                cursor = cursor.child(
                    text(glyph.text.to_string())
                        .font(style)
                        .color(look.ink.back)
                        .pin(Some(0.0), Some(0.0), None, None),
                );
            }
        } else {
            cursor = cursor.border(1.0, look.ink.text);
        }
        area = area.child(cursor);
    }
    if focused {
        // Where the input method opens, also while the program hides the cursor.
        let preedit = &s.terminals.preedit;
        let mut ime = over(col, row.into())
            .key(format!("{key}/ime"))
            .size(w, h)
            .ime_cursor()
            .ime_purpose(ImePurpose::Terminal)
            // The left Option key is Meta; the right one still types what the layout has on it.
            .ime_option_as_alt_mode(OptionAsAlt::Left);
        if !preedit.is_empty() {
            let underlined = Span::new(0, preedit.len()).underline(look.ink.text);
            ime = ime.child(
                rune::rich(preedit.clone(), vec![underlined])
                    .font(look.style)
                    .color(look.ink.text)
                    .fill(look.ink.back)
                    .nowrap()
                    .pin(Some(0.0), Some(0.0), None, None),
            );
        }
        area = area.child(ime);
    }
    for (i, &(row, from, to)) in link.iter().flat_map(|l| &l.cells).enumerate() {
        area = area.child(
            over(from, row)
                .key(format!("{key}/link/{i}"))
                .size(f32::from(to - from) * w, h - 1.0)
                .child(
                    el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                        .h(1.0)
                        .fill(look.ink.text),
                ),
        );
    }
    area
}

fn notice(key: &str, message: &str) -> El {
    row()
        .key(format!("{key}/notice"))
        .pin(None, Some(PAD), Some(PAD), None)
        .h(32.0)
        .px(12.0)
        .center()
        .radius(16.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER3))
        .child(
            text(message.to_string())
                .font(body(13.0, 400.0))
                .color(c(TEXT2)),
        )
}

fn live_button(id: &Rc<str>, key: &str) -> El {
    let id = id.clone();
    let back = mini_pill(
        &format!("{key}/live"),
        "Back to live",
        false,
        move |s: &mut State| {
            if let Some(term) = s.terminals.terms.get_mut(&*id) {
                term.scroll = 0;
                term.scroll_sent = term.screen.scroll;
            }
        },
    );
    row()
        .key(format!("{key}/live-place"))
        .pin(None, None, Some(PAD + 4.0), Some(PAD + 4.0))
        .child(back.preserve_focus_on_press(true).cursor(Cursor::Pointer))
}

fn ended_bar(s: &State, term: &Term, id: &Rc<str>, key: &str) -> El {
    let (label, failed) = match term.exit_code {
        _ if !term.error.is_empty() => (term.error.clone(), true),
        Some(0) => ("Shell ended".to_string(), false),
        Some(code) => (format!("Shell ended with exit code {code}"), true),
        None => ("This terminal is closed".to_string(), false),
    };
    let mut bar = row()
        .key(format!("{key}/ended"))
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .h(BAR_H)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .cursor(Cursor::Default)
        .fill(c(SURFACE))
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(1.0)
                .fill(c(BORDER2)),
        )
        .child(
            text(label)
                .key(format!("{key}/ended-label"))
                .font(body(13.0, 500.0))
                .color(c(if failed { RED } else { TEXT2 }))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if s.connected {
        let (again, gone) = (id.clone(), id.clone());
        if !term.target.is_null() {
            bar = bar.child(mini_pill(
                &format!("{key}/restart"),
                "Restart",
                true,
                move |s: &mut State| restart(s, &again),
            ));
        }
        bar = bar.child(mini_pill(
            &format!("{key}/close"),
            "Close",
            false,
            move |s: &mut State| close(s, &gone),
        ));
    }
    bar
}
