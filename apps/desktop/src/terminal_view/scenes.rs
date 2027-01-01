//! Snapshot scenes: a shell session, a dense full-screen program, an ended shell.

use super::*;
use serde_json::Value;

/// A run styled by words: `bold`, `italic`, `underline`, `inverse`, `fg:COLOUR`, `bg:COLOUR`.
pub(super) fn run(text: &str, style: &str) -> Value {
    let cols: u16 = text.chars().map(screen::char_width).sum();
    let mut run = json!({"text": text, "cols": cols});
    for word in style.split_whitespace() {
        match word.split_once(':') {
            Some((key, colour)) => run[key] = json!(colour),
            None => run[word] = json!(true),
        }
    }
    run
}

fn show(s: &mut State, size: (u16, u16), cursor: Option<(u16, u16)>, rows: Vec<Vec<Value>>) {
    s.connected = true;
    let info = json!({"id": "demo", "target": {"project": "wot"}, "title": "zsh", "cols": size.0, "rows": size.1});
    sync(s, &[info]);
    let lines: Vec<Value> = (0..)
        .zip(rows)
        .map(|(row, runs)| json!({"row": row, "runs": runs}))
        .collect();
    let frame = json!({"full": true, "cols": size.0, "rows": size.1, "cursor": cursor,
        "scrollback": 120, "lines": lines});
    handle(
        s,
        &json!({"type": "terminal_output", "terminal": "demo", "frame": frame}),
    );
    s.terminals.scene = Some("demo".into());
}

fn session() -> Vec<Vec<Value>> {
    let prompt = |command: &str| {
        vec![
            run("~/work/wot", "bold fg:4"),
            run(" main ", "fg:5"),
            run("❯ ", "bold fg:2"),
            run(command, ""),
        ]
    };
    let file = |mark: &str, style: &str, name: &str| vec![run(mark, style), run(name, "")];
    vec![
        prompt("git status --short"),
        file(" M ", "fg:1", "crates/daemon/src/work/terminals.rs"),
        file(" M ", "fg:1", "crates/protocol/src/work.rs"),
        file("?? ", "fg:1", "crates/daemon/tests/terminals.rs"),
        prompt("cargo test -p wot-daemon terminals"),
        vec![
            run("   Compiling", "bold fg:10"),
            run(" wot-daemon v0.1.0", ""),
        ],
        vec![
            run("    Finished", "bold fg:10"),
            run(" `test` profile in 8.21s", ""),
        ],
        vec![],
        vec![run("running 3 tests", "")],
        vec![
            run("test frames_carry_only_changed_rows ... ", ""),
            run("ok", "fg:2"),
        ],
        vec![
            run("test a_resize_reaches_the_shell ... ", ""),
            run("ok", "fg:2"),
        ],
        vec![
            run("test 日本語 and emoji 🚀 keep their columns ... ", ""),
            run("FAILED", "fg:1"),
        ],
        vec![],
        vec![
            run("warning", "bold fg:11"),
            run(": unused variable: ", "bold"),
            run("`cols`", "bold"),
        ],
        vec![
            run("  --> ", "bold fg:12"),
            run("src/work/terminals.rs:214:9", ""),
        ],
        vec![run("   |", "bold fg:12")],
        vec![
            run("214", "bold fg:12"),
            run(" | ", "bold fg:12"),
            run("    let cols = frame.cols;", ""),
        ],
        vec![
            run("   |         ", "bold fg:12"),
            run("^^^^", "bold fg:11"),
            run(" help: prefix it with an underscore", "fg:11"),
        ],
        vec![],
        vec![
            run("Docs: ", "fg:8"),
            run("https://doc.rust-lang.org/cargo", "underline fg:6"),
            run("  italic", "italic"),
            run("  inverse ", "inverse"),
        ],
        prompt("ls -la --color"),
        vec![
            run("drwxr-xr-x  ", "fg:8"),
            run("crates", "bold fg:4"),
            run("  ", ""),
            run("run.sh", "bold fg:2"),
            run("  ", ""),
            run("link", "fg:6"),
            run(" -> target", ""),
        ],
        prompt(""),
    ]
}

pub(crate) fn shell(s: &mut State) {
    show(s, (80, 32), Some((18, 22)), session());
}

pub(crate) fn ended(s: &mut State) {
    let mut rows = session();
    rows.truncate(12);
    show(s, (80, 32), None, rows);
    sync(
        s,
        &[json!({"id": "demo", "target": {"project": "wot"}, "title": "zsh", "exit_code": 101})],
    );
}

/// Panes, meters, a table, every kind of colour and box drawing on every row.
pub(super) fn dense(cols: u16, rows: u16, tick: usize) -> Vec<Vec<Value>> {
    let side = 24;
    let rest = usize::from(cols) - side - 3;
    let edge = |l: &str, m: &str, r: &str, title: &str| {
        let fill = "─".repeat(rest - title.chars().count() - 1);
        vec![
            run(l, "fg:8"),
            run(&"─".repeat(side), "fg:8"),
            run(m, "fg:8"),
            run("─", "fg:8"),
            run(title, "bold fg:14"),
            run(&fill, "fg:8"),
            run(r, "fg:8"),
        ]
    };
    let mut out = vec![edge("╭", "┬", "╮", " processes ")];
    for i in 0..usize::from(rows) - 3 {
        let mut line = vec![run("│", "fg:8")];
        if i < 16 {
            // A meter per row: label, bar in true colour, value.
            let value = (i * 37 + tick * 3) % 20;
            line.push(run(&format!(" cpu{i:<2} "), &format!("fg:{i}")));
            for cell in 0..16 {
                let colour = format!("#{:02x}{:02x}60", 60 + cell * 11, 220 - cell * 9);
                let on = cell < value;
                line.push(run(
                    if on { "█" } else { "░" },
                    &format!("fg:{}", if on { &colour } else { "238" }),
                ));
            }
            line.push(run(" ", ""));
        } else {
            // The 256 colour cube as backgrounds.
            for cell in 0..side {
                line.push(run(
                    " ",
                    &format!("bg:{}", 16 + ((i - 16) * side + cell + tick) % 216),
                ));
            }
        }
        line.push(run("│", "fg:8"));
        let selected = if i == 6 { "inverse " } else { "" };
        let body = format!(
            " {:>6}  {:<10} {:>5.1}%  ",
            4000 + i * 13 + tick,
            ["root", "wotd", "nobody"][i % 3],
            (i * 7 % 100) as f32 / 1.3
        );
        let name = [
            "wotd --web",
            "cargo build",
            "rust-analyzer",
            "nvim main.rs",
            "sshd",
        ][i % 5];
        let left = rest - body.chars().count();
        line.push(run(&body, &format!("{selected}fg:{}", [7, 2, 3][i % 3])));
        let bold = ["", "bold", "italic"][i % 3];
        line.push(run(
            &format!("{name:<left$}"),
            &format!("{selected}{bold} fg:{}", 9 + i % 7),
        ));
        line.push(run("│", "fg:8"));
        out.push(line);
    }
    out.push(edge("╰", "┴", "╯", " load 1.42 "));
    let keys = [
        ("F1", "Help"),
        ("F3", "Search"),
        ("F5", "Tree"),
        ("F9", "Kill"),
        ("F10", "Quit"),
    ];
    out.push(
        keys.iter()
            .flat_map(|(key, name)| [run(key, "bold"), run(&format!("{name:<7}"), "fg:0 bg:6")])
            .collect(),
    );
    out
}

pub(crate) fn tui(s: &mut State) {
    show(s, (70, 32), None, dense(70, 32, 0));
}
