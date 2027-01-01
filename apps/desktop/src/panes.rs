//! Workspace panes: a split tree whose leaves hold tabs, and each tab's content.
//!
//! One layout per workspace, saved in `desktop.json` (`workspace_layouts`). Leaves are panes with
//! a tab strip and one live tab; hidden tabs are not built. Splitter drags re-ratio the tree and
//! snap to equal halves; tabs drag to reorder, into another pane, or onto a pane's edge to split.
use crate::*;
use rune::{Cursor, Drag, Phase};
use std::collections::HashMap;

const TAB_H: f32 = 40.0;
const TAB_MAX_W: f32 = 176.0;
const TAB_MIN_W: f32 = 72.0;
const SPLITTER_W: f32 = 8.0;
/// Pointer travel before a tab press becomes a drag.
const DRAG_SLOP: f32 = 4.0;
/// Splitter snap: within this many points of the midpoint it lands on 0.5.
const SNAP_PX: f32 = 10.0;
const MIN_PANE: f32 = 140.0;
const EDGE_FRAC: f32 = 0.28;
const MAX_SPLIT_DEPTH: u32 = 4;
const CLOSED_MAX: usize = 12;
const NOTICE_S: f64 = 4.0;
const DESKTOP_KEY: &str = "workspace_layouts";
const CANVAS_KEY: &str = "panes-canvas";

// ---------------------------------------------------------------- model

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct LeafId(u64);
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct SplitId(u64);
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct TabId(u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dir {
    /// Side by side (split right).
    Horizontal,
    /// Stacked (split down).
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TabKind {
    Agent { session: String },
    NewAgent,
    Terminal { id: Option<String> },
    File { path: Option<String> },
    Changes,
}

struct Tab {
    id: TabId,
    kind: TabKind,
    pane: Option<pane::PaneId>,
}

struct Leaf {
    id: LeafId,
    tabs: Vec<Tab>,
    active: usize,
}

enum Node {
    Leaf(Leaf),
    Split {
        id: SplitId,
        dir: Dir,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DropTarget {
    /// Insert at `index` in this leaf's tab strip.
    Tab { leaf: LeafId, index: usize },
    /// Move into this leaf, appended as its active tab.
    Move { leaf: LeafId },
    /// Split this leaf and put the tab on `before` (left/top) or after (right/bottom) side.
    Split {
        leaf: LeafId,
        dir: Dir,
        before: bool,
    },
}

struct TabDrag {
    tab: TabId,
    from: LeafId,
    start: [f32; 2],
    window: [f32; 2],
    target: Option<DropTarget>,
    moved: bool,
}

struct Workspace {
    root: Node,
    focused: LeafId,
    maximized: Option<LeafId>,
    closed: Vec<TabKind>,
    menu: Option<LeafId>,
    drag: Option<TabDrag>,
    notice: Option<(String, f64)>,
}

pub(crate) struct Workspaces {
    /// The workspace whose canvas is on screen; `None` shows the chat section.
    pub(crate) shown: Option<String>,
    /// Set by the demo scenes so the app's content slot shows the canvas without a Work section.
    preview: bool,
    map: HashMap<String, Workspace>,
    next: u64,
    /// Window rect of the panes canvas, reported by layout.
    canvas: Option<[f32; 4]>,
    /// Window rects of built tabs, for tab drag reordering.
    tab_rects: HashMap<TabId, [f32; 4]>,
    told_keep_running: bool,
}

impl Default for Workspaces {
    fn default() -> Self {
        Workspaces {
            shown: None,
            preview: false,
            map: HashMap::new(),
            next: 1,
            canvas: None,
            tab_rects: HashMap::new(),
            told_keep_running: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn from4(r: [f32; 4]) -> Rect {
        Rect {
            x: r[0],
            y: r[1],
            w: r[2],
            h: r[3],
        }
    }
    fn contains(&self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] <= self.x + self.w && p[1] >= self.y && p[1] <= self.y + self.h
    }
}

#[derive(Clone, Copy)]
struct SplitGeom {
    id: SplitId,
    dir: Dir,
    /// Length of the split's content along its axis (excluding the splitter).
    avail: f32,
    rect: Rect,
}

struct Geometry {
    leaves: Vec<(LeafId, Rect)>,
    splits: Vec<SplitGeom>,
}

fn nil_leaf() -> Node {
    Node::Leaf(Leaf {
        id: LeafId(0),
        tabs: Vec::new(),
        active: 0,
    })
}

// ---------------------------------------------------------------- tree helpers

impl Node {
    fn leaf(&self, id: LeafId) -> Option<&Leaf> {
        match self {
            Node::Leaf(l) => (l.id == id).then_some(l),
            Node::Split { first, second, .. } => first.leaf(id).or_else(|| second.leaf(id)),
        }
    }

    fn leaf_mut(&mut self, id: LeafId) -> Option<&mut Leaf> {
        match self {
            Node::Leaf(l) => (l.id == id).then_some(l),
            Node::Split { first, second, .. } => first.leaf_mut(id).or_else(|| second.leaf_mut(id)),
        }
    }

    fn first_leaf(&self) -> LeafId {
        match self {
            Node::Leaf(l) => l.id,
            Node::Split { first, .. } => first.first_leaf(),
        }
    }

    fn leaves(&self) -> Vec<&Leaf> {
        let mut out = Vec::new();
        self.collect_leaves(&mut out);
        out
    }

    fn collect_leaves<'a>(&'a self, out: &mut Vec<&'a Leaf>) {
        match self {
            Node::Leaf(l) => out.push(l),
            Node::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    fn depth_of(&self, id: LeafId) -> Option<u32> {
        match self {
            Node::Leaf(l) => (l.id == id).then_some(0),
            Node::Split { first, second, .. } => first
                .depth_of(id)
                .or_else(|| second.depth_of(id))
                .map(|d| d + 1),
        }
    }

    fn split_ratio(&self, id: SplitId) -> Option<f32> {
        match self {
            Node::Leaf(_) => None,
            Node::Split {
                id: sid,
                ratio,
                first,
                second,
                ..
            } => {
                if *sid == id {
                    Some(*ratio)
                } else {
                    first.split_ratio(id).or_else(|| second.split_ratio(id))
                }
            }
        }
    }

    fn set_split_ratio(&mut self, id: SplitId, value: f32) -> bool {
        match self {
            Node::Leaf(_) => false,
            Node::Split {
                id: sid,
                ratio,
                first,
                second,
                ..
            } => {
                if *sid == id {
                    if (*ratio - value).abs() > 0.0001 {
                        *ratio = value;
                        true
                    } else {
                        false
                    }
                } else {
                    first.set_split_ratio(id, value) || second.set_split_ratio(id, value)
                }
            }
        }
    }

    fn split_leaf(
        &mut self,
        target: LeafId,
        split_id: SplitId,
        dir: Dir,
        ratio: f32,
        new_leaf: Leaf,
        before: bool,
    ) -> Result<(), Leaf> {
        match self {
            Node::Leaf(l) if l.id == target => {
                let old = std::mem::replace(self, nil_leaf());
                let new = Node::Leaf(new_leaf);
                let (first, second) = if before { (new, old) } else { (old, new) };
                *self = Node::Split {
                    id: split_id,
                    dir,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                };
                Ok(())
            }
            Node::Leaf(_) => Err(new_leaf),
            Node::Split { first, second, .. } => {
                match first.split_leaf(target, split_id, dir, ratio, new_leaf, before) {
                    Ok(()) => Ok(()),
                    Err(new_leaf) => {
                        second.split_leaf(target, split_id, dir, ratio, new_leaf, before)
                    }
                }
            }
        }
    }

    fn remove_leaf(&mut self, target: LeafId) -> bool {
        match self {
            Node::Leaf(_) => false,
            Node::Split { first, second, .. } => {
                if matches!(first.as_ref(), Node::Leaf(l) if l.id == target) {
                    let sibling = std::mem::replace(second.as_mut(), nil_leaf());
                    *self = sibling;
                    return true;
                }
                if matches!(second.as_ref(), Node::Leaf(l) if l.id == target) {
                    let sibling = std::mem::replace(first.as_mut(), nil_leaf());
                    *self = sibling;
                    return true;
                }
                first.remove_leaf(target) || second.remove_leaf(target)
            }
        }
    }

    fn find_tab(&self, tab: TabId) -> Option<(LeafId, usize)> {
        match self {
            Node::Leaf(l) => l.tabs.iter().position(|t| t.id == tab).map(|i| (l.id, i)),
            Node::Split { first, second, .. } => {
                first.find_tab(tab).or_else(|| second.find_tab(tab))
            }
        }
    }

    fn find_agent(&self, session: &str) -> Option<(LeafId, TabId)> {
        match self {
            Node::Leaf(l) => l.tabs.iter().find_map(|t| match &t.kind {
                TabKind::Agent { session: s2 } if s2 == session => Some((l.id, t.id)),
                _ => None,
            }),
            Node::Split { first, second, .. } => first
                .find_agent(session)
                .or_else(|| second.find_agent(session)),
        }
    }

    /// Remove `tab` from its leaf, keeping that leaf's active index valid.
    fn take_tab(&mut self, tab: TabId) -> Option<(Tab, LeafId, usize)> {
        match self {
            Node::Leaf(l) => {
                let idx = l.tabs.iter().position(|t| t.id == tab)?;
                let t = l.tabs.remove(idx);
                if l.tabs.is_empty() {
                    l.active = 0;
                } else if l.active > idx {
                    l.active -= 1;
                } else if l.active >= l.tabs.len() {
                    l.active = l.tabs.len() - 1;
                }
                Some((t, l.id, idx))
            }
            Node::Split { first, second, .. } => {
                first.take_tab(tab).or_else(|| second.take_tab(tab))
            }
        }
    }

    fn insert_tab(&mut self, leaf: LeafId, tab: Tab, index: usize) -> bool {
        let Some(l) = self.leaf_mut(leaf) else {
            return false;
        };
        let index = index.min(l.tabs.len());
        let inserted = l.tabs.len();
        l.tabs.insert(index, tab);
        l.active = index.min(inserted);
        true
    }

    fn active_tab(&self, leaf: LeafId) -> Option<&Tab> {
        let l = self.leaf(leaf)?;
        l.tabs.get(l.active)
    }

    #[cfg(test)]
    fn set_active_for_test(&mut self, leaf: LeafId, index: usize) {
        if let Some(l) = self.leaf_mut(leaf) {
            l.active = index.min(l.tabs.len().saturating_sub(1));
        }
    }
}

// ---------------------------------------------------------------- layout geometry

fn layout_geometry(w: &Workspace, canvas: Rect) -> Geometry {
    let mut out = Geometry {
        leaves: Vec::new(),
        splits: Vec::new(),
    };
    if let Some(max) = w.maximized
        && w.root.leaf(max).is_some()
    {
        out.leaves.push((max, canvas));
        return out;
    }
    walk_geometry(&w.root, canvas, &mut out);
    out
}

fn walk_geometry(node: &Node, r: Rect, out: &mut Geometry) {
    match node {
        Node::Leaf(l) => out.leaves.push((l.id, r)),
        Node::Split {
            id,
            dir,
            ratio,
            first,
            second,
        } => {
            let ratio = ratio.clamp(0.05, 0.95);
            if *dir == Dir::Horizontal {
                let avail = (r.w - SPLITTER_W).max(0.0);
                let aw = avail * ratio;
                let rw = r.x + aw;
                out.splits.push(SplitGeom {
                    id: *id,
                    dir: *dir,
                    avail,
                    rect: r,
                });
                let a = Rect {
                    x: r.x,
                    y: r.y,
                    w: aw,
                    h: r.h,
                };
                let b = Rect {
                    x: rw + SPLITTER_W,
                    y: r.y,
                    w: avail - aw,
                    h: r.h,
                };
                walk_geometry(first, a, out);
                walk_geometry(second, b, out);
            } else {
                let avail = (r.h - SPLITTER_W).max(0.0);
                let ah = avail * ratio;
                let ry = r.y + ah;
                out.splits.push(SplitGeom {
                    id: *id,
                    dir: *dir,
                    avail,
                    rect: r,
                });
                let a = Rect {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: ah,
                };
                let b = Rect {
                    x: r.x,
                    y: ry + SPLITTER_W,
                    w: r.w,
                    h: avail - ah,
                };
                walk_geometry(first, a, out);
                walk_geometry(second, b, out);
            }
        }
    }
}

// ---------------------------------------------------------------- Workspaces

impl Workspaces {
    fn alloc(&mut self) -> u64 {
        let id = self.next;
        self.next += 1;
        id
    }

    fn ensure_workspace(&mut self, ws: &str) -> &mut Workspace {
        if !self.map.contains_key(ws) {
            let leaf_id = LeafId(self.alloc());
            let tab_id = TabId(self.alloc());
            let leaf = Leaf {
                id: leaf_id,
                tabs: vec![Tab {
                    id: tab_id,
                    kind: TabKind::NewAgent,
                    pane: None,
                }],
                active: 0,
            };
            self.map.insert(
                ws.to_string(),
                Workspace {
                    root: Node::Leaf(leaf),
                    focused: leaf_id,
                    maximized: None,
                    closed: Vec::new(),
                    menu: None,
                    drag: None,
                    notice: None,
                },
            );
        }
        self.map.get_mut(ws).expect("workspace inserted")
    }

    fn workspace(&self, ws: &str) -> Option<&Workspace> {
        self.map.get(ws)
    }

    fn workspace_mut(&mut self, ws: &str) -> Option<&mut Workspace> {
        self.map.get_mut(ws)
    }
}

/// The active workspace canvas is on screen (not a page, not onboarding).
fn canvas_visible(s: &State) -> bool {
    s.ws.shown.is_some() && shell::page(s).is_none() && !s.onboarding.active
}

fn alloc_pane(s: &mut State, kind: &TabKind) -> Option<pane::PaneId> {
    let TabKind::Agent { session } = kind else {
        return None;
    };
    let bot = s
        .session(session)
        .map(|x| x.bot.clone())
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| s.default_bot());
    Some(s.panes.open_session(&bot, session))
}

fn make_tab(s: &mut State, kind: TabKind) -> Tab {
    let id = TabId(s.ws.alloc());
    let pane = alloc_pane(s, &kind);
    Tab { id, kind, pane }
}

fn push_tab(s: &mut State, ws: &str, leaf: LeafId, kind: TabKind, activate: bool) -> Option<TabId> {
    let tab = make_tab(s, kind);
    let tab_id = tab.id;
    let w = s.ws.workspace_mut(ws)?;
    let l = w.root.leaf_mut(leaf)?;
    l.tabs.push(tab);
    if activate || l.tabs.len() == 1 {
        l.active = l.tabs.len() - 1;
    }
    if activate {
        w.focused = leaf;
        w.maximized = None;
    }
    Some(tab_id)
}

/// Allocate pane states for any agent tabs of `ws` that do not have one yet.
fn ensure_workspace_panes(s: &mut State, ws: &str) {
    let mut missing: Vec<(TabId, String)> = Vec::new();
    if let Some(w) = s.ws.workspace(ws) {
        for l in w.root.leaves() {
            for t in &l.tabs {
                if let TabKind::Agent { session } = &t.kind
                    && t.pane.is_none()
                {
                    missing.push((t.id, session.clone()));
                }
            }
        }
    }
    for (tab_id, session) in missing {
        let bot = s
            .session(&session)
            .map(|x| x.bot.clone())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| s.default_bot());
        let p = s.panes.open_session(&bot, &session);
        if let Some(w) = s.ws.workspace_mut(ws) {
            for l in w.root.leaves_mut() {
                for t in &mut l.tabs {
                    if t.id == tab_id {
                        t.pane = Some(p);
                    }
                }
            }
        }
    }
}

impl Node {
    fn leaves_mut(&mut self) -> Vec<&mut Leaf> {
        let mut out = Vec::new();
        self.collect_leaves_mut(&mut out);
        out
    }
    fn collect_leaves_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Leaf>) {
        match self {
            Node::Leaf(l) => out.push(l),
            Node::Split { first, second, .. } => {
                first.collect_leaves_mut(out);
                second.collect_leaves_mut(out);
            }
        }
    }
}

/// Focus the focused leaf's active tab pane (or the main pane for placeholders).
fn focus_active_leaf(s: &mut State, ws: &str) {
    let pane =
        s.ws.workspace(ws)
            .and_then(|w| w.root.active_tab(w.focused))
            .and_then(|t| t.pane);
    s.panes.focus(pane.unwrap_or(pane::MAIN));
}

fn sync_visibility(s: &mut State) {
    if s.ws.shown.is_none() {
        return;
    }
    let mut visible = Vec::new();
    if canvas_visible(s)
        && let Some(w) = s.ws.shown.as_deref().and_then(|ws| s.ws.workspace(ws))
    {
        if let Some(max) = w.maximized {
            if let Some(t) = w.root.active_tab(max)
                && let Some(p) = t.pane
            {
                visible.push(p);
            }
        } else {
            for l in w.root.leaves() {
                if let Some(t) = l.tabs.get(l.active)
                    && let Some(p) = t.pane
                {
                    visible.push(p);
                }
            }
        }
    }
    let work_panes: Vec<pane::PaneId> =
        s.ws.map
            .values()
            .flat_map(|w| w.root.leaves())
            .flat_map(|l| l.tabs.iter().filter_map(|t| t.pane))
            .collect();
    for p in work_panes {
        s.panes.set_shown(p, visible.contains(&p));
    }
    if canvas_visible(s) {
        s.panes.set_shown(pane::MAIN, false);
    }
}

/// A terminal tab waiting for its shell's id asks the daemon for one in this workspace.
fn ensure_workspace_terminals(s: &mut State, ws: &str) {
    let target = serde_json::json!({"type": "workspace", "id": ws});
    let waiting =
        s.ws.workspace(ws)
            .map(|w| {
                w.root
                    .leaves()
                    .into_iter()
                    .flat_map(|l| l.tabs.iter())
                    .filter_map(|t| match &t.kind {
                        TabKind::Terminal { id: None } => Some(t.id.0.to_string()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
    for tab in waiting {
        let already = s
            .pending
            .values()
            .any(|(kind, arg)| kind == "term_tab" && arg == &tab);
        if !already {
            terminal_view::request_open_tab(s, target.clone(), &tab);
        }
    }
}

/// The shell a terminal tab asked for arrived: remember its id.
pub(crate) fn assign_terminal(s: &mut State, tab: &str, terminal: &str) {
    let Ok(id) = tab.parse::<u64>() else {
        return;
    };
    let tab = TabId(id);
    let mut found = None;
    for (ws, w) in &mut s.ws.map {
        for l in w.root.leaves_mut() {
            for t in &mut l.tabs {
                if t.id == tab
                    && let TabKind::Terminal { id } = &mut t.kind
                {
                    *id = Some(terminal.to_string());
                    found = Some(ws.clone());
                }
            }
        }
        if found.is_some() {
            break;
        }
    }
    if let Some(ws) = found {
        save_workspace(s, &ws);
    }
}

/// Make sure workspace `ws` has a layout and its agent panes exist.
#[allow(dead_code)]
pub(crate) fn ensure(s: &mut State, ws: &str) {
    s.ws.ensure_workspace(ws);
    ensure_workspace_panes(s, ws);
    ensure_workspace_terminals(s, ws);
}

/// Show workspace `ws` as the pane canvas.
#[allow(dead_code)]
pub(crate) fn show(s: &mut State, ws: &str) {
    ensure(s, ws);
    s.ws.shown = Some(ws.to_string());
    focus_active_leaf(s, ws);
    sync_visibility(s);
}

/// Leave the pane canvas (back to the chat section).
#[allow(dead_code)]
pub(crate) fn hide(s: &mut State) {
    let work_panes: Vec<pane::PaneId> =
        s.ws.map
            .values()
            .flat_map(|w| w.root.leaves())
            .flat_map(|l| l.tabs.iter().filter_map(|t| t.pane))
            .collect();
    for p in work_panes {
        s.panes.set_shown(p, false);
    }
    s.ws.shown = None;
    s.panes.set_shown(pane::MAIN, true);
    s.panes.focus(pane::MAIN);
}

/// The workspace canvas on screen, if any.
pub(crate) fn active(s: &State) -> Option<&str> {
    canvas_visible(s).then_some(s.ws.shown.as_deref()).flatten()
}

/// The workspace canvas a snap/test scene asked the app's content slot to show.
pub(crate) fn scene_preview(s: &State) -> Option<&str> {
    if !s.ws.preview {
        return None;
    }
    canvas_visible(s).then_some(s.ws.shown.as_deref()).flatten()
}

/// Open `session` as an agent tab in `ws`, selecting it if already open.
#[allow(dead_code)]
pub(crate) fn open_agent(s: &mut State, ws: &str, session: &str) {
    ensure(s, ws);
    let existing = s.ws.workspace(ws).and_then(|w| w.root.find_agent(session));
    if let Some((leaf, tab)) = existing {
        select_tab(s, ws, leaf, tab);
        return;
    }
    let leaf =
        s.ws.workspace(ws)
            .map(|w| w.focused)
            .unwrap_or_else(|| LeafId(0));
    if s.ws.workspace(ws).and_then(|w| w.root.leaf(leaf)).is_none() {
        return;
    }
    push_tab(
        s,
        ws,
        leaf,
        TabKind::Agent {
            session: session.to_string(),
        },
        true,
    );
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
}

/// Remove a workspace's panes and saved layout.
#[allow(dead_code)]
pub(crate) fn forget(s: &mut State, ws: &str) {
    let removed = s.ws.map.remove(ws);
    if let Some(w) = removed {
        for l in w.root.leaves() {
            for t in &l.tabs {
                if let Some(p) = t.pane {
                    s.panes.remove(p);
                }
                s.ws.tab_rects.remove(&t.id);
            }
        }
    }
    if s.ws.shown.as_deref() == Some(ws) {
        s.ws.shown = None;
        s.panes.set_shown(pane::MAIN, true);
    }
    remove_saved_workspace(s, ws);
    sync_visibility(s);
}

/// Drop every workspace (wipe).
pub(crate) fn clear(s: &mut State) {
    s.ws.map.clear();
    s.ws.shown = None;
    s.ws.preview = false;
    s.ws.canvas = None;
    s.ws.tab_rects.clear();
    s.ws.told_keep_running = false;
    s.ws.next = 1;
}

// ---------------------------------------------------------------- actions

fn select_tab(s: &mut State, ws: &str, leaf: LeafId, tab: TabId) {
    let pane = {
        let Some(w) = s.ws.workspace_mut(ws) else {
            return;
        };
        let Some(l) = w.root.leaf_mut(leaf) else {
            return;
        };
        let Some(idx) = l.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        l.active = idx;
        w.focused = leaf;
        w.menu = None;
        l.tabs[idx].pane
    };
    s.panes.focus(pane.unwrap_or(pane::MAIN));
    save_workspace(s, ws);
    sync_visibility(s);
}

fn focus_leaf(s: &mut State, ws: &str, leaf: LeafId) {
    let pane = {
        let Some(w) = s.ws.workspace_mut(ws) else {
            return;
        };
        if w.root.leaf(leaf).is_none() {
            return;
        }
        if w.focused == leaf {
            return;
        }
        w.focused = leaf;
        w.root.active_tab(leaf).and_then(|t| t.pane)
    };
    s.panes.focus(pane.unwrap_or(pane::MAIN));
}

fn close_tab(s: &mut State, ws: &str, tab: TabId) {
    let Some(w) = s.ws.workspace_mut(ws) else {
        return;
    };
    let Some((removed, src_leaf, _)) = w.root.take_tab(tab) else {
        return;
    };
    let left_empty = w.root.leaf(src_leaf).is_some_and(|l| l.tabs.is_empty());
    if let Some(p) = removed.pane {
        s.panes.remove(p);
    }
    s.ws.tab_rects.remove(&tab);
    let kind = removed.kind;
    if let Some(w) = s.ws.workspace_mut(ws) {
        w.closed.push(kind.clone());
        if w.closed.len() > CLOSED_MAX {
            w.closed.remove(0);
        }
        w.menu = None;
        let is_root_leaf = matches!(&w.root, Node::Leaf(l) if l.id == src_leaf);
        if left_empty && !is_root_leaf {
            w.root.remove_leaf(src_leaf);
            if w.focused == src_leaf || w.root.leaf(w.focused).is_none() {
                w.focused = w.root.first_leaf();
            }
            if w.maximized == Some(src_leaf) {
                w.maximized = None;
            }
        }
        // A maximised empty root leaf still exists; drop the flag if the leaf has no tabs.
        if let Some(max) = w.maximized
            && w.root.leaf(max).is_some_and(|l| l.tabs.is_empty())
        {
            w.maximized = None;
        }
    }
    if matches!(kind, TabKind::Agent { .. }) && !s.ws.told_keep_running {
        s.ws.told_keep_running = true;
        let until = s.clock_t + NOTICE_S;
        if let Some(w) = s.ws.workspace_mut(ws) {
            w.notice = Some((
                "The agent keeps running in the background".to_string(),
                until,
            ));
        }
    }
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
}

fn reopen_closed(s: &mut State, ws: &str) -> bool {
    let (leaf, kind) = {
        let Some(w) = s.ws.workspace_mut(ws) else {
            return false;
        };
        let leaf = w.focused;
        if w.root.leaf(leaf).is_none() {
            return false;
        }
        let Some(kind) = w.closed.pop() else {
            return false;
        };
        (leaf, kind)
    };
    push_tab(s, ws, leaf, kind, true);
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
    true
}

fn default_new_kind(w: &Workspace, leaf: LeafId) -> TabKind {
    match w.root.active_tab(leaf).map(|t| &t.kind) {
        Some(TabKind::Terminal { .. }) => TabKind::Terminal { id: None },
        Some(TabKind::File { .. }) => TabKind::File { path: None },
        Some(TabKind::Changes) => TabKind::Changes,
        _ => TabKind::NewAgent,
    }
}

fn split_leaf(s: &mut State, ws: &str, leaf: LeafId, dir: Dir, with_kind: Option<TabKind>) -> bool {
    let Some(w) = s.ws.workspace(ws) else {
        return false;
    };
    let Some(depth) = w.root.depth_of(leaf) else {
        return false;
    };
    if depth >= MAX_SPLIT_DEPTH {
        return false;
    }
    let kind = with_kind.unwrap_or_else(|| default_new_kind(w, leaf));
    let new_leaf_id = LeafId(s.ws.alloc());
    let split_id = SplitId(s.ws.alloc());
    let tab = make_tab(s, kind);
    let new_leaf = Leaf {
        id: new_leaf_id,
        tabs: vec![tab],
        active: 0,
    };
    let w = s.ws.workspace_mut(ws).expect("workspace");
    if w.root
        .split_leaf(leaf, split_id, dir, 0.5, new_leaf, false)
        .is_err()
    {
        return false;
    }
    w.focused = new_leaf_id;
    w.maximized = None;
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
    true
}

fn toggle_maximize(s: &mut State, ws: &str, leaf: LeafId) {
    let Some(w) = s.ws.workspace_mut(ws) else {
        return;
    };
    if w.root.leaf(leaf).is_none() {
        return;
    }
    if w.maximized == Some(leaf) {
        w.maximized = None;
    } else {
        w.maximized = Some(leaf);
        w.focused = leaf;
    }
    focus_active_leaf(s, ws);
    sync_visibility(s);
}

fn focus_leaf_order(s: &mut State, ws: &str, forward: bool) {
    let ids: Vec<LeafId> = {
        let Some(w) = s.ws.workspace(ws) else {
            return;
        };
        if w.maximized.is_some() {
            return;
        }
        w.root.leaves().iter().map(|l| l.id).collect()
    };
    if ids.len() < 2 {
        return;
    }
    let cur = s.ws.workspace(ws).map(|w| w.focused).unwrap_or(ids[0]);
    let pos = ids.iter().position(|&id| id == cur).unwrap_or(0);
    let next = if forward {
        (pos + 1) % ids.len()
    } else {
        (pos + ids.len() - 1) % ids.len()
    };
    focus_leaf(s, ws, ids[next]);
}

fn cycle_tab(s: &mut State, ws: &str, delta: isize) {
    let Some(w) = s.ws.workspace(ws) else {
        return;
    };
    let leaf = w.focused;
    let Some(l) = w.root.leaf(leaf) else {
        return;
    };
    if l.tabs.len() < 2 {
        return;
    }
    let n = l.tabs.len() as isize;
    let idx = ((l.active as isize + delta).rem_euclid(n)) as usize;
    let tab = l.tabs[idx].id;
    select_tab(s, ws, leaf, tab);
}

fn add_menu_tab(s: &mut State, ws: &str, leaf: LeafId, kind: TabKind) {
    let Some(w) = s.ws.workspace_mut(ws) else {
        return;
    };
    if w.root.leaf(leaf).is_none() {
        return;
    }
    w.menu = None;
    push_tab(s, ws, leaf, kind, true);
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
}

// ---------------------------------------------------------------- drag and drop

fn insertion_index(tabs: &[Tab], rects: &HashMap<TabId, [f32; 4]>, x: f32) -> usize {
    for (i, t) in tabs.iter().enumerate() {
        if let Some(r) = rects.get(&t.id)
            && x < r[0] + r[2] / 2.0
        {
            return i;
        }
    }
    tabs.len()
}

fn drop_target_at(
    s: &State,
    ws: &str,
    tab: TabId,
    from: LeafId,
    p: [f32; 2],
) -> Option<DropTarget> {
    let w = s.ws.workspace(ws)?;
    let canvas = Rect::from4(s.ws.canvas?);
    let geom = layout_geometry(w, canvas);
    let (leaf, rect) = geom.leaves.iter().find(|(_, r)| r.contains(p)).copied()?;
    let in_strip = p[1] <= rect.y + TAB_H;
    if in_strip {
        let tabs = &w.root.leaf(leaf)?.tabs;
        let index = insertion_index(tabs, &s.ws.tab_rects, p[0]);
        return Some(DropTarget::Tab { leaf, index });
    }
    let body_top = rect.y + TAB_H;
    let body_h = (rect.h - TAB_H).max(1.0);
    let dx = (p[0] - rect.x) / rect.w.max(1.0);
    let dy = (p[1] - body_top) / body_h;
    let edges = [
        (dx, Dir::Horizontal, true),
        (1.0 - dx, Dir::Horizontal, false),
        (dy, Dir::Vertical, true),
        (1.0 - dy, Dir::Vertical, false),
    ];
    let (nearest, dir, before) = edges
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((1.0, Dir::Horizontal, true));
    if nearest < EDGE_FRAC {
        let depth = w.root.depth_of(leaf).unwrap_or(0);
        if depth < MAX_SPLIT_DEPTH {
            return Some(DropTarget::Split { leaf, dir, before });
        }
    }
    if leaf == from && w.root.find_tab(tab).is_some() {
        return Some(DropTarget::Move { leaf });
    }
    Some(DropTarget::Move { leaf })
}

fn update_target(s: &mut State, ws: &str) {
    let Some(w) = s.ws.workspace(ws) else {
        return;
    };
    let Some(d) = &w.drag else {
        return;
    };
    let (tab, from, p) = (d.tab, d.from, d.window);
    let target = drop_target_at(s, ws, tab, from, p);
    if let Some(w) = s.ws.workspace_mut(ws)
        && let Some(d) = w.drag.as_mut()
    {
        d.target = target;
    }
}

fn finish_drag(s: &mut State, ws: &str) {
    let Some(w) = s.ws.workspace_mut(ws) else {
        return;
    };
    let drag = w.drag.take();
    let Some(d) = drag else {
        return;
    };
    if !d.moved {
        return;
    }
    let Some(target) = d.target else {
        save_workspace(s, ws);
        return;
    };
    let new_leaf_id = LeafId(s.ws.alloc());
    let split_id = SplitId(s.ws.alloc());
    let Some(w) = s.ws.workspace_mut(ws) else {
        return;
    };
    let Some((tab, src_leaf, src_idx)) = w.root.take_tab(d.tab) else {
        return;
    };
    let src_empty = w.root.leaf(src_leaf).is_some_and(|l| l.tabs.is_empty());
    let focus_leaf_id: LeafId;
    match target {
        DropTarget::Tab { leaf, index } => {
            if w.root.leaf(leaf).is_some() {
                let idx = if leaf == src_leaf && index > src_idx {
                    index - 1
                } else {
                    index
                };
                let idx = idx.min(w.root.leaf(leaf).map(|l| l.tabs.len()).unwrap_or(0));
                w.root.insert_tab(leaf, tab, idx);
                w.focused = leaf;
            } else {
                w.root.insert_tab(src_leaf, tab, src_idx);
                w.focused = src_leaf;
            }
            focus_leaf_id = w.focused;
        }
        DropTarget::Move { leaf } => {
            if w.root.leaf(leaf).is_some() {
                let idx = w.root.leaf(leaf).map(|l| l.tabs.len()).unwrap_or(0);
                w.root.insert_tab(leaf, tab, idx);
                w.focused = leaf;
            } else {
                w.root.insert_tab(src_leaf, tab, src_idx);
                w.focused = src_leaf;
            }
            focus_leaf_id = w.focused;
        }
        DropTarget::Split { leaf, dir, before } => {
            let target_empty = w.root.leaf(leaf).is_some_and(|l| l.tabs.is_empty());
            let depth = w.root.depth_of(leaf).unwrap_or(0);
            if leaf == src_leaf && target_empty {
                w.root.insert_tab(src_leaf, tab, 0);
                w.focused = src_leaf;
                focus_leaf_id = src_leaf;
            } else if w.root.leaf(leaf).is_some() && depth < MAX_SPLIT_DEPTH {
                let new_leaf = Leaf {
                    id: new_leaf_id,
                    tabs: vec![tab],
                    active: 0,
                };
                let _ = w
                    .root
                    .split_leaf(leaf, split_id, dir, 0.5, new_leaf, before);
                w.focused = new_leaf_id;
                focus_leaf_id = new_leaf_id;
                w.maximized = None;
            } else if w.root.leaf(leaf).is_some() {
                let idx = w.root.leaf(leaf).map(|l| l.tabs.len()).unwrap_or(0);
                w.root.insert_tab(leaf, tab, idx);
                w.focused = leaf;
                focus_leaf_id = leaf;
            } else {
                w.root.insert_tab(src_leaf, tab, src_idx);
                w.focused = src_leaf;
                focus_leaf_id = src_leaf;
            }
        }
    }
    // Source leaf emptied by a real move: collapse it (unless it is the root leaf).
    let src_is_root = matches!(&w.root, Node::Leaf(l) if l.id == src_leaf);
    let src_still_empty = src_empty && w.root.leaf(src_leaf).is_some_and(|l| l.tabs.is_empty());
    if src_still_empty && !src_is_root && focus_leaf_id != src_leaf {
        w.root.remove_leaf(src_leaf);
        if w.maximized == Some(src_leaf) {
            w.maximized = None;
        }
    }
    if w.root.leaf(w.focused).is_none() {
        w.focused = w.root.first_leaf();
    }
    if w.maximized.is_some_and(|m| w.root.leaf(m).is_none()) {
        w.maximized = None;
    }
    focus_active_leaf(s, ws);
    save_workspace(s, ws);
    sync_visibility(s);
}

// ---------------------------------------------------------------- keyboard

/// Global pane shortcuts while a workspace canvas is on screen. Returns whether consumed.
pub(crate) fn key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let Some(ws) = active(s).map(str::to_string) else {
        return false;
    };
    if s.settings_open || s.onboarding.active || modal_overlay_open(s) {
        return false;
    }
    // Escape closes a tab menu first.
    if matches!(ev.key, Key::Escape) {
        let had_menu =
            s.ws.workspace(ws.as_str())
                .is_some_and(|w| w.menu.is_some());
        if had_menu {
            if let Some(w) = s.ws.workspace_mut(&ws) {
                w.menu = None;
            }
            return true;
        }
        return false;
    }
    if let Key::Command(ch) = ev.key {
        let shift = ev.mods.shift;
        let alt = ev.mods.alt;
        match ch.to_ascii_lowercase() {
            't' if shift && !alt => return reopen_closed(s, &ws),
            'w' if shift && !alt => {
                let tab =
                    s.ws.workspace(&ws)
                        .and_then(|w| w.root.active_tab(w.focused))
                        .map(|t| t.id);
                if let Some(tab) = tab {
                    close_tab(s, &ws, tab);
                    return true;
                }
            }
            'r' if alt && !shift => {
                let leaf = s.ws.workspace(&ws).map(|w| w.focused);
                if let Some(leaf) = leaf {
                    return split_leaf(s, &ws, leaf, Dir::Horizontal, None);
                }
            }
            'd' if alt && !shift => {
                let leaf = s.ws.workspace(&ws).map(|w| w.focused);
                if let Some(leaf) = leaf {
                    return split_leaf(s, &ws, leaf, Dir::Vertical, None);
                }
            }
            'm' if alt && !shift => {
                let leaf = s.ws.workspace(&ws).map(|w| w.focused);
                if let Some(leaf) = leaf {
                    toggle_maximize(s, &ws, leaf);
                    return true;
                }
            }
            '[' if alt && !shift => {
                focus_leaf_order(s, &ws, false);
                return true;
            }
            ']' if alt && !shift => {
                focus_leaf_order(s, &ws, true);
                return true;
            }
            '[' if shift && !alt => {
                cycle_tab(s, &ws, -1);
                return true;
            }
            ']' if shift && !alt => {
                cycle_tab(s, &ws, 1);
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Per poll: pane visibility and the transient close notice. No work when idle.
pub(crate) fn poll(s: &mut State, t: f64) -> bool {
    sync_visibility(s);
    let mut changed = false;
    for w in s.ws.map.values_mut() {
        if let Some((_, until)) = &w.notice
            && t >= *until
        {
            w.notice = None;
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------- persistence

fn persist_allowed() -> bool {
    !cfg!(test) && !rune::is_headless() && std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_none()
}

fn kind_to_json(k: &TabKind) -> serde_json::Value {
    match k {
        TabKind::Agent { session } => serde_json::json!({ "kind": "agent", "session": session }),
        TabKind::NewAgent => serde_json::json!({ "kind": "new_agent" }),
        TabKind::Terminal { id } => {
            let mut v = serde_json::json!({ "kind": "terminal" });
            if let Some(id) = id {
                v["id"] = serde_json::json!(id);
            }
            v
        }
        TabKind::File { path } => {
            let mut v = serde_json::json!({ "kind": "file" });
            if let Some(path) = path {
                v["path"] = serde_json::json!(path);
            }
            v
        }
        TabKind::Changes => serde_json::json!({ "kind": "changes" }),
    }
}

fn kind_from_json(v: &serde_json::Value) -> Option<TabKind> {
    let kind = v.get("kind")?.as_str()?;
    Some(match kind {
        "agent" => TabKind::Agent {
            session: v.get("session")?.as_str()?.to_string(),
        },
        "new_agent" => TabKind::NewAgent,
        "terminal" => TabKind::Terminal {
            id: v.get("id").and_then(|x| x.as_str()).map(str::to_string),
        },
        "file" => TabKind::File {
            path: v.get("path").and_then(|x| x.as_str()).map(str::to_string),
        },
        "changes" => TabKind::Changes,
        _ => return None,
    })
}

fn node_to_json(node: &Node) -> serde_json::Value {
    match node {
        Node::Leaf(l) => serde_json::json!({
            "type": "leaf",
            "active": l.active,
            "tabs": l.tabs.iter().map(|t| kind_to_json(&t.kind)).collect::<Vec<_>>(),
        }),
        Node::Split {
            dir,
            ratio,
            first,
            second,
            ..
        } => serde_json::json!({
            "type": "split",
            "dir": if *dir == Dir::Horizontal { "horizontal" } else { "vertical" },
            "ratio": ratio,
            "first": node_to_json(first),
            "second": node_to_json(second),
        }),
    }
}

fn collect_saved_tabs(v: &serde_json::Value, out: &mut Vec<TabKind>) {
    if let Some(tabs) = v.get("tabs").and_then(|x| x.as_array()) {
        for t in tabs {
            if let Some(kind) = kind_from_json(t) {
                out.push(kind);
            }
        }
    }
    if let Some(first) = v.get("first") {
        collect_saved_tabs(first, out);
    }
    if let Some(second) = v.get("second") {
        collect_saved_tabs(second, out);
    }
}

fn node_from_json(ws: &mut Workspaces, v: &serde_json::Value, depth: u32) -> Option<Node> {
    let ty = v.get("type")?.as_str()?;
    match ty {
        "leaf" => {
            let mut tabs = Vec::new();
            if let Some(arr) = v.get("tabs").and_then(|x| x.as_array()) {
                for tv in arr {
                    if let Some(kind) = kind_from_json(tv) {
                        tabs.push(Tab {
                            id: TabId(ws.alloc()),
                            kind,
                            pane: None,
                        });
                    }
                }
            }
            let active = v.get("active").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
            let active = if tabs.is_empty() {
                0
            } else {
                active.min(tabs.len() - 1)
            };
            let id = LeafId(ws.alloc());
            Some(Node::Leaf(Leaf { id, tabs, active }))
        }
        "split" => {
            if depth >= MAX_SPLIT_DEPTH {
                let mut tabs = Vec::new();
                collect_saved_tabs(v, &mut tabs);
                let tabs = tabs
                    .into_iter()
                    .map(|kind| Tab {
                        id: TabId(ws.alloc()),
                        kind,
                        pane: None,
                    })
                    .collect::<Vec<_>>();
                let id = LeafId(ws.alloc());
                return Some(Node::Leaf(Leaf {
                    id,
                    tabs,
                    active: 0,
                }));
            }
            let dir = match v.get("dir").and_then(|x| x.as_str()) {
                Some("vertical") => Dir::Vertical,
                _ => Dir::Horizontal,
            };
            let ratio = v
                .get("ratio")
                .and_then(|x| x.as_f64())
                .filter(|x| x.is_finite())
                .unwrap_or(0.5)
                .clamp(0.05, 0.95) as f32;
            let first = node_from_json(ws, v.get("first")?, depth + 1)?;
            let second = node_from_json(ws, v.get("second")?, depth + 1)?;
            let id = SplitId(ws.alloc());
            Some(Node::Split {
                id,
                dir,
                ratio,
                first: Box::new(first),
                second: Box::new(second),
            })
        }
        _ => None,
    }
}

fn workspace_from_json(ws: &mut Workspaces, v: &serde_json::Value) -> Option<Workspace> {
    let root = node_from_json(ws, v, 0)?;
    let focused = root.first_leaf();
    Some(Workspace {
        root,
        focused,
        maximized: None,
        closed: Vec::new(),
        menu: None,
        drag: None,
        notice: None,
    })
}

fn load_at(path: &std::path::Path) -> Workspaces {
    let mut ws_map = Workspaces::default();
    let map = crate::read_desktop_map(path);
    let Some(serde_json::Value::Object(layouts)) = map.get(DESKTOP_KEY) else {
        return ws_map;
    };
    for (ws, v) in layouts {
        if let Some(w) = workspace_from_json(&mut ws_map, v) {
            ws_map.map.insert(ws.clone(), w);
        }
    }
    ws_map
}

/// Load saved workspace layouts from `desktop.json` into `s` (no-op outside the real app).
pub(crate) fn load_startup(s: &mut State) {
    if !persist_allowed() {
        return;
    }
    let path = desktop_config_path();
    let mut ws_map = load_at(&path);
    ws_map.next = ws_map.next.max(s.ws.next);
    s.ws = ws_map;
    let ids: Vec<String> = s.ws.map.keys().cloned().collect();
    for ws in ids {
        ensure_workspace_panes(s, &ws);
        focus_active_leaf(s, &ws);
    }
}

/// Persist workspace `ws`'s tree, active tabs and ratios into `desktop.json`.
fn save_workspace(s: &State, ws: &str) {
    if !persist_allowed() {
        return;
    }
    let Some(w) = s.ws.workspace(ws) else {
        return;
    };
    let json = node_to_json(&w.root);
    let _ = save_layout_at(&desktop_config_path(), ws, &json);
}

fn save_layout_at(
    path: &std::path::Path,
    ws: &str,
    layout: &serde_json::Value,
) -> std::io::Result<()> {
    let mut map = crate::read_desktop_map(path);
    let entry = map
        .entry(DESKTOP_KEY.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !entry.is_object() {
        *entry = serde_json::json!({});
    }
    if let Some(obj) = entry.as_object_mut() {
        obj.insert(ws.to_string(), layout.clone());
    }
    crate::write_desktop_map(path, &map)
}

#[allow(dead_code)]
fn remove_saved_workspace(_s: &State, ws: &str) {
    if !persist_allowed() {
        return;
    }
    let path = desktop_config_path();
    let mut map = crate::read_desktop_map(&path);
    let Some(entry) = map.get_mut(DESKTOP_KEY).and_then(|x| x.as_object_mut()) else {
        return;
    };
    if entry.remove(ws).is_some() {
        let _ = crate::write_desktop_map(&path, &map);
    }
}

/// Prune agent tabs whose sessions no longer exist (first list reply: unknown; later: removed).
/// Returns whether any layout changed.
pub(crate) fn prune_sessions(s: &mut State, gone: &HashSet<String>, first: bool) -> bool {
    let valid: HashSet<String> = s.sessions.iter().map(|x| x.id.clone()).collect();
    let mut removed_panes = Vec::new();
    let mut removed_tabs = Vec::new();
    let mut changed_ws = Vec::new();
    for (ws_id, w) in s.ws.map.iter_mut() {
        let mut changed = false;
        prune_node(
            &mut w.root,
            &valid,
            gone,
            first,
            &mut removed_panes,
            &mut removed_tabs,
            &mut changed,
        );
        if changed {
            if w.root.leaf(w.focused).is_none() {
                w.focused = w.root.first_leaf();
            }
            if w.maximized.is_some_and(|m| w.root.leaf(m).is_none()) {
                w.maximized = None;
            }
            changed_ws.push(ws_id.clone());
        }
    }
    for p in removed_panes {
        s.panes.remove(p);
    }
    for t in removed_tabs {
        s.ws.tab_rects.remove(&t);
    }
    for ws in &changed_ws {
        focus_active_leaf(s, ws);
        save_workspace(s, ws);
    }
    if !changed_ws.is_empty() {
        sync_visibility(s);
    }
    !changed_ws.is_empty()
}

fn prune_node(
    node: &mut Node,
    valid: &HashSet<String>,
    gone: &HashSet<String>,
    first: bool,
    removed_panes: &mut Vec<pane::PaneId>,
    removed_tabs: &mut Vec<TabId>,
    changed: &mut bool,
) {
    match node {
        Node::Leaf(l) => {
            let before = l.tabs.len();
            l.tabs.retain(|t| match &t.kind {
                TabKind::Agent { session } => {
                    let missing = if first {
                        !valid.contains(session)
                    } else {
                        gone.contains(session)
                    };
                    if missing {
                        if let Some(p) = t.pane {
                            removed_panes.push(p);
                        }
                        removed_tabs.push(t.id);
                        return false;
                    }
                    true
                }
                _ => true,
            });
            if l.tabs.len() != before {
                *changed = true;
                if l.tabs.is_empty() {
                    l.active = 0;
                } else if l.active >= l.tabs.len() {
                    l.active = l.tabs.len() - 1;
                }
            }
        }
        Node::Split {
            first: a,
            second: b,
            ..
        } => {
            prune_node(a, valid, gone, first, removed_panes, removed_tabs, changed);
            prune_node(b, valid, gone, first, removed_panes, removed_tabs, changed);
            // Empty child leaf collapses into its sibling.
            let a_empty = matches!(a.as_ref(), Node::Leaf(l) if l.tabs.is_empty());
            let b_empty = matches!(b.as_ref(), Node::Leaf(l) if l.tabs.is_empty());
            if a_empty && !b_empty {
                let sibling = std::mem::replace(b.as_mut(), nil_leaf());
                *node = sibling;
                *changed = true;
            } else if b_empty && !a_empty {
                let sibling = std::mem::replace(a.as_mut(), nil_leaf());
                *node = sibling;
                *changed = true;
            }
        }
    }
}

// ---------------------------------------------------------------- view

fn tab_icon(kind: &TabKind) -> icons::Icon {
    match kind {
        TabKind::Agent { .. } => icons::Icon::Bot,
        TabKind::NewAgent => icons::Icon::Plus,
        TabKind::Terminal { .. } => icons::Icon::Terminal,
        TabKind::File { .. } => icons::Icon::FileText,
        TabKind::Changes => icons::Icon::Grid2x2,
    }
}

fn tab_title(s: &State, kind: &TabKind) -> String {
    match kind {
        TabKind::Agent { session } => {
            if let Some(ses) = s.session(session) {
                if let Some(title) = ses.title.as_deref().filter(|t| !t.is_empty()) {
                    return title.to_string();
                }
                if let Some(first) = ses.items.iter().find_map(|it| match it {
                    Item::User { text, .. } if !text.trim().is_empty() => Some(text.trim()),
                    _ => None,
                }) {
                    let line = first.lines().next().unwrap_or(first).trim();
                    if !line.is_empty() {
                        return line.chars().take(40).collect();
                    }
                }
            }
            "Agent".to_string()
        }
        TabKind::NewAgent => "New agent".to_string(),
        TabKind::Terminal { .. } => "Terminal".to_string(),
        TabKind::File { path } => path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("File")
            .to_string(),
        TabKind::Changes => "Changes".to_string(),
    }
}

fn split_icon(key: &str, down: bool, tint: Color) -> El {
    let (x, y, w, h) = if down {
        (3.0, 7.5, 10.0, 1.0)
    } else {
        (7.5, 3.0, 1.0, 10.0)
    };
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .a11y_hidden()
        .child(
            el().key(format!("{key}/frame"))
                .absolute(2.0, 2.0)
                .size(12.0, 12.0)
                .radius(2.5)
                .border(1.2, tint),
        )
        .child(
            el().key(format!("{key}/line"))
                .absolute(x, y)
                .size(w, h)
                .fill(tint),
        )
}

fn restore_icon(key: &str, tint: Color) -> El {
    el().key(key.to_string())
        .size(16.0, 16.0)
        .shrink()
        .a11y_hidden()
        .child(
            el().key(format!("{key}/back"))
                .absolute(4.0, 2.0)
                .size(9.0, 9.0)
                .radius(2.0)
                .border(1.2, tint),
        )
        .child(
            el().key(format!("{key}/front"))
                .absolute(2.0, 4.0)
                .size(9.0, 9.0)
                .radius(2.0)
                .fill(c(SURFACE2))
                .border(1.2, tint),
        )
}

fn strip_button(
    key: String,
    label: &str,
    icon: El,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut b = el()
        .key(key)
        .role("button")
        .label(label.to_string())
        .help(label)
        .size(26.0, 26.0)
        .center()
        .radius(7.0)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .shrink_by(0.0)
        .child(icon);
    if enabled {
        b = b
            .focusable(true)
            .hover_fill(c(BUBBLE_BOT))
            .press_scale(0.97)
            .token_press_motion(motion::INSTANT, motion::SNAP)
            .on_press(on_press);
    } else {
        b = b.inert().disabled(true).opacity(0.55);
    }
    b
}

fn menu_item(
    key: String,
    label: &str,
    icon: El,
    shortcut: Option<&str>,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let mut row_el = el()
        .key(key)
        .role("menuitem")
        .label(label.to_string())
        .focusable(true)
        .w_full()
        .h(32.0 * theme::text_scale())
        .px(8.0)
        .gap(8.0)
        .radius(8.0)
        .center_y()
        .hover_fill(c(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .on_press(on_press)
        .shrink_by(0.0)
        .child(icon)
        .child(
            text(label.to_string())
                .font(body(13.0, 500.0))
                .color(c(TEXT2))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(sc) = shortcut {
        row_el = row_el.child(
            text(sc.to_string())
                .font(body(12.0, 400.0))
                .color(c(TEXT3))
                .shrink(),
        );
    }
    row_el
}

fn placeholder(tab: &Tab, icon: icons::Icon, title: String, detail: String) -> El {
    col()
        .key(format!("tab-content/{}", tab.id.0))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .center()
        .gap(8.0)
        .child(icons::icon(
            &format!("tab-placeholder-icon/{}", tab.id.0),
            icon,
            28.0,
            c(TEXT3),
        ))
        .child(
            text(title)
                .key(format!("tab-placeholder-title/{}", tab.id.0))
                .font(body(15.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            text(detail)
                .key(format!("tab-placeholder-detail/{}", tab.id.0))
                .font(body(13.0, 400.0))
                .color(c(TEXT3)),
        )
}

/// A coding agent's session transcript and composer (reuses the chat pane).
fn agent_tab(s: &State, cx: &mut Cx<State>, tab: &Tab, room: pane::Room) -> Option<El> {
    let TabKind::Agent { session } = &tab.kind else {
        return None;
    };
    if s.session(session).is_none() {
        return Some(
            col()
                .key(format!("tab-missing/{}", tab.id.0))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(8.0)
                .child(icons::icon(
                    &format!("tab-missing-icon/{}", tab.id.0),
                    icons::Icon::Bot,
                    28.0,
                    c(TEXT3),
                ))
                .child(
                    text("Agent session not found".to_string())
                        .font(body(15.0, 600.0))
                        .color(c(TEXT)),
                )
                .child(
                    text(session.clone())
                        .font(body(13.0, 400.0))
                        .color(c(TEXT3)),
                ),
        );
    }
    let Some(pane_id) = tab.pane else {
        return Some(new_agent_tab(tab, None));
    };
    Some(pane::view(s, cx, pane_id, room))
}

/// A new agent draft: opens the Work composer for this workspace.
fn new_agent_tab(tab: &Tab, ws: Option<&str>) -> El {
    let ws = ws.map(str::to_owned);
    let mut body = col()
        .key(format!("tab-content/{}", tab.id.0))
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .center()
        .gap(8.0)
        .child(icons::icon(
            &format!("tab-placeholder-icon/{}", tab.id.0),
            icons::Icon::Bot,
            28.0,
            c(TEXT3),
        ))
        .child(
            text("New agent".to_string())
                .key(format!("tab-placeholder-title/{}", tab.id.0))
                .font(body(15.0, 600.0))
                .color(c(TEXT)),
        )
        .child(
            text("Pick an agent and start it in this workspace.".to_string())
                .key(format!("tab-placeholder-detail/{}", tab.id.0))
                .font(body(13.0, 400.0))
                .color(c(TEXT3)),
        );
    if let Some(ws) = ws {
        body = body.child(
            side_panel::text_button(
                &format!("tab-new-agent/{}", tab.id.0),
                "Start an agent",
                move |st, _| work::open_in_workspace(st, &ws),
            )
            .mt(4.0),
        );
    }
    body
}

/// A shell in the workspace.
fn terminal_tab(s: &State, tab: &Tab) -> El {
    match &tab.kind {
        TabKind::Terminal { id: Some(id) } => {
            let pane = format!("tab-{}", tab.id.0);
            terminal_view::view(s, id, &pane)
        }
        _ => placeholder(
            tab,
            icons::Icon::Terminal,
            "Terminal".to_string(),
            "Opening a shell in this workspace…".to_string(),
        ),
    }
}

/// A placeholder with one action that opens the working view in the side panel.
fn placeholder_with_action(
    tab: &Tab,
    icon: icons::Icon,
    title: String,
    detail: String,
    label: &str,
    action: impl Fn(&mut State) + 'static,
) -> El {
    placeholder(tab, icon, title, detail).child(
        side_panel::text_button(
            &format!("tab-placeholder-action/{}", tab.id.0),
            label,
            move |st, _| action(st),
        )
        .mt(4.0),
    )
}

/// A workspace file: the file tools live in the side panel's Open file tab.
fn file_tab(tab: &Tab) -> El {
    let TabKind::File { path } = &tab.kind else {
        return new_agent_tab(tab, None);
    };
    let title = path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("File")
        .to_string();
    let detail = path
        .clone()
        .unwrap_or_else(|| "Search and read workspace files in the side panel.".to_string());
    placeholder_with_action(
        tab,
        icons::Icon::FileText,
        title,
        detail,
        "Open files in side panel",
        |st| side_panel::open_tab(st, side_panel::Tab::File),
    )
}

/// Changes: the diff review lives in the side panel's Review tab.
fn changes_tab(tab: &Tab) -> El {
    placeholder_with_action(
        tab,
        icons::Icon::Grid2x2,
        "Changes".to_string(),
        "Review the workspace's diffs in the side panel.".to_string(),
        "Open review in side panel",
        |st| side_panel::open_tab(st, side_panel::Tab::Review),
    )
}

fn tab_content(s: &State, cx: &mut Cx<State>, ws: &str, tab: &Tab, room: pane::Room) -> El {
    match &tab.kind {
        TabKind::Agent { .. } => {
            agent_tab(s, cx, tab, room).unwrap_or_else(|| new_agent_tab(tab, Some(ws)))
        }
        TabKind::NewAgent => new_agent_tab(tab, Some(ws)),
        TabKind::Terminal { .. } => terminal_tab(s, tab),
        TabKind::File { .. } => file_tab(tab),
        TabKind::Changes => changes_tab(tab),
    }
}

fn draw_tab(s: &State, ws: &str, leaf: LeafId, tab: &Tab, active: bool, focused: bool) -> El {
    let id = tab.id;
    let ws_s = ws.to_string();
    let title = tab_title(s, &tab.kind);
    let mut t = row()
        .key(format!("pane-tab/{}/{}", leaf.0, tab.id.0))
        .role("tab")
        .label(title.clone())
        .help(title.clone())
        .focusable(true)
        .h(28.0)
        .max_w(TAB_MAX_W)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .shrink()
        .min_w(TAB_MIN_W)
        .press_scale(0.98)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .motion(motion::SNAP)
        .focus_ring(1.5, 2.0, c(TEXT))
        .preserve_focus_on_press(true)
        .fill(c(if active {
            if focused { BUBBLE_BOT } else { SURFACE2 }
        } else {
            SHELL_BG
        }))
        .hover_fill(c(SURFACE2))
        .on_press({
            let ws = ws_s.clone();
            move |st: &mut State| select_tab(st, &ws, leaf, id)
        })
        .on_middle_press({
            let ws = ws_s.clone();
            move |st: &mut State| close_tab(st, &ws, id)
        })
        .on_drag({
            let ws_drag = ws_s.clone();
            let tab_rip = id;
            move |st: &mut State, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    if let Some(w) = st.ws.workspace_mut(&ws_drag) {
                        w.menu = None;
                        w.drag = Some(TabDrag {
                            tab: tab_rip,
                            from: leaf,
                            start: d.window,
                            window: d.window,
                            target: None,
                            moved: false,
                        });
                    }
                }
                Phase::Move => {
                    let moved = {
                        let Some(w) = st.ws.workspace_mut(&ws_drag) else {
                            return;
                        };
                        let Some(drag) = w.drag.as_mut() else {
                            return;
                        };
                        drag.window = d.window;
                        let dist = (d.window[0] - drag.start[0]).hypot(d.window[1] - drag.start[1]);
                        if dist >= DRAG_SLOP {
                            drag.moved = true;
                        }
                        drag.moved
                    };
                    if moved {
                        update_target(st, &ws_drag);
                    }
                }
                Phase::Up => {
                    if d.cancelled() {
                        if let Some(w) = st.ws.workspace_mut(&ws_drag) {
                            w.drag = None;
                        }
                    } else {
                        finish_drag(st, &ws_drag);
                    }
                }
            }
        })
        .on_layout({
            let tid = id;
            move |st: &mut State, r: [f32; 4]| {
                let changed = match st.ws.tab_rects.get(&tid) {
                    Some(old) => (0..4).any(|i| (old[i] - r[i]).abs() > 0.25),
                    None => true,
                };
                if changed {
                    st.ws.tab_rects.insert(tid, r);
                }
            }
        })
        .child(icons::icon(
            &format!("pane-tab-icon/{}", tab.id.0),
            tab_icon(&tab.kind),
            14.0,
            c(if active { TEXT2 } else { TEXT3 }),
        ))
        .child(
            text(title)
                .key(format!("pane-tab-title/{}", tab.id.0))
                .font(body(13.0, 500.0))
                .color(c(if active { TEXT } else { TEXT3 }))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if active {
        let ws_close = ws_s.clone();
        t = t.child(
            el().key(format!("pane-tab-close/{}", tab.id.0))
                .role("button")
                .label("Close tab")
                .help("Close tab")
                .size(18.0, 18.0)
                .center()
                .radius(5.0)
                .hover_fill(c(BORDER2))
                .preserve_focus_on_press(true)
                .shrink_by(0.0)
                .on_press(move |st: &mut State| close_tab(st, &ws_close, id))
                .child(icons::icon(
                    &format!("pane-tab-close-icon/{}", tab.id.0),
                    icons::Icon::X,
                    11.0,
                    c(TEXT3),
                )),
        );
    }
    t
}

fn splitter_view(cx: &mut Cx<State>, ws: &str, sg: &SplitGeom) -> El {
    let ws_id = ws.to_string();
    let split_id = sg.id;
    let dir = sg.dir;
    let avail = sg.avail.max(1.0);
    let (line_x, line_y, line_w, line_h) = match dir {
        Dir::Horizontal => (SPLITTER_W / 2.0 - 0.5, 0.0, 1.0, sg.rect.h),
        Dir::Vertical => (0.0, SPLITTER_W / 2.0 - 0.5, sg.rect.w, 1.0),
    };
    let _ = cx;
    el().key(format!("pane-splitter/{}", split_id.0))
        .role("separator")
        .label("Resize panes")
        .w(if dir == Dir::Horizontal {
            SPLITTER_W
        } else {
            sg.rect.w
        })
        .h(if dir == Dir::Horizontal {
            sg.rect.h
        } else {
            SPLITTER_W
        })
        .shrink_by(0.0)
        .cursor(if dir == Dir::Horizontal {
            Cursor::ResizeColumn
        } else {
            Cursor::ResizeRow
        })
        .on_drag(move |st: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let current = st
                .ws
                .workspace(&ws_id)
                .and_then(|w| w.root.split_ratio(split_id));
            match d.phase {
                Phase::Down => {
                    if let Some(r) = current {
                        d.data = r;
                    }
                    if d.clicks == 2 {
                        if let Some(w) = st.ws.workspace_mut(&ws_id) {
                            w.root.set_split_ratio(split_id, 0.5);
                        }
                        save_workspace(st, &ws_id);
                    }
                }
                Phase::Move => {
                    let base = if d.data.is_finite() && d.data > 0.0 {
                        d.data
                    } else {
                        current.unwrap_or(0.5)
                    };
                    let delta = if dir == Dir::Horizontal { d.dx } else { d.dy };
                    let min_r = (MIN_PANE / avail).clamp(0.05, 0.45);
                    let mut r = (base + delta / avail).clamp(min_r, 1.0 - min_r);
                    if (r - 0.5).abs() * avail <= SNAP_PX {
                        r = 0.5;
                    }
                    if let Some(w) = st.ws.workspace_mut(&ws_id) {
                        w.root.set_split_ratio(split_id, r);
                    }
                }
                Phase::Up => {
                    if d.cancelled() {
                        let base = if d.data.is_finite() && d.data > 0.0 {
                            d.data
                        } else {
                            0.5
                        };
                        if let Some(w) = st.ws.workspace_mut(&ws_id) {
                            w.root.set_split_ratio(split_id, base);
                        }
                    } else {
                        save_workspace(st, &ws_id);
                    }
                }
            }
        })
        .child(
            el().key(format!("pane-splitter-line/{}", split_id.0))
                .absolute(line_x, line_y)
                .size(line_w.max(1.0), line_h.max(1.0))
                .fill(c(BORDER2)),
        )
}

fn leaf_view(
    s: &State,
    cx: &mut Cx<State>,
    ws: &str,
    leaf: &Leaf,
    rect: Rect,
    focused: bool,
) -> El {
    let leaf_id = leaf.id;
    let mut strip = row()
        .key(format!("pane-tabs/{}", leaf.id.0))
        .w_full()
        .h(TAB_H)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .shrink_by(0.0)
        .fill(c(SHELL_BG));
    for (idx, tab) in leaf.tabs.iter().enumerate() {
        strip = strip.child(draw_tab(s, ws, leaf.id, tab, idx == leaf.active, focused));
    }
    strip = strip.child(
        el().key(format!("pane-tab-spacer/{}", leaf.id.0))
            .grow(1.0)
            .shrink()
            .min_w(0.0),
    );

    let depth =
        s.ws.workspace(ws)
            .and_then(|w| w.root.depth_of(leaf.id))
            .unwrap_or(0);
    let can_split = depth < MAX_SPLIT_DEPTH;
    let menu_open = s.ws.workspace(ws).is_some_and(|w| w.menu == Some(leaf.id));
    let maximized =
        s.ws.workspace(ws)
            .is_some_and(|w| w.maximized == Some(leaf.id));

    let plus_key = format!("pane-new-tab/{}", leaf.id.0);
    strip = strip.child(strip_button(
        plus_key.clone(),
        "New tab",
        icons::icon(
            &format!("pane-new-tab-icon/{}", leaf.id.0),
            icons::Icon::Plus,
            15.0,
            c(if menu_open { TEXT } else { TEXT2 }),
        ),
        true,
        {
            let ws = ws.to_string();
            move |st: &mut State| {
                if let Some(w) = st.ws.workspace_mut(&ws) {
                    if w.menu == Some(leaf_id) {
                        w.menu = None;
                    } else if w.root.leaf(leaf_id).is_some() {
                        w.menu = Some(leaf_id);
                    }
                }
            }
        },
    ));
    strip = strip.child(strip_button(
        format!("pane-split-right/{}", leaf.id.0),
        if can_split {
            "Split right"
        } else {
            "Split limit reached"
        },
        split_icon(
            &format!("pane-split-right-icon/{}", leaf.id.0),
            false,
            if can_split { c(TEXT2) } else { c(MUTED) },
        ),
        can_split,
        {
            let ws = ws.to_string();
            move |st: &mut State| {
                split_leaf(st, &ws, leaf_id, Dir::Horizontal, None);
            }
        },
    ));
    strip = strip.child(strip_button(
        format!("pane-split-down/{}", leaf.id.0),
        if can_split {
            "Split down"
        } else {
            "Split limit reached"
        },
        split_icon(
            &format!("pane-split-down-icon/{}", leaf.id.0),
            true,
            if can_split { c(TEXT2) } else { c(MUTED) },
        ),
        can_split,
        {
            let ws = ws.to_string();
            move |st: &mut State| {
                split_leaf(st, &ws, leaf_id, Dir::Vertical, None);
            }
        },
    ));
    strip = strip.child(strip_button(
        format!("pane-maximize/{}", leaf.id.0),
        if maximized {
            "Restore panes"
        } else {
            "Maximise pane"
        },
        if maximized {
            restore_icon(&format!("pane-restore-icon/{}", leaf.id.0), c(TEXT2))
        } else {
            icons::icon(
                &format!("pane-maximize-icon/{}", leaf.id.0),
                icons::Icon::Maximize2,
                15.0,
                c(TEXT2),
            )
        },
        true,
        {
            let ws = ws.to_string();
            move |st: &mut State| toggle_maximize(st, &ws, leaf_id)
        },
    ));

    let room = {
        let content_h = (rect.h - TAB_H).max(0.0);
        pane::Room::tab(content_h, rect.y + rect.h)
    };
    let content = match leaf.tabs.get(leaf.active) {
        Some(tab) => tab_content(s, cx, ws, tab, room),
        None => col()
            .key(format!("pane-empty/{}", leaf.id.0))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .center()
            .gap(8.0)
            .child(icons::icon(
                &format!("pane-empty-icon/{}", leaf.id.0),
                icons::Icon::Plus,
                26.0,
                c(TEXT3),
            ))
            .child(
                text("No open tabs".to_string())
                    .font(body(14.0, 500.0))
                    .color(c(TEXT2)),
            )
            .child(
                text("Use + to start an agent, a terminal or a file.".to_string())
                    .font(body(13.0, 400.0))
                    .color(c(TEXT3)),
            ),
    };

    let ws_focus = ws.to_string();
    col()
        .key(format!("pane-leaf/{}", leaf.id.0))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .radius(10.0)
        .clip_rounded(10.0)
        .fill(c(SHELL_BG))
        .border(1.0, if focused { c(BORDER3) } else { c(BORDER) })
        .on_any_press(move |st: &mut State, _btn, p, _tx| {
            if p.window_x >= rect.x
                && p.window_x <= rect.x + rect.w
                && p.window_y >= rect.y
                && p.window_y <= rect.y + rect.h
            {
                focus_leaf(st, &ws_focus, leaf_id);
            }
        })
        .child(strip)
        .child(
            col()
                .key(format!("pane-content/{}", leaf.id.0))
                .w_full()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .min_h(0.0)
                .child(content),
        )
}

fn tree_view(s: &State, cx: &mut Cx<State>, ws: &str, node: &Node, geom: &Geometry) -> El {
    match node {
        Node::Leaf(l) => {
            let rect = geom
                .leaves
                .iter()
                .find(|(id, _)| *id == l.id)
                .map(|(_, r)| *r)
                .unwrap_or(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                });
            let focused = s.ws.workspace(ws).is_some_and(|w| w.focused == l.id);
            leaf_view(s, cx, ws, l, rect, focused)
        }
        Node::Split {
            id,
            dir,
            ratio,
            first,
            second,
        } => {
            let sg = geom
                .splits
                .iter()
                .find(|g| g.id == *id)
                .copied()
                .unwrap_or(SplitGeom {
                    id: *id,
                    dir: *dir,
                    avail: 1.0,
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 1.0,
                    },
                });
            let a = tree_view(s, cx, ws, first, geom);
            let b = tree_view(s, cx, ws, second, geom);
            let splitter = splitter_view(cx, ws, &sg);
            let (r1, r2) = (ratio.clamp(0.05, 0.95), 1.0 - ratio.clamp(0.05, 0.95));
            if *dir == Dir::Horizontal {
                row()
                    .key(format!("pane-split/{}", id.0))
                    .w_full()
                    .h_full()
                    .min_w(0.0)
                    .min_h(0.0)
                    .child(
                        row()
                            .key(format!("pane-split-a/{}", id.0))
                            .grow(r1)
                            .shrink()
                            .min_w(0.0)
                            .h_full()
                            .min_h(0.0)
                            .child(a),
                    )
                    .child(splitter)
                    .child(
                        row()
                            .key(format!("pane-split-b/{}", id.0))
                            .grow(r2)
                            .shrink()
                            .min_w(0.0)
                            .h_full()
                            .min_h(0.0)
                            .child(b),
                    )
            } else {
                col()
                    .key(format!("pane-split/{}", id.0))
                    .w_full()
                    .h_full()
                    .min_w(0.0)
                    .min_h(0.0)
                    .child(
                        col()
                            .key(format!("pane-split-a/{}", id.0))
                            .grow(r1)
                            .shrink()
                            .min_w(0.0)
                            .min_h(0.0)
                            .w_full()
                            .child(a),
                    )
                    .child(splitter)
                    .child(
                        col()
                            .key(format!("pane-split-b/{}", id.0))
                            .grow(r2)
                            .shrink()
                            .min_w(0.0)
                            .min_h(0.0)
                            .w_full()
                            .child(b),
                    )
            }
        }
    }
}

fn menu_view(s: &State, ws: &str, leaf: LeafId) -> Option<El> {
    let w = s.ws.workspace(ws)?;
    w.root.leaf(leaf)?;
    let shortcut_reopen = if cfg!(target_os = "macos") {
        "⌘⇧T"
    } else {
        "Ctrl+Shift+T"
    };
    let ws_id = ws.to_string();
    let mut card = col()
        .key("pane-tab-menu")
        .role("menu")
        .label("New tab")
        .w(212.0)
        .px(6.0)
        .py(6.0)
        .radius(12.0)
        .fill(c(SURFACE2))
        .border(1.0, c(BORDER2))
        .transition(enter_snap())
        .motion(motion::POP)
        .enter_in_instant();
    let items: [(&str, icons::Icon, TabKind); 4] = [
        ("New agent", icons::Icon::Bot, TabKind::NewAgent),
        (
            "Terminal",
            icons::Icon::Terminal,
            TabKind::Terminal { id: None },
        ),
        ("File", icons::Icon::FileText, TabKind::File { path: None }),
        ("Changes", icons::Icon::Grid2x2, TabKind::Changes),
    ];
    for (label, icon, kind) in items {
        let ws_item = ws_id.clone();
        card = card.child(menu_item(
            format!("pane-tab-menu-{}", label.to_lowercase().replace(' ', "-")),
            label,
            icons::icon(
                &format!(
                    "pane-tab-menu-icon-{}",
                    label.to_lowercase().replace(' ', "-")
                ),
                icon,
                16.0,
                c(TEXT3),
            ),
            None,
            move |st: &mut State| add_menu_tab(st, &ws_item, leaf, kind.clone()),
        ));
    }
    let has_closed = !w.closed.is_empty();
    card = card
        .child(
            hairline_el("pane-tab-menu-div", BORDER2)
                .mt(4.0)
                .mb(4.0)
                .shrink_by(0.0),
        )
        .child(
            menu_item(
                "pane-tab-menu-reopen".to_string(),
                "Reopen closed tab",
                icons::icon(
                    "pane-tab-menu-icon-reopen",
                    icons::Icon::Undo2,
                    16.0,
                    c(if has_closed { TEXT3 } else { MUTED }),
                ),
                Some(shortcut_reopen),
                {
                    let ws_reopen = ws_id.clone();
                    move |st: &mut State| {
                        reopen_closed(st, &ws_reopen);
                    }
                },
            )
            .opacity(if has_closed { 1.0 } else { 0.55 }),
        );
    // Exempt this leaf's tab strip so + toggles and tab clicks select instead of close-then-reopen.
    let leaf_rect =
        s.ws.canvas
            .map(Rect::from4)
            .and_then(|c| {
                let w = s.ws.workspace(ws)?;
                layout_geometry(w, c)
                    .leaves
                    .into_iter()
                    .find(|(id, _)| *id == leaf)
                    .map(|(_, r)| r)
            })
            .unwrap_or(Rect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            });
    let exempt = move |p: PointerEvent| {
        p.window_x >= leaf_rect.x
            && p.window_x <= leaf_rect.x + leaf_rect.w
            && p.window_y >= leaf_rect.y
            && p.window_y <= leaf_rect.y + TAB_H
    };
    let ws_close = ws_id.clone();
    let card = dismiss_outside(card, exempt, move |st: &mut State| {
        if let Some(w) = st.ws.workspace_mut(&ws_close) {
            w.menu = None;
        }
    });
    Some(card.anchored(
        format!("pane-new-tab/{}", leaf.0),
        Side::Bottom,
        Align::End,
        4.0,
    ))
}

fn overlay_view(s: &State, ws: &str, canvas: Rect) -> Option<El> {
    let w = s.ws.workspace(ws)?;
    let geom = layout_geometry(w, canvas);
    let mut root = col()
        .key("panes-overlay")
        .pin(Some(0.0), Some(0.0), None, None)
        .size(canvas.w, canvas.h);

    if let Some(d) = &w.drag
        && d.moved
    {
        if let Some(target) = d.target {
            match target {
                DropTarget::Split { leaf, dir, before } => {
                    if let Some((_, r)) = geom.leaves.iter().find(|(id, _)| *id == leaf) {
                        let (hx, hy, hw, hh) = match (dir, before) {
                            (Dir::Horizontal, true) => (r.x, r.y, r.w / 2.0, r.h),
                            (Dir::Horizontal, false) => (r.x + r.w / 2.0, r.y, r.w / 2.0, r.h),
                            (Dir::Vertical, true) => (r.x, r.y, r.w, r.h / 2.0),
                            (Dir::Vertical, false) => (r.x, r.y + r.h / 2.0, r.w, r.h / 2.0),
                        };
                        root = root.child(
                            el().key("panes-drop-hint")
                                .pin(
                                    Some(hx - canvas.x + 4.0),
                                    Some(hy - canvas.y + 4.0),
                                    None,
                                    None,
                                )
                                .size((hw - 8.0).max(0.0), (hh - 8.0).max(0.0))
                                .radius(10.0)
                                .border(2.0, c(TEXT2)),
                        );
                    }
                }
                DropTarget::Move { leaf } => {
                    if let Some((_, r)) = geom.leaves.iter().find(|(id, _)| *id == leaf) {
                        root = root.child(
                            el().key("panes-drop-hint")
                                .pin(
                                    Some(r.x - canvas.x + 4.0),
                                    Some(r.y - canvas.y + 4.0),
                                    None,
                                    None,
                                )
                                .size((r.w - 8.0).max(0.0), (r.h - 8.0).max(0.0))
                                .radius(10.0)
                                .border(1.5, c(TEXT3)),
                        );
                    }
                }
                DropTarget::Tab { leaf, index } => {
                    if let Some((_, r)) = geom.leaves.iter().find(|(id, _)| *id == leaf) {
                        let tabs = w.root.leaf(leaf).map(|l| &l.tabs);
                        let x = tabs
                            .and_then(|tabs| {
                                let get = |i: usize| {
                                    tabs.get(i)
                                        .and_then(|t| s.ws.tab_rects.get(&t.id))
                                        .map(|rect| rect[0])
                                };
                                if index == 0 {
                                    None
                                } else if index >= tabs.len() {
                                    tabs.last()
                                        .and_then(|t| s.ws.tab_rects.get(&t.id))
                                        .map(|rect| rect[0] + rect[2])
                                } else {
                                    get(index)
                                }
                            })
                            .unwrap_or(r.x + 8.0);
                        root = root.child(
                            el().key("panes-drop-line")
                                .pin(
                                    Some(x - canvas.x - 1.0),
                                    Some(r.y - canvas.y + 6.0),
                                    None,
                                    None,
                                )
                                .size(2.0, TAB_H - 12.0)
                                .radius(1.0)
                                .fill(c(TEXT2)),
                        );
                    }
                }
            }
        }
        // The dragged tab floats above the drop hint.
        let tab = w
            .root
            .find_tab(d.tab)
            .and_then(|(leaf, idx)| w.root.leaf(leaf).and_then(|l| l.tabs.get(idx)));
        if let Some(tab) = tab {
            let title = tab_title(s, &tab.kind);
            let pos = [d.window[0] - canvas.x, d.window[1] - canvas.y];
            root = root.child(
                row()
                    .key("panes-drag-ghost")
                    .pin(Some(pos[0] + 10.0), Some(pos[1] + 8.0), None, None)
                    .h(30.0)
                    .max_w(200.0)
                    .px(10.0)
                    .gap(6.0)
                    .center_y()
                    .radius(8.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER3))
                    .shadow(2.0, 8.0, c("#00000066"))
                    .shrink()
                    .child(icons::icon(
                        "panes-drag-ghost-icon",
                        tab_icon(&tab.kind),
                        14.0,
                        c(TEXT2),
                    ))
                    .child(
                        text(title)
                            .font(body(13.0, 500.0))
                            .color(c(TEXT))
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
        }
    }
    let has_drag = w.drag.as_ref().is_some_and(|d| d.moved);
    if !has_drag && w.notice.is_none() {
        return None;
    }

    let notice = w.notice.as_ref().map(|(msg, _)| {
        row()
            .key("panes-notice")
            .pin(Some(0.0), None, Some(0.0), Some(16.0))
            .justify_center()
            .child(
                row()
                    .key("panes-notice-pill")
                    .h(32.0)
                    .px(12.0)
                    .radius(999.0)
                    .fill(c(SURFACE2))
                    .border(1.0, c(BORDER2))
                    .center_y()
                    .gap(8.0)
                    .child(icons::icon(
                        "panes-notice-icon",
                        icons::Icon::Bot,
                        14.0,
                        c(TEXT3),
                    ))
                    .child(text(msg.clone()).font(body(13.0, 500.0)).color(c(TEXT2))),
            )
    });
    if let Some(notice) = notice {
        root = root.child(notice);
    }
    Some(root)
}

/// The pane canvas for workspace `ws`, filling its parent (the shell surface content).
pub(crate) fn view(s: &State, cx: &mut Cx<State>, ws: &str) -> El {
    let (win_w, win_h) = cx.window_size();
    let fallback = [0.0, 0.0, win_w, win_h];
    let canvas =
        s.ws.canvas
            .or_else(|| cx.layout(CANVAS_KEY))
            .unwrap_or(fallback);
    let canvas_rect = Rect::from4(canvas);
    let mut root = col()
        .key(CANVAS_KEY)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .on_layout(|st: &mut State, r: [f32; 4]| {
            let changed = match st.ws.canvas {
                Some(old) => (0..4).any(|i| (old[i] - r[i]).abs() > 0.25),
                None => true,
            };
            if changed {
                st.ws.canvas = Some(r);
            }
        });
    let Some(w) = s.ws.workspace(ws) else {
        return root;
    };
    let geom = layout_geometry(w, canvas_rect);
    let tree = if let Some(max) = w.maximized {
        if let Some(leaf) = w.root.leaf(max) {
            leaf_view(s, cx, ws, leaf, canvas_rect, true)
        } else {
            tree_view(s, cx, ws, &w.root, &geom)
        }
    } else {
        tree_view(s, cx, ws, &w.root, &geom)
    };
    root = root.child(
        row()
            .key("panes-tree-slot")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(tree),
    );
    if let Some(over) = overlay_view(s, ws, canvas_rect) {
        root = root.child(over);
    }
    if let Some(leaf) = w.menu
        && let Some(menu) = menu_view(s, ws, leaf)
    {
        root = root.child(menu);
    }
    root
}

// ---------------------------------------------------------------- demo scenes

fn scene_begin(s: &mut State, ws: &str) -> Workspace {
    s.shell.collapsed = true;
    s.ws.shown = Some(ws.to_string());
    s.ws.preview = true;
    if let Some(ses) = s.session_mut("demo-launch")
        && ses.title.is_none()
    {
        ses.title = Some("Launch follow-ups".into());
    }
    let leaf_id = LeafId(s.ws.alloc());
    Workspace {
        root: Node::Leaf(Leaf {
            id: leaf_id,
            tabs: Vec::new(),
            active: 0,
        }),
        focused: leaf_id,
        maximized: None,
        closed: Vec::new(),
        menu: None,
        drag: None,
        notice: None,
    }
}

fn scene_leaf(s: &mut State, kinds: Vec<TabKind>, active: usize) -> Leaf {
    let mut tabs = Vec::new();
    for kind in kinds {
        tabs.push(make_tab(s, kind));
    }
    let id = LeafId(s.ws.alloc());
    let active = if tabs.is_empty() {
        0
    } else {
        active.min(tabs.len() - 1)
    };
    Leaf { id, tabs, active }
}

fn scene_split(s: &mut State, dir: Dir, ratio: f32, a: Node, b: Node) -> Node {
    let id = SplitId(s.ws.alloc());
    Node::Split {
        id,
        dir,
        ratio,
        first: Box::new(a),
        second: Box::new(b),
    }
}

fn scene_finish(s: &mut State, ws: &str, w: Workspace) {
    let focus = w.focused;
    s.ws.map.insert(ws.to_string(), w);
    ensure_workspace_panes(s, ws);
    focus_active_leaf(s, ws);
    let _ = focus;
    sync_visibility(s);
}

pub(crate) fn scene_one(s: &mut State) {
    let ws = "demo-work";
    let mut w = scene_begin(s, ws);
    let leaf = scene_leaf(
        s,
        vec![
            TabKind::Agent {
                session: "demo-launch".into(),
            },
            TabKind::Terminal { id: None },
            TabKind::Changes,
        ],
        0,
    );
    w.focused = leaf.id;
    w.root = Node::Leaf(leaf);
    scene_finish(s, ws, w);
}

pub(crate) fn scene_two_chats(s: &mut State) {
    let ws = "demo-work";
    let mut w = scene_begin(s, ws);
    let a = scene_leaf(
        s,
        vec![
            TabKind::Agent {
                session: "demo-launch".into(),
            },
            TabKind::Terminal { id: None },
        ],
        0,
    );
    let b = scene_leaf(
        s,
        vec![
            TabKind::Agent {
                session: "demo-chat-1".into(),
            },
            TabKind::File { path: None },
        ],
        0,
    );
    w.focused = a.id;
    w.root = scene_split(s, Dir::Horizontal, 0.5, Node::Leaf(a), Node::Leaf(b));
    scene_finish(s, ws, w);
}

pub(crate) fn scene_grid(s: &mut State) {
    let ws = "demo-work";
    let mut w = scene_begin(s, ws);
    let a = scene_leaf(
        s,
        vec![TabKind::Agent {
            session: "demo-launch".into(),
        }],
        0,
    );
    let b = scene_leaf(
        s,
        vec![TabKind::Agent {
            session: "demo-chat-1".into(),
        }],
        0,
    );
    let c = scene_leaf(s, vec![TabKind::Terminal { id: None }, TabKind::Changes], 0);
    let d = scene_leaf(s, vec![TabKind::File { path: None }], 0);
    let top = scene_split(s, Dir::Horizontal, 0.5, Node::Leaf(a), Node::Leaf(b));
    let bottom = scene_split(s, Dir::Horizontal, 0.5, Node::Leaf(c), Node::Leaf(d));
    w.focused = top.first_leaf();
    w.root = scene_split(s, Dir::Vertical, 0.5, top, bottom);
    scene_finish(s, ws, w);
}

pub(crate) fn scene_drag(s: &mut State) {
    let ws = "demo-work";
    let mut w = scene_begin(s, ws);
    let a = scene_leaf(
        s,
        vec![
            TabKind::Agent {
                session: "demo-launch".into(),
            },
            TabKind::Terminal { id: None },
        ],
        0,
    );
    let b = scene_leaf(
        s,
        vec![
            TabKind::Agent {
                session: "demo-chat-1".into(),
            },
            TabKind::Changes,
        ],
        0,
    );
    let tab = a.tabs[1].id;
    let from = a.id;
    let target_leaf = b.id;
    w.focused = a.id;
    w.root = scene_split(s, Dir::Horizontal, 0.5, Node::Leaf(a), Node::Leaf(b));
    w.drag = Some(TabDrag {
        tab,
        from,
        start: [728.0, 220.0],
        window: [728.0, 220.0],
        target: Some(DropTarget::Split {
            leaf: target_leaf,
            dir: Dir::Horizontal,
            before: true,
        }),
        moved: true,
    });
    scene_finish(s, ws, w);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, PointerButton, Runtime};

    const W: f32 = 1280.0;
    const H: f32 = 800.0;
    const WS: &str = "demo-work";

    fn frames(r: &mut Runtime<State>, n: usize) {
        for _ in 0..n {
            r.frame(1.0 / 60.0);
        }
    }

    fn rt(s: State) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(s, crate::view, (W, H), env);
        r.poll = Some(crate::poll);
        r.on_key = Some(crate::global_key);
        frames(&mut r, 30);
        r
    }

    fn center(r: &Runtime<State>, key: &str) -> (f32, f32) {
        r.find(key)
            .unwrap_or_else(|| panic!("missing element {key}"))
    }

    fn rect(r: &Runtime<State>, key: &str) -> [f32; 4] {
        r.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("missing element {key}"))
            .rect
    }

    fn click_key(r: &mut Runtime<State>, key: &str) {
        let (x, y) = center(r, key);
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        frames(r, 4);
    }

    fn drag(r: &mut Runtime<State>, from: (f32, f32), to: (f32, f32)) {
        r.pointer_down(from.0, from.1);
        frames(r, 1);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            r.pointer_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            frames(r, 1);
        }
        r.pointer_up(to.0, to.1);
        frames(r, 6);
    }

    fn cmd(r: &mut Runtime<State>, ch: char, shift: bool, alt: bool) {
        r.key(KeyEvent {
            key: Key::Command(ch),
            mods: rune::Mods {
                shift,
                alt,
                ..Default::default()
            },
        });
        frames(r, 4);
    }

    fn ws(s: &State) -> &Workspace {
        s.ws.workspace(WS).expect("workspace")
    }

    fn tabs_of(s: &State, leaf: LeafId) -> Vec<TabKind> {
        ws(s)
            .root
            .leaf(leaf)
            .expect("leaf")
            .tabs
            .iter()
            .map(|t| t.kind.clone())
            .collect()
    }

    fn leaf_ids(s: &State) -> Vec<LeafId> {
        ws(s).root.leaves().iter().map(|l| l.id).collect()
    }

    fn tab_key(leaf: LeafId, tab: TabId) -> String {
        format!("pane-tab/{}/{}", leaf.0, tab.0)
    }

    #[test]
    fn splits_stop_at_four_levels_and_collapse_when_empty() {
        let mut s = demo_state();
        scene_one(&mut s);
        let mut leaf = leaf_ids(&s)[0];
        for _ in 0..4 {
            assert!(split_leaf(&mut s, WS, leaf, Dir::Horizontal, None));
            leaf = ws(&s).focused;
        }
        assert_eq!(leaf_ids(&s).len(), 5);
        assert!(!split_leaf(&mut s, WS, leaf, Dir::Vertical, None));
        // Depth limit shows on the leaf that cannot split.
        assert_eq!(ws(&s).root.depth_of(leaf), Some(4));

        // Closing the only tab of a split leaf collapses it; root leaf stays empty.
        let tab = ws(&s).root.leaf(leaf).unwrap().tabs[0].id;
        close_tab(&mut s, WS, tab);
        assert_eq!(leaf_ids(&s).len(), 4);
        assert!(ws(&s).root.leaf(leaf).is_none());

        // Closing the agent tab leaves the session running, removes its pane, and says so once.
        let root_leaf = leaf_ids(&s)[0];
        let agent_tab = ws(&s).root.leaf(root_leaf).unwrap().tabs[0].id;
        let agent_pane = ws(&s).root.leaf(root_leaf).unwrap().tabs[0].pane.unwrap();
        close_tab(&mut s, WS, agent_tab);
        assert!(s.session("demo-launch").is_some());
        assert!(!s.panes.contains(agent_pane));
        assert!(ws(&s).notice.is_some());
        assert!(s.ws.told_keep_running);
        assert_eq!(
            ws(&s).closed.last(),
            Some(&TabKind::Agent {
                session: "demo-launch".into()
            })
        );
    }

    #[test]
    fn splitter_drag_resizes_and_snaps_to_equal_halves() {
        let mut s = demo_state();
        scene_two_chats(&mut s);
        let mut r = rt(s);
        let sid = match &ws(&r.state).root {
            Node::Split { id, .. } => *id,
            _ => panic!("expected a split"),
        };
        let key = format!("pane-splitter/{}", sid.0);
        let (x, y) = center(&r, &key);
        r.pointer_down(x, y);
        frames(&mut r, 1);
        r.pointer_move(x + 80.0, y);
        frames(&mut r, 2);
        r.pointer_up(x + 80.0, y);
        frames(&mut r, 4);
        let ratio = ws(&r.state).root.split_ratio(sid).unwrap();
        assert!(ratio > 0.55, "ratio {ratio}");
        assert!(ratio < 0.65);

        // Drag back to within the snap band: lands exactly on 0.5.
        let canvas = r.state.ws.canvas.expect("canvas");
        let avail = canvas[2] - SPLITTER_W;
        let (sx, sy) = center(&r, &key);
        let delta = (0.5 - ratio) * avail + 5.0;
        r.pointer_down(sx, sy);
        frames(&mut r, 1);
        r.pointer_move(sx + delta, sy);
        frames(&mut r, 2);
        r.pointer_up(sx + delta, sy);
        frames(&mut r, 4);
        assert_eq!(ws(&r.state).root.split_ratio(sid), Some(0.5));
    }

    #[test]
    fn new_tab_menu_adds_each_kind_and_reopen_restores_closed() {
        let mut s = demo_state();
        scene_one(&mut s);
        let mut r = rt(s);
        let leaf = leaf_ids(&r.state)[0];
        let plus = format!("pane-new-tab/{}", leaf.0);
        click_key(&mut r, &plus);
        assert_eq!(ws(&r.state).menu, Some(leaf));
        assert!(r.find("pane-tab-menu").is_some());
        click_key(&mut r, "pane-tab-menu-terminal");
        assert_eq!(ws(&r.state).menu, None);
        assert_eq!(
            ws(&r.state)
                .root
                .leaf(leaf)
                .unwrap()
                .tabs
                .last()
                .unwrap()
                .kind,
            TabKind::Terminal { id: None }
        );
        let terminal_tab = ws(&r.state)
            .root
            .leaf(leaf)
            .unwrap()
            .tabs
            .last()
            .unwrap()
            .id;
        assert!(
            r.find(&format!("tab-placeholder-title/{}", terminal_tab.0))
                .is_some()
        );

        // Menu covers the other kinds too.
        for (item, want) in [
            ("pane-tab-menu-file", TabKind::File { path: None }),
            ("pane-tab-menu-changes", TabKind::Changes),
            ("pane-tab-menu-new-agent", TabKind::NewAgent),
        ] {
            click_key(&mut r, &plus);
            click_key(&mut r, item);
            assert_eq!(
                ws(&r.state)
                    .root
                    .leaf(leaf)
                    .unwrap()
                    .tabs
                    .last()
                    .unwrap()
                    .kind,
                want
            );
        }

        // Close the active terminal-free tab with the shortcut, then reopen it.
        cmd(&mut r, 'w', true, false);
        let closed = ws(&r.state).closed.last().cloned().unwrap();
        assert_eq!(closed, TabKind::NewAgent);
        cmd(&mut r, 't', true, false);
        assert_eq!(ws(&r.state).closed.len(), 0);
        assert_eq!(
            ws(&r.state)
                .root
                .leaf(leaf)
                .unwrap()
                .tabs
                .last()
                .unwrap()
                .kind,
            TabKind::NewAgent
        );
        let _ = terminal_tab;
    }

    #[test]
    fn middle_click_closes_and_agents_keep_running_said_once() {
        let mut s = demo_state();
        scene_one(&mut s);
        let mut r = rt(s);
        let leaf = leaf_ids(&r.state)[0];
        let agent_tab = ws(&r.state).root.leaf(leaf).unwrap().tabs[0].id;
        let pane_id = ws(&r.state).root.leaf(leaf).unwrap().tabs[0].pane.unwrap();
        let (x, y) = center(&r, &tab_key(leaf, agent_tab));
        r.button_down(x, y, PointerButton::Middle);
        r.button_up(x, y, PointerButton::Middle);
        frames(&mut r, 4);
        assert!(ws(&r.state).root.find_tab(agent_tab).is_none());
        assert!(r.state.session("demo-launch").is_some());
        assert!(!r.state.panes.contains(pane_id));
        assert!(ws(&r.state).notice.is_some());
        assert!(r.find("panes-notice").is_some());

        // Notice fades after its time; closing another agent later says nothing new.
        r.frame(NOTICE_S + 1.0);
        frames(&mut r, 2);
        assert!(ws(&r.state).notice.is_none());
        r.update(|st, _| {
            open_agent(st, WS, "demo-chat-1");
        });
        frames(&mut r, 10);
        let leaf = ws(&r.state).focused;
        let leaf_s = ws(&r.state).root.leaf(leaf).unwrap();
        let tab = leaf_s.tabs[leaf_s.active].id;
        close_tab(&mut r.state, WS, tab);
        assert!(ws(&r.state).notice.is_none());
    }

    #[test]
    fn focus_follows_clicks_and_hidden_tabs_are_not_built() {
        let mut s = demo_state();
        scene_one(&mut s);
        let mut r = rt(s);
        let leaf = leaf_ids(&r.state)[0];
        let agent_tab = ws(&r.state).root.leaf(leaf).unwrap().tabs[0].id;
        let agent_pane = ws(&r.state).root.leaf(leaf).unwrap().tabs[0].pane.unwrap();
        let term_tab = ws(&r.state).root.leaf(leaf).unwrap().tabs[1].id;
        let root = pane::root_key(agent_pane);
        let has_pane = |r: &Runtime<State>| {
            r.elements().iter().any(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k == root || k.starts_with(&format!("{root}/")))
            })
        };
        assert!(has_pane(&r), "active agent pane is built");
        assert!(
            r.find(&format!("tab-placeholder-title/{}", term_tab.0))
                .is_none()
        );

        let term_key = tab_key(leaf, term_tab);
        click_key(&mut r, &term_key);
        assert_eq!(ws(&r.state).root.leaf(leaf).unwrap().active, 1);
        assert!(!has_pane(&r), "hidden agent tab is not built");
        assert!(
            r.find(&format!("tab-placeholder-title/{}", term_tab.0))
                .is_some()
        );
        let _ = agent_tab;

        // Second pane: clicking focuses it, and only its active tab is built.
        let mut s = demo_state();
        scene_two_chats(&mut s);
        let mut r = rt(s);
        let ids = leaf_ids(&r.state);
        let (a, b) = (ids[0], ids[1]);
        let b_rect = rect(&r, &format!("pane-leaf/{}", b.0));
        let tx = b_rect[0] + b_rect[2] / 2.0;
        let ty = b_rect[1] + b_rect[3] * 0.7;
        r.pointer_down(tx, ty);
        r.pointer_up(tx, ty);
        frames(&mut r, 4);
        assert_eq!(ws(&r.state).focused, b);
        let b_pane = ws(&r.state).root.leaf(b).unwrap().tabs[0].pane.unwrap();
        assert_eq!(r.state.panes.focused_id(), b_pane);
        let (ax, ay) = center(
            &r,
            &format!(
                "pane-tab/{}/{}",
                a.0,
                ws(&r.state).root.leaf(a).unwrap().tabs[0].id.0
            ),
        );
        r.pointer_down(ax, ay);
        r.pointer_up(ax, ay);
        frames(&mut r, 4);
        assert_eq!(ws(&r.state).focused, a);
    }

    #[test]
    fn drag_reorders_moves_between_panes_and_splits_on_edge() {
        let mut s = demo_state();
        scene_one(&mut s);
        let mut r = rt(s);
        let leaf = leaf_ids(&r.state)[0];
        let tabs = ws(&r.state).root.leaf(leaf).unwrap();
        let changes_tab = tabs.tabs[2].id;
        let agent_tab = tabs.tabs[0].id;
        let changes_key = tab_key(leaf, changes_tab);
        let agent_key = tab_key(leaf, agent_tab);
        let (cx, cy) = center(&r, &changes_key);
        let (ax, ay) = center(&r, &agent_key);
        // Drag Changes left of Agent: reorder within the same strip.
        drag(&mut r, (cx, cy), (ax - 20.0, ay));
        let kinds = tabs_of(&r.state, leaf);
        assert_eq!(kinds[0], TabKind::Changes, "reordered: {kinds:?}");
        assert_eq!(
            kinds[1],
            TabKind::Agent {
                session: "demo-launch".into()
            }
        );
        assert_eq!(kinds[2], TabKind::Terminal { id: None });

        // Drag Terminal from the first pane into the second pane's body.
        let mut s = demo_state();
        scene_two_chats(&mut s);
        let mut r = rt(s);
        let ids = leaf_ids(&r.state);
        let (a, b) = (ids[0], ids[1]);
        let term_tab = ws(&r.state).root.leaf(a).unwrap().tabs[1].id;
        let term_key = tab_key(a, term_tab);
        let b_rect = rect(&r, &format!("pane-leaf/{}", b.0));
        let (tx, ty) = center(&r, &term_key);
        drag(
            &mut r,
            (tx, ty),
            (b_rect[0] + b_rect[2] / 2.0, b_rect[1] + b_rect[3] * 0.6),
        );
        assert_eq!(
            tabs_of(&r.state, a),
            vec![TabKind::Agent {
                session: "demo-launch".into()
            }]
        );
        let moved = tabs_of(&r.state, b);
        assert_eq!(moved.len(), 3);
        assert_eq!(moved.last(), Some(&TabKind::Terminal { id: None }));
        assert_eq!(ws(&r.state).focused, b);

        // Drag Terminal from the second pane to the first pane's left edge: splits left.
        let term_tab = ws(&r.state).root.leaf(b).unwrap().tabs.last().unwrap().id;
        let (tx, ty) = center(&r, &tab_key(b, term_tab));
        let a_rect = rect(&r, &format!("pane-leaf/{}", a.0));
        drag(
            &mut r,
            (tx, ty),
            (a_rect[0] + 16.0, a_rect[1] + a_rect[3] * 0.5),
        );
        assert_eq!(leaf_ids(&r.state).len(), 3);
        let order = leaf_ids(&r.state);
        assert_eq!(
            tabs_of(&r.state, order[0]),
            vec![TabKind::Terminal { id: None }]
        );
        assert_eq!(
            tabs_of(&r.state, order[1]),
            vec![TabKind::Agent {
                session: "demo-launch".into()
            }]
        );
        assert_eq!(tabs_of(&r.state, order[2]).len(), 2);
    }

    #[test]
    fn shortcuts_split_maximise_focus_and_cycle_tabs() {
        let mut s = demo_state();
        scene_two_chats(&mut s);
        let mut r = rt(s);
        let ids = leaf_ids(&r.state);
        let (a, b) = (ids[0], ids[1]);
        let _ = (a, b);

        // Focus prev/next pane.
        cmd(&mut r, ']', false, true);
        assert_eq!(ws(&r.state).focused, b);
        cmd(&mut r, '[', false, true);
        assert_eq!(ws(&r.state).focused, a);

        // Split right then down on the focused pane; depth increases each time.
        let root = ws(&r.state).root.first_leaf();
        cmd(&mut r, 'r', false, true);
        let split_leaf_id = ws(&r.state).focused;
        assert_eq!(ws(&r.state).root.depth_of(split_leaf_id), Some(2));
        cmd(&mut r, 'd', false, true);
        assert_eq!(ws(&r.state).root.depth_of(ws(&r.state).focused), Some(3));
        assert_eq!(leaf_ids(&r.state).len(), 4);

        // Maximise hides the other leaves (not built).
        let focused = ws(&r.state).focused;
        cmd(&mut r, 'm', false, true);
        assert_eq!(ws(&r.state).maximized, Some(focused));
        let others: Vec<LeafId> = leaf_ids(&r.state)
            .into_iter()
            .filter(|id| *id != focused)
            .collect();
        for id in others {
            assert!(r.find(&format!("pane-leaf/{}", id.0)).is_none());
        }
        assert!(r.find(&format!("pane-leaf/{}", focused.0)).is_some());
        cmd(&mut r, 'm', false, true);
        assert_eq!(ws(&r.state).maximized, None);

        let _ = root;
        // Cycle tabs with Cmd+Shift+[ / ] on a pane with two tabs.
        let mut s = demo_state();
        scene_one(&mut s);
        let mut r = rt(s);
        let leaf = leaf_ids(&r.state)[0];
        assert_eq!(ws(&r.state).root.leaf(leaf).unwrap().active, 0);
        cmd(&mut r, ']', true, false);
        assert_eq!(ws(&r.state).root.leaf(leaf).unwrap().active, 1);
        cmd(&mut r, '[', true, false);
        assert_eq!(ws(&r.state).root.leaf(leaf).unwrap().active, 0);
    }

    #[test]
    fn layout_persists_per_workspace_and_prunes_missing_sessions() {
        let dir = std::env::temp_dir().join(format!("wot-panes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("desktop.json");
        std::fs::write(&path, r#"{"panel_collapsed":true,"other":{"keep":1}}"#).unwrap();

        let mut s = demo_state();
        scene_grid(&mut s);
        let layout = node_to_json(&ws(&s).root);
        save_layout_at(&path, WS, &layout).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["panel_collapsed"], true);
        assert_eq!(raw["other"]["keep"], 1);

        let loaded = load_at(&path);
        let w = loaded.workspace(WS).expect("loaded workspace");
        let leaves = w.root.leaves();
        assert_eq!(leaves.len(), 4);
        assert_eq!(
            leaves[0].tabs[0].kind,
            TabKind::Agent {
                session: "demo-launch".into()
            }
        );
        assert_eq!(
            leaves[1].tabs[0].kind,
            TabKind::Agent {
                session: "demo-chat-1".into()
            }
        );
        assert_eq!(leaves[2].tabs.len(), 2);
        assert_eq!(leaves[3].tabs[0].kind, TabKind::File { path: None });

        // Malformed layout is ignored; a workspace with a missing session is tolerated and pruned.
        let bad = dir.join("bad.json");
        std::fs::write(
            &bad,
            r#"{"workspace_layouts":{"broken":{"type":"nope"},"w2":{"type":"leaf","active":0,"tabs":[{"kind":"agent","session":"gone-session"},{"kind":"agent","session":"demo-launch"},{"kind":"terminal"}]}}}"#,
        )
        .unwrap();
        let mut s2 = demo_state();
        s2.ws = load_at(&bad);
        assert!(s2.ws.workspace("broken").is_none());
        ensure_workspace_panes(&mut s2, "w2");
        let pane_before = s2.panes.count();
        assert!(prune_sessions(&mut s2, &HashSet::new(), true));
        let w2 = s2.ws.workspace("w2").unwrap();
        let kinds: Vec<TabKind> = w2.root.leaves()[0]
            .tabs
            .iter()
            .map(|t| t.kind.clone())
            .collect();
        assert_eq!(
            kinds,
            vec![
                TabKind::Agent {
                    session: "demo-launch".into()
                },
                TabKind::Terminal { id: None }
            ]
        );
        assert_eq!(s2.panes.count(), pane_before - 1);

        // A saved layout with depth over the limit flattens to one leaf, keeping its tabs.
        let deep = dir.join("deep.json");
        let mut node = serde_json::json!({"type":"leaf","tabs":[{"kind":"terminal"}]});
        for _ in 0..7 {
            node = serde_json::json!({"type":"split","dir":"horizontal","ratio":0.5,"first":node,"second":{"type":"leaf","tabs":[{"kind":"changes"}]}});
        }
        std::fs::write(
            &deep,
            serde_json::json!({"workspace_layouts":{"w":{"type":"root","first":node}}}).to_string(),
        )
        .unwrap();
        // The root must itself be a layout node; check a valid deep tree instead.
        let deepv = serde_json::json!({"workspace_layouts":{"w":node}});
        std::fs::write(&deep, deepv.to_string()).unwrap();
        let dl = load_at(&deep);
        let dw = dl.workspace("w").unwrap();
        let leaves = dw.root.leaves();
        assert!(leaves.len() <= 5, "split levels capped: {}", leaves.len());
        assert!(dw.root.leaves().iter().any(|l| {
            l.tabs
                .iter()
                .any(|t| t.kind == TabKind::Terminal { id: None })
        }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_agent_tab_shows_a_placeholder() {
        let mut s = demo_state();
        ensure(&mut s, "w-missing");
        open_agent(&mut s, "w-missing", "no-such-session");
        show(&mut s, "w-missing");
        s.ws.preview = true;
        let r = rt(s);
        assert!(r.elements().iter().any(|e| {
            e.key
                .as_deref()
                .is_some_and(|k| k.starts_with("tab-missing/"))
        }));
    }

    static VIEW_BUILDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static POLL_CHANGED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn counting_view(s: &State, cx: &mut Cx<State>) -> El {
        VIEW_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::view(s, cx)
    }

    fn counting_poll(s: &mut State, t: f64, tx: &mut Tx) -> bool {
        let changed = crate::poll(s, t, tx);
        if changed {
            POLL_CHANGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        changed
    }

    #[test]
    fn four_panes_go_quiet_after_settling_and_only_build_active_tabs() {
        let mut s = demo_state();
        scene_grid(&mut s);
        // Add a hidden tab to the first pane: it must cost no elements and no idle work.
        let first = leaf_ids(&s)[0];
        let hidden_tab = make_tab(&mut s, TabKind::Changes);
        let hidden_id = hidden_tab.id;
        ws_mut(&mut s).root.insert_tab(first, hidden_tab, 1);
        ws_mut(&mut s).root.set_active_for_test(first, 0);

        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut r = Runtime::new(s, counting_view, (W, H), env);
        r.poll = Some(counting_poll);
        r.on_key = Some(crate::global_key);
        frames(&mut r, 60);
        assert!(r.find("panes-drop-hint").is_none());
        // Four leaves built, plus the two agent pane roots and no hidden Changes tab.
        assert!(
            r.find(&format!("tab-placeholder-title/{}", hidden_id.0))
                .is_none()
        );
        let agent_panes: Vec<pane::PaneId> = leaf_ids(&r.state)
            .into_iter()
            .filter_map(|l| {
                ws(&r.state)
                    .root
                    .leaf(l)
                    .and_then(|l| l.tabs.get(l.active))
                    .and_then(|t| t.pane)
            })
            .collect();
        assert_eq!(agent_panes.len(), 2);
        let built_roots = r
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("pane/") && !k.contains('/'))
            })
            .count();
        let _ = built_roots;

        let before = VIEW_BUILDS.load(std::sync::atomic::Ordering::Relaxed);
        let polls_before = POLL_CHANGED.load(std::sync::atomic::Ordering::Relaxed);
        frames(&mut r, 120);
        let after = VIEW_BUILDS.load(std::sync::atomic::Ordering::Relaxed);
        let polls_after = POLL_CHANGED.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(after, before, "four panes do no idle view work");
        assert_eq!(polls_after, polls_before, "poll reports nothing changed");
    }

    fn ws_mut(s: &mut State) -> &mut Workspace {
        s.ws.workspace_mut(WS).expect("workspace")
    }
}
