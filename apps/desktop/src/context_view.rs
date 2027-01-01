//! The Context tab: what fills the model's context window, and how it grew.
//!
//! One part (a tool, the messages, the system prompt…) is highlighted everywhere at once: in the
//! bar, the treemap, the steps and the lists. Pointing at it does so for a moment, a click keeps it.

use super::side_panel::{self, PAD, Tab, tokens};
use super::*;

#[derive(Debug, Default)]
pub(crate) struct Usage {
    pub(crate) used: u64,
    window: Option<u64>,
    compact_at: Option<u64>,
    /// Percent of the last prompt that came from the provider's cache.
    cache_hit: Option<f64>,
    estimated: bool,
    /// Largest first.
    parts: Vec<Part>,
    /// Oldest first.
    steps: Vec<Step>,
}

#[derive(Debug)]
struct Part {
    key: String,
    label: String,
    setup: bool,
    tokens: u64,
}

#[derive(Debug)]
struct Step {
    added: u64,
    total: u64,
    cached: u64,
    key: String,
}

impl Usage {
    pub(crate) fn parse(v: &serde_json::Value) -> Self {
        let num = |v: &serde_json::Value, k: &str| get(v, k).as_u64();
        let list = |k: &str| get(v, k).as_array().into_iter().flatten();
        Usage {
            used: num(v, "used").unwrap_or(0),
            window: num(v, "window").filter(|w| *w > 0),
            compact_at: num(v, "compact_at"),
            cache_hit: get(v, "cache_hit").as_f64(),
            estimated: get(v, "estimated").as_bool().unwrap_or(false),
            parts: list("parts")
                .map(|p| Part {
                    key: get_str(p, "key"),
                    label: get_str(p, "label"),
                    setup: get(p, "setup").as_bool().unwrap_or(false),
                    tokens: num(p, "tokens").unwrap_or(0),
                })
                .filter(|p| p.tokens > 0)
                .collect(),
            steps: list("steps")
                .map(|x| Step {
                    added: num(x, "added").unwrap_or(0),
                    total: num(x, "total").unwrap_or(0),
                    cached: num(x, "cached").unwrap_or(0),
                    key: get_str(x, "key"),
                })
                .collect(),
        }
    }

    fn sum(&self) -> u64 {
        self.parts.iter().map(|p| p.tokens).sum::<u64>().max(1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Mode {
    #[default]
    Added,
    Total,
    Cache,
}

#[derive(Default)]
pub(crate) struct Ui {
    /// Part under the pointer.
    hover: Option<String>,
    /// Part kept highlighted by a click.
    pub selected: Option<String>,
    mode: Mode,
    /// Step under the pointer.
    step: Option<usize>,
}

pub(crate) fn load(s: &mut State) -> bool {
    let Some(id) = side_panel::session(s) else {
        return false;
    };
    if s.demo {
        return side_panel::seed(&mut s.side.context, id, demo);
    }
    let op = serde_json::json!({ "type": "get_context_usage", "session": id });
    let rev = s.side.steps;
    side_panel::load(s, |side| &mut side.context, id, rev, op)
}

// ---------------------------------------------------------------- looks

/// Role colour of a part, before it is quietened. By name, so a part keeps its colour as it
/// grows; tools share the few left over.
fn role_hex(key: &str) -> &'static str {
    match key {
        "messages" | "summary" => "#5aa9ff",
        "replies" => TEXT2,
        "read" | "memory" => "#7ee0c3",
        "bash" | "skills" => AMBER,
        "edit" | "write" | "persona" => "#ff9b95",
        "tools" => "#3b82f6",
        "mcp" => "#8ee6a9",
        "system" | "other" => TEXT3,
        tool => {
            const TOOLS: [&str; 5] = [AMBER, "#8ee6a9", "#ff9b95", "#3b82f6", "#7ee0c3"];
            let sum: usize = tool.bytes().map(usize::from).sum();
            TOOLS[sum % TOOLS.len()]
        }
    }
}

/// Fill of a part: its colour sunk most of the way into the surface.
fn fill(key: &str, strength: f32) -> Color {
    c(SHELL_BG).mix(c(role_hex(key)), strength)
}

fn part_icon(key: &str) -> icons::Icon {
    use icons::Icon;
    match key {
        "messages" => Icon::MessageCircle,
        "replies" => Icon::Bot,
        "skills" | "skill" => Icon::Sparkles,
        "mcp" => Icon::Plug,
        "system" => Icon::Settings,
        "persona" => Icon::UserRound,
        "memory" => Icon::Brain,
        "summary" => Icon::Layers,
        "other" => Icon::Ellipsis,
        "bash" => Icon::Terminal,
        "read" => Icon::FileText,
        "edit" | "write" => Icon::Pencil,
        "grep" | "glob" | "search" => Icon::Search,
        key if key.starts_with("web") || key == "http" => Icon::Globe,
        _ => Icon::Wrench,
    }
}

/// `<0.1%`, `0.4%`, `62%`.
fn percent(part: u64, whole: u64) -> String {
    let p = part as f64 * 100.0 / whole.max(1) as f64;
    match p {
        p if p > 0.0 && p < 0.1 => "<0.1%".into(),
        p if p > 0.0 && p < 0.95 => format!("{p:.1}%"),
        p => format!("{p:.0}%"),
    }
}

fn number(size: f32, weight: f32) -> TextStyle {
    body(size, weight).features("'tnum' 1")
}

/// Pointing at and clicking an element that stands for a part.
fn linked(el: El, part: &str) -> El {
    let (over, press) = (part.to_string(), part.to_string());
    el.on_hover_change(move |st: &mut State, inside: bool, _tx: &mut Tx| {
        let hover = &mut st.side.context_ui.hover;
        if inside {
            *hover = Some(over.clone());
        } else if hover.as_deref() == Some(over.as_str()) {
            *hover = None;
        }
    })
    .on_press(move |st: &mut State| {
        let selected = &mut st.side.context_ui.selected;
        *selected = (selected.as_deref() != Some(press.as_str())).then(|| press.clone());
    })
}

/// 1 for the highlighted part (or while none is), dimmed for the rest.
fn emphasis(lit: Option<&str>, key: &str) -> f32 {
    if lit.is_none_or(|l| l == key) {
        1.0
    } else {
        0.35
    }
}

// ---------------------------------------------------------------- view

pub(crate) fn view(s: &State, w: f32) -> El {
    if side_panel::session(s).is_none() {
        return side_panel::no_chat("context", icons::Icon::Layers, "Nothing in context yet");
    }
    let usage = match side_panel::ready(&s.side.context, Tab::Context) {
        Ok(usage) => usage,
        Err(stand_in) => return stand_in,
    };
    if usage.used == 0 && usage.parts.is_empty() {
        return side_panel::no_chat("context", icons::Icon::Layers, "Nothing in context yet");
    }
    let ui = &s.side.context_ui;
    let lit = ui.hover.as_deref().or(ui.selected.as_deref());
    // Inside the padding and the surface's border.
    let w = w - 2.0 * PAD - 2.0;
    let mut page = col()
        .key("side-context")
        .w_full()
        .px(PAD)
        .py(PAD)
        .gap(20.0)
        .child(summary(usage, lit, w))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(heading("Context used"))
                .child(map(usage, lit, w)),
        );
    if !usage.steps.is_empty() {
        page = page.child(growth(usage, ui, lit, w));
    }
    for (name, setup) in [("Conversation", false), ("Setup & rules", true)] {
        if let Some(list) = list(usage, lit, name, setup) {
            page = page.child(list);
        }
    }
    side_panel::scroller("side-context-scroll").child(page)
}

/// How full the window is, as a number and a bar cut into the parts.
fn summary(usage: &Usage, lit: Option<&str>, w: f32) -> El {
    let share = usage
        .window
        .map(|window| usage.used as f32 / window as f32)
        .unwrap_or(0.0);
    let mut line = row().key("context-summary").w_full().gap(8.0).center_y();
    if let Some(window) = usage.window {
        line = line
            .child(side_panel::ring("context-ring", share, 18.0, c(SHELL_BG)))
            .child(
                text(percent(usage.used, window))
                    .key("context-percent")
                    .font(number(15.0, 600.0))
                    .color(c(TEXT)),
            );
    }
    let of = match usage.window {
        Some(window) => format!("{} / {}", tokens(usage.used), tokens(window)),
        None => format!("{} tokens", tokens(usage.used)),
    };
    line = line.child(
        text(of)
            .key("context-used")
            .font(number(13.0, 400.0))
            .color(c(TEXT2)),
    );
    if usage.estimated {
        line = line.child(
            el().key("context-estimated")
                .help("The split between parts is estimated from text length. The total comes from the model.")
                .child(
                    text("estimated")
                        .font(body(12.0, 400.0))
                        .color(c(TEXT3)),
                ),
        );
    }
    line = line.child(el().key("context-summary-grow").grow(1.0));
    if let Some(hit) = usage.cache_hit {
        line = line.child(
            text(format!("Cache hit {hit:.1}%"))
                .key("context-cache")
                .font(number(13.0, 400.0))
                .color(c(TEXT3)),
        );
    }

    let whole = usage.window.unwrap_or(usage.used).max(1) as f32;
    let filled = (usage.used as f32 / whole).min(1.0) * w;
    let sum = usage.sum() as f32;
    let mut parts = row().key("context-bar-parts").h_full();
    for p in &usage.parts {
        parts = parts.child(linked(
            el().key(format!("context-bar/{}", p.key))
                .w(filled * p.tokens as f32 / sum)
                .h_full()
                .shrink_by(0.0)
                .fill(fill(&p.key, 0.5))
                .opacity(emphasis(lit, &p.key))
                .motion(motion::SNAP),
            &p.key,
        ));
    }
    let mut bar = el().key("context-bar").w(w).h(14.0).child(
        el().key("context-bar-track")
            .pin(Some(0.0), Some(4.0), None, None)
            .w(w)
            .h(6.0)
            .radius(3.0)
            .clip_rounded(3.0)
            .fill(c(SURFACE2))
            .child(parts),
    );
    if let Some(at) = usage.compact_at.filter(|at| (*at as f32) < whole) {
        bar = bar.child(
            el().key("context-compact-mark")
                .label(format!("Compacts at {}", tokens(at)))
                .help(format!("Older messages are compacted at {}", tokens(at)))
                .pin(Some(at as f32 / whole * w - 5.0), Some(0.0), None, None)
                .size(10.0, 14.0)
                .center()
                .child(
                    el().key("context-compact-tick")
                        .size(2.0, 14.0)
                        .radius(1.0)
                        .fill(c(TEXT3)),
                ),
        );
    }
    col().w_full().gap(10.0).child(line).child(bar)
}

// ---------------------------------------------------------------- treemap

/// Rectangles `[x, y, w, h]` filling `w` × `h` in proportion to `weights` (largest first), each
/// as square as it gets: rows are laid along the shorter side for as long as that helps.
fn treemap(weights: &[f64], w: f32, h: f32) -> Vec<[f32; 4]> {
    let mut out = Vec::with_capacity(weights.len());
    let mut left: f64 = weights.iter().sum();
    let (mut x, mut y, mut w, mut h) = (0.0f64, 0.0f64, w as f64, h as f64);
    let mut at = 0;
    while at < weights.len() && left > 0.0 && w > 0.0 && h > 0.0 {
        let side = w.min(h);
        let scale = w * h / left;
        // Worst aspect ratio of a row holding `n` tiles of `sum` weight.
        let worst = |n: usize, sum: f64| {
            let depth = sum * scale / side;
            weights[at..at + n]
                .iter()
                .map(|v| {
                    let len = v * scale / depth;
                    (len / depth).max(depth / len)
                })
                .fold(0.0, f64::max)
        };
        let (mut n, mut sum) = (1, weights[at]);
        while at + n < weights.len() {
            let more = sum + weights[at + n];
            if worst(n + 1, more) > worst(n, sum) {
                break;
            }
            n += 1;
            sum = more;
        }
        let depth = sum * scale / side;
        let mut along = 0.0;
        for v in &weights[at..at + n] {
            let len = v * scale / depth;
            out.push(if w >= h {
                [x, y + along, depth, len].map(|v| v as f32)
            } else {
                [x + along, y, len, depth].map(|v| v as f32)
            });
            along += len;
        }
        if w >= h {
            x += depth;
            w -= depth;
        } else {
            y += depth;
            h -= depth;
        }
        left -= sum;
        at += n;
    }
    out
}

const MAP_H: f32 = 132.0;
/// Parts below this area (a 16 px square) become one rest tile.
const MIN_TILE: f64 = 256.0;

fn map(usage: &Usage, lit: Option<&str>, w: f32) -> El {
    let sum = usage.sum();
    let area = (w * MAP_H) as f64 / sum as f64;
    let shown = usage
        .parts
        .iter()
        .take_while(|p| p.tokens as f64 * area >= MIN_TILE)
        .count();
    let rest: u64 = usage.parts[shown..].iter().map(|p| p.tokens).sum();
    let mut weights: Vec<f64> = usage.parts[..shown]
        .iter()
        .map(|p| p.tokens as f64)
        .collect();
    if rest > 0 {
        // Wide enough to see and point at.
        weights.push((rest as f64).max(MIN_TILE / area));
        // The rest can outweigh the last parts; the layout wants it in order.
    }
    let mut order: Vec<usize> = (0..weights.len()).collect();
    order.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]));
    let sorted: Vec<f64> = order.iter().map(|i| weights[*i]).collect();
    let mut tiles = el().key("context-map").w(w).h(MAP_H).shrink_by(0.0);
    for (i, [x, y, tw, th]) in order.into_iter().zip(treemap(&sorted, w, MAP_H)) {
        // A 2 px gutter between tiles, none around the map.
        let gap = |at: f32, len: f32, end: f32| if at + len < end - 0.5 { len - 2.0 } else { len };
        let (tw, th) = (gap(x, tw, w), gap(y, th, MAP_H));
        let tile = match usage.parts[..shown].get(i) {
            Some(p) => part_tile(p, sum, lit, tw, th),
            None => el()
                .key("context-tile-rest")
                .help(format!(
                    "{} smaller parts, {}",
                    usage.parts.len() - shown,
                    tokens(rest)
                ))
                .fill(c(SURFACE2)),
        };
        tiles = tiles.child(
            tile.pin(Some(x), Some(y), None, None)
                .size(tw.max(1.0), th.max(1.0))
                .radius(6.0)
                .motion(motion::SNAP),
        );
    }
    tiles
}

fn part_tile(p: &Part, sum: u64, lit: Option<&str>, w: f32, h: f32) -> El {
    let words = format!(
        "{}, {}, {}",
        p.label,
        percent(p.tokens, sum),
        tokens(p.tokens)
    );
    let on = lit == Some(p.key.as_str());
    let mut tile = linked(
        col()
            .key(format!("context-tile/{}", p.key))
            .role("button")
            .label(words.clone())
            .help(words)
            .clip_rounded(6.0)
            .fill(fill(&p.key, if on { 0.24 } else { 0.12 }))
            .opacity(emphasis(lit, &p.key).max(0.5)),
        &p.key,
    );
    let k = theme::text_scale();
    let icon = icons::icon(
        &format!("context-tile-icon/{}", p.key),
        part_icon(&p.key),
        14.0,
        c(TEXT2),
    );
    if w >= 72.0 * k && h >= 44.0 * k {
        tile = tile
            .px(8.0)
            .py(8.0)
            .gap(2.0)
            .child(
                row().w_full().gap(6.0).center_y().child(icon).child(
                    text(p.label.clone())
                        .font(body(13.0, 500.0))
                        .color(c(TEXT))
                        .shrink()
                        .min_w(0.0)
                        .truncate(),
                ),
            )
            .child(
                text(format!("{} · {}", percent(p.tokens, sum), tokens(p.tokens)))
                    .font(number(12.0, 400.0))
                    .color(c(TEXT2))
                    .truncate(),
            );
    } else if w >= 20.0 && h >= 20.0 {
        tile = tile.center().child(icon);
    }
    tile
}

// ---------------------------------------------------------------- steps

const BARS_H: f32 = 64.0;

/// What one bar stands for, and the height of the tallest. In Added the first step carries the
/// whole setup, which would flatten every other one, so it is cut to the tallest of the rest.
fn bar_scale(steps: &[Step], mode: Mode, first_is_setup: bool) -> u64 {
    let max = |f: fn(&Step) -> u64, from: usize| steps.iter().skip(from).map(f).max().unwrap_or(0);
    match mode {
        Mode::Added => match max(|x| x.added, first_is_setup as usize) {
            0 => max(|x| x.added, 0),
            peak => peak,
        },
        Mode::Total | Mode::Cache => max(|x| x.total, 0),
    }
    .max(1)
}

fn growth(usage: &Usage, ui: &Ui, lit: Option<&str>, w: f32) -> El {
    let mut modes = row()
        .key("context-modes")
        .px(2.0)
        .py(2.0)
        .gap(2.0)
        .radius(10.0)
        .fill(c(SURFACE));
    for (mode, name) in [
        (Mode::Added, "Added"),
        (Mode::Total, "Total"),
        (Mode::Cache, "Cache"),
    ] {
        let on = ui.mode == mode;
        modes = modes.child(
            el().key(format!("context-mode/{name}"))
                .role("button")
                .label(name)
                .a11y_selected(on)
                .h(24.0)
                .px(8.0)
                .center()
                .radius(8.0)
                .fill(c(if on { BUBBLE_BOT } else { SURFACE }))
                .motion(motion::SNAP)
                .focus_ring(1.5, 2.0, c(TEXT))
                .on_press(move |st: &mut State| st.side.context_ui.mode = mode)
                .child(
                    text(name)
                        .font(body(12.0, 500.0))
                        .color(c(if on { TEXT } else { TEXT3 })),
                ),
        );
    }
    let head = row()
        .w_full()
        .center_y()
        .child(heading("Added over time").grow(1.0))
        .child(modes);

    // The latest steps that fit, a bar and its gap being at least 6 px.
    let fit = ((w / 6.0) as usize).max(1);
    let from = usage.steps.len().saturating_sub(fit);
    let steps = &usage.steps[from..];
    let slot = (w / steps.len() as f32).min(24.0);
    let gap = if slot > 9.0 { 3.0 } else { 2.0 };
    let peak = bar_scale(steps, ui.mode, from == 0);
    let mut bars = row().key("context-bars").w_full().h(BARS_H);
    for (i, step) in steps.iter().enumerate() {
        let at = from + i;
        let value = match ui.mode {
            Mode::Added => step.added,
            Mode::Total => step.total,
            Mode::Cache => step.cached,
        };
        let height = |v: u64| (v as f32 / peak as f32).min(1.0) * BARS_H;
        let cut = ui.mode == Mode::Added && value > peak;
        let strength = if cut { 0.15 } else { 0.45 };
        let mut bar = el()
            .key(format!("context-step-fill/{at}"))
            .pin(Some(0.0), None, None, Some(0.0))
            .size(
                slot - gap,
                height(value).max(if value > 0 { 2.0 } else { 0.0 }),
            )
            .radius(2.0)
            .fill(match ui.mode {
                Mode::Cache => c(TEXT3),
                _ => fill(&step.key, strength),
            })
            .motion(motion::SNAP);
        if ui.step != Some(at) {
            bar = bar.opacity(emphasis(lit, &step.key));
        }
        let over = step.key.clone();
        let pick = step.key.clone();
        let mut column = el()
            .key(format!("context-step/{at}"))
            .role("button")
            .label(format!("#{}", at + 1))
            .w(slot)
            .h_full()
            .shrink_by(0.0)
            .on_hover_change(move |st: &mut State, inside: bool, _tx: &mut Tx| {
                let ui = &mut st.side.context_ui;
                if inside {
                    ui.step = Some(at);
                    ui.hover = Some(over.clone());
                } else if ui.step == Some(at) {
                    ui.step = None;
                    if ui.hover.as_deref() == Some(over.as_str()) {
                        ui.hover = None;
                    }
                }
            })
            .on_press(move |st: &mut State| {
                let selected = &mut st.side.context_ui.selected;
                *selected = (selected.as_deref() != Some(pick.as_str())).then(|| pick.clone());
            });
        if ui.mode == Mode::Cache {
            // The prompt the cached share is part of.
            column = column.child(
                el().key(format!("context-step-whole/{at}"))
                    .pin(Some(0.0), None, None, Some(0.0))
                    .size(slot - gap, height(step.total))
                    .radius(2.0)
                    .fill(c(SURFACE2)),
            );
        }
        bars = bars.child(column.child(bar));
    }

    let caption = |key: &str, words: String| {
        text(words)
            .key(key.to_string())
            .font(number(12.0, 400.0))
            .color(c(TEXT3))
    };
    let foot = row().key("context-steps-foot").w_full().gap(8.0);
    let foot = match ui.step.and_then(|i| Some((i, usage.steps.get(i)?))) {
        Some((i, x)) => foot
            .child(caption("context-step-now", format!("#{}", i + 1)).color(c(TEXT2)))
            .child(
                caption(
                    "context-step-values",
                    format!(
                        "+{} added · {} total · {} cached",
                        tokens(x.added),
                        tokens(x.total),
                        tokens(x.cached)
                    ),
                )
                .color(c(TEXT2)),
            ),
        None => {
            let (first, last) = (&steps[0], &steps[steps.len() - 1]);
            let middle = match ui.mode {
                Mode::Added => format!("peak +{}", tokens(peak)),
                _ => format!("peak {}", tokens(peak)),
            };
            let foot = foot
                .child(caption(
                    "context-step-first",
                    format!("#{} · {}", from + 1, tokens(first.total)),
                ))
                .child(el().key("context-foot-a").grow(1.0));
            if steps.len() == 1 {
                foot
            } else {
                foot.child(caption("context-step-peak", middle))
                    .child(el().key("context-foot-b").grow(1.0))
                    .child(caption(
                        "context-step-last",
                        format!("#{} · {}", usage.steps.len(), tokens(last.total)),
                    ))
            }
        }
    };
    col()
        .key("context-growth")
        .w_full()
        .gap(8.0)
        .child(head)
        .child(bars)
        .child(foot)
}

// ---------------------------------------------------------------- lists

fn heading(words: &str) -> El {
    text(words.to_string())
        .font(body(13.0, 600.0))
        .color(c(TEXT2))
}

fn list(usage: &Usage, lit: Option<&str>, name: &str, setup: bool) -> Option<El> {
    let parts: Vec<&Part> = usage.parts.iter().filter(|p| p.setup == setup).collect();
    let total: u64 = parts.iter().map(|p| p.tokens).sum();
    let largest = parts.first()?.tokens.max(1);
    let sum = usage.sum();
    let k = theme::text_scale();
    let figure = |words: String, w: f32, ink: &str| {
        text(words)
            .font(number(13.0, 400.0))
            .color(c(ink))
            .w(w * k)
            .shrink_by(0.0)
            .align(Align::End)
    };
    let mut out = col().key(format!("context-list/{name}")).w_full().child(
        row()
            .w_full()
            .pb(6.0)
            .center_y()
            .child(heading(name).grow(1.0))
            .child(figure(percent(total, sum), 48.0, TEXT3))
            .child(figure(tokens(total), 48.0, TEXT2)),
    );
    for p in parts {
        let on = lit == Some(p.key.as_str());
        out = out.child(
            linked(
                row()
                    .key(format!("context-row/{}", p.key))
                    .role("button")
                    .label(format!("{}, {}", p.label, tokens(p.tokens)))
                    .a11y_selected(on)
                    .w_full()
                    .h(30.0 * k)
                    .gap(8.0)
                    .center_y()
                    .radius(8.0)
                    .focus_ring(1.5, 0.0, c(TEXT))
                    .motion(motion::SNAP)
                    .opacity(emphasis(lit, &p.key).max(0.5)),
                &p.key,
            )
            .child(icons::icon(
                &format!("context-row-icon/{}", p.key),
                part_icon(&p.key),
                14.0,
                c(SHELL_BG).mix(c(role_hex(&p.key)), 0.6),
            ))
            .child(
                text(p.label.clone())
                    .font(body(13.0, 400.0))
                    .color(c(TEXT))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate(),
            )
            .child(
                row().w(56.0).h(4.0).shrink_by(0.0).child(
                    el().key(format!("context-row-bar/{}", p.key))
                        .w((p.tokens as f32 / largest as f32 * 56.0).max(2.0))
                        .h(4.0)
                        .radius(2.0)
                        .fill(fill(&p.key, 0.45)),
                ),
            )
            .child(figure(percent(p.tokens, sum), 40.0, TEXT3))
            .child(figure(tokens(p.tokens), 40.0, TEXT2)),
        );
    }
    Some(out)
}

// ---------------------------------------------------------------- demo

fn demo() -> Usage {
    let part = |(key, label, setup, tokens): (&str, &str, bool, u64)| serde_json::json!({ "key": key, "label": label, "setup": setup, "tokens": tokens });
    let parts: Vec<_> = [
        ("read", "Read", false, 21_400),
        ("bash", "Bash", false, 11_200),
        ("tools", "Tool definitions", true, 7_900),
        ("replies", "Replies", false, 6_300),
        ("edit", "Edit", false, 4_100),
        ("system", "System prompt", true, 3_200),
        ("mcp", "MCP tools", true, 2_400),
        ("messages", "Your messages", false, 1_300),
        ("skills", "Skills", true, 866),
        ("persona", "AGENTS.md", true, 640),
        ("memory", "Memory", true, 68),
        ("react", "React", false, 26),
    ]
    .into_iter()
    .map(part)
    .collect();
    let added = [
        (14_300, "tools"),
        (1_200, "replies"),
        (5_400, "read"),
        (3_100, "read"),
        (700, "bash"),
        (8_000, "read"),
        (2_300, "bash"),
        (900, "messages"),
        (4_100, "edit"),
        (1_500, "replies"),
        (6_200, "bash"),
        (400, "replies"),
        (4_900, "read"),
        (2_000, "bash"),
        (1_100, "replies"),
        (2_600, "read"),
        (700, "messages"),
    ];
    let mut total = 0;
    let steps: Vec<_> = added
        .into_iter()
        .map(|(added, key)| {
            let cached = total;
            total += added;
            serde_json::json!({ "added": added, "total": total, "cached": cached, "key": key })
        })
        .collect();
    Usage::parse(&serde_json::json!({
        "used": 59_400, "window": 1_000_000, "compact_at": 850_000, "cache_hit": 90.6,
        "estimated": true, "parts": parts, "steps": steps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn treemap_fills_the_area_in_proportion_without_overlap() {
        let weights = [60.0, 25.0, 10.0, 3.0, 2.0];
        let tiles = treemap(&weights, 340.0, 130.0);
        assert_eq!(tiles.len(), weights.len());
        for (i, a) in tiles.iter().enumerate() {
            let want = weights[i] / 100.0 * 340.0 * 130.0;
            assert!((a[2] as f64 * a[3] as f64 - want).abs() < 1.0);
            assert!(a[0] >= 0.0 && a[0] + a[2] <= 340.1 && a[1] >= 0.0 && a[1] + a[3] <= 130.1);
            for b in &tiles[i + 1..] {
                let apart = a[0] + a[2] <= b[0] + 0.01
                    || b[0] + b[2] <= a[0] + 0.01
                    || a[1] + a[3] <= b[1] + 0.01
                    || b[1] + b[3] <= a[1] + 0.01;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        assert!(treemap(&[], 10.0, 10.0).is_empty());
    }

    #[test]
    fn the_first_step_does_not_flatten_the_others() {
        let usage = demo();
        assert_eq!(bar_scale(&usage.steps, Mode::Added, true), 8_000);
        assert_eq!(bar_scale(&usage.steps, Mode::Total, true), 59_400);
        // Alone, it is the scale.
        assert_eq!(bar_scale(&usage.steps[..1], Mode::Added, true), 14_300);
    }

    #[test]
    fn shares_keep_small_parts_honest() {
        assert_eq!(percent(1, 10_000), "<0.1%");
        assert_eq!(percent(40, 10_000), "0.4%");
        assert_eq!(percent(6_200, 10_000), "62%");
        assert_eq!(percent(0, 0), "0%");
    }

    #[test]
    fn parse_keeps_fields_and_drops_empty_parts() {
        let u = Usage::parse(&serde_json::json!({
            "used": 59_400, "window": 1_000_000, "compact_at": 850_000,
            "cache_hit": 90.56, "estimated": true,
            "parts": [
                { "key": "read", "label": "Read", "tokens": 21_400 },
                { "key": "gone", "label": "Gone", "tokens": 0 },
                { "key": "system", "label": "System", "setup": true, "tokens": 3_200 }
            ],
            "steps": [{ "added": 1_200, "total": 1_200, "cached": 0, "key": "replies" }]
        }));
        assert_eq!(u.used, 59_400);
        assert_eq!(u.window, Some(1_000_000));
        assert_eq!(u.compact_at, Some(850_000));
        assert_eq!(u.cache_hit, Some(90.56));
        assert!(u.estimated);
        assert_eq!(u.parts.len(), 2, "zero-token parts dropped");
        assert!(u.parts[1].setup);
        assert_eq!(u.steps.len(), 1);
        assert_eq!(u.steps[0].key, "replies");
        // A zero window means "unknown", not division by zero.
        assert_eq!(
            Usage::parse(&serde_json::json!({ "window": 0 })).window,
            None
        );
    }

    #[test]
    fn charts_and_lists_link_on_hover_selection_and_mode() {
        let env = rune::Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut s = crate::demo_state();
        side_panel::scene(&mut s, Some(Tab::Context));
        let mut r = rune::Runtime::new(s, crate::view, (1280.0, 800.0), env);
        r.poll = Some(crate::poll);
        r.frame(0.0);
        for _ in 0..20 {
            r.frame(1.0 / 60.0);
        }
        let rect = |r: &rune::Runtime<crate::State>, key: &str| {
            r.elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{key} mounted"))
                .rect
        };
        let click = |r: &mut rune::Runtime<crate::State>, key: &str| {
            let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} pressable"));
            r.pointer_down(x, y);
            r.pointer_up(x, y);
            for _ in 0..8 {
                r.frame(1.0 / 60.0);
            }
        };
        // Hovering a treemap tile lights the same part everywhere.
        let t = rect(&r, "context-tile/read");
        r.pointer_move(t[0] + t[2] / 2.0, t[1] + t[3] / 2.0);
        for _ in 0..8 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.side.context_ui.hover.as_deref(), Some("read"));
        r.pointer_move(4.0, 4.0);
        for _ in 0..8 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.side.context_ui.hover, None);
        // Hovering a bar marks that step and its part.
        let b = rect(&r, "context-step/5");
        r.pointer_move(b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        for _ in 0..8 {
            r.frame(1.0 / 60.0);
        }
        assert_eq!(r.state.side.context_ui.step, Some(5));
        assert_eq!(r.state.side.context_ui.hover.as_deref(), Some("read"));
        // Clicking selects and persists after the pointer leaves.
        click(&mut r, "context-row/bash");
        assert_eq!(r.state.side.context_ui.selected.as_deref(), Some("bash"));
        click(&mut r, "context-tile/edit");
        assert_eq!(r.state.side.context_ui.selected.as_deref(), Some("edit"));
        click(&mut r, "context-row/edit");
        assert_eq!(
            r.state.side.context_ui.selected, None,
            "pressing again clears"
        );
        // Mode buttons switch the bars between Added, Total and Cache.
        click(&mut r, "context-mode/Total");
        assert_eq!(r.state.side.context_ui.mode, Mode::Total);
        click(&mut r, "context-mode/Cache");
        assert_eq!(r.state.side.context_ui.mode, Mode::Cache);
        click(&mut r, "context-mode/Added");
        assert_eq!(r.state.side.context_ui.mode, Mode::Added);
    }
}
