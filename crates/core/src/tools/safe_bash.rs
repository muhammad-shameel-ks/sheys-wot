//! Decides whether a bash command is safe enough to run without asking, in three tiers:
//!
//! - `ReadOnly`: every segment is a known read-only command (`ls`, `cat`, `git status`, …)
//!   with no writer/executor flags, no substitutions, and reads that stay inside the
//!   workspace (unless `global_access`, where reads anywhere are free — parity with the
//!   `read` tool). Input redirects (`< file`) count as reads.
//! - `WorkspaceWrite`: additionally, commands whose writes stay inside the workspace:
//!   `mkdir`/`touch`/`cp`/`mv`/`tee` with workspace-contained targets, `sed -i` on
//!   workspace files, output redirects (`> file`, `>> file`) to workspace paths, and
//!   build/test runners (`cargo build/test/…`, `npm run/test/…`) — workspace code is
//!   already trusted at this level via the `edit` tool in `auto` mode.
//! - `NotSafe`: everything else (`rm`, `git commit/push`, installs, network tools,
//!   writes outside the workspace, anything unparseable). The user gets asked.
//!
//! A chained/piped command's tier is the max of its segments; any `NotSafe` segment
//! poisons the whole command. This is deliberately conservative: anything it cannot
//! fully understand is "not safe", which just means the user gets asked. It is a
//! convenience filter, not a security boundary (that is the sandbox's job): it parses
//! quoting, splits compound commands, and requires every segment to be understood.

use std::path::Path;

/// How safe one bash command is, for deciding whether it may run without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BashTier {
    /// Only reads; free in every approval mode.
    ReadOnly,
    /// Writes, but only inside the workspace; free in `auto` (and `yolo`).
    WorkspaceWrite,
    /// Anything else: ask (or the guardian, unattended).
    NotSafe,
}

/// Commands that only read and print, whatever their arguments (apart from the path guard).
const READ_ONLY: &[&str] = &[
    "ls",
    "pwd",
    "cat",
    "head",
    "tail",
    "wc",
    "echo",
    "printf",
    "true",
    "false",
    "date",
    "whoami",
    "uname",
    "which",
    "stat",
    "file",
    "du",
    "df",
    "nl",
    "uniq",
    "cut",
    "tr",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "id",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "tac",
    "rev",
    "column",
    "seq",
    "expr",
    "hostname",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "jq",
    "tree",
    "sort",
    "find",
    "ps",
    "printenv",
    "git",
];

/// Git subcommands that never modify the repository or run external programs.
/// (`branch`/`tag`/`remote`/`stash` are handled separately: only their listing
/// forms are read-only.)
const GIT_READ_ONLY: &[&str] = &[
    "status",
    "diff",
    "log",
    "show",
    "rev-parse",
    "ls-files",
    "blame",
    "describe",
    "shortlog",
    "grep",
];

/// Build/test runner subcommands trusted at `WorkspaceWrite` (they run workspace
/// code, which `auto` already trusts via `edit`). Installs and other
/// package-modifying subcommands are deliberately absent.
const CARGO_RUNNERS: &[&str] = &["build", "test", "check", "clippy", "fmt", "run"];
const SCRIPT_RUNNERS: &[&str] = &["run", "test", "build", "start"];

/// One compound-command segment: its argv plus its redirects (`>`/`>>` targets in
/// `out`, `<` targets in `inp`; `/dev/null` and fd dups are not recorded).
struct Segment {
    words: Vec<String>,
    out: Vec<String>,
    inp: Vec<String>,
}

/// Arguments that turn an otherwise read-only command into a writer or an executor.
fn forbidden_arg(cmd: &str, arg: &str) -> bool {
    match cmd {
        "find" => matches!(
            arg,
            "-exec" | "-execdir" | "-ok" | "-okdir" | "-delete" | "-fprint" | "-fprint0" | "-fls"
        ),
        "sort" => {
            arg == "-o"
                || arg.starts_with("--output")
                || (arg.starts_with("-o") && !arg.starts_with("--"))
        }
        "tree" => arg == "-o" || arg.starts_with("--output"),
        "rg" => arg.starts_with("--pre") || arg.starts_with("--hostname-bin"),
        "git" => arg.starts_with("--output") || arg == "--ext-diff" || arg.starts_with("--exec"),
        _ => false,
    }
}

/// True when `command` can run without approval in any mode: every part is a known
/// read-only command and it stays inside `workspace`.
pub fn is_read_only(command: &str, workspace: &Path) -> bool {
    classify(command, workspace) == BashTier::ReadOnly
}

/// Classify `command` against `workspace` (reads and writes confined to it).
pub fn classify(command: &str, workspace: &Path) -> BashTier {
    classify_for(command, workspace, false)
}

/// Like [`classify`], but with `global_access` (quick chats) reads anywhere are
/// free, matching the `read` tool. Writes still have to stay in the workspace.
pub fn classify_for(command: &str, workspace: &Path, global_access: bool) -> BashTier {
    let Some(segments) = split(command) else {
        return BashTier::NotSafe;
    };
    if segments.is_empty() {
        return BashTier::NotSafe;
    }
    segments
        .iter()
        .map(|s| segment_tier(s, workspace, global_access))
        .max()
        .unwrap_or(BashTier::NotSafe)
}

fn segment_tier(seg: &Segment, workspace: &Path, global: bool) -> BashTier {
    // Redirects are part of the segment's effect, whatever the command does.
    if seg.out.iter().any(|t| !write_contained(t, workspace)) {
        return BashTier::NotSafe;
    }
    if !global && seg.inp.iter().any(|t| !read_path_ok(t, workspace, false)) {
        return BashTier::NotSafe;
    }
    let floor = if seg.out.is_empty() {
        BashTier::ReadOnly
    } else {
        BashTier::WorkspaceWrite
    };
    let words = strip_assignments(&seg.words);
    let Some((cmd, args)) = words.split_first() else {
        return BashTier::NotSafe;
    };
    command_tier(cmd, args, workspace, global).max(floor)
}

/// Drop leading `NAME=value` environment assignments (`FOO=1 ls …`).
fn strip_assignments(words: &[String]) -> &[String] {
    let mut rest = words;
    while let Some((first, tail)) = rest.split_first() {
        match first.split_once('=') {
            Some((name, _))
                if !name.is_empty()
                    && name
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                rest = tail;
            }
            _ => break,
        }
    }
    rest
}

fn command_tier(cmd: &str, args: &[String], workspace: &Path, global: bool) -> BashTier {
    match cmd {
        "git" => git_tier(args, workspace, global),
        "sed" => sed_tier(args, workspace, global),
        "awk" => awk_tier(args, workspace, global),
        "env" => env_tier(args, workspace, global),
        "mkdir" | "touch" | "tee" => write_cmd_tier(cmd, args, workspace, global, false),
        "cp" | "mv" => write_cmd_tier(cmd, args, workspace, global, true),
        "cargo" => runner_tier(CARGO_RUNNERS, args, workspace),
        "npm" | "pnpm" | "yarn" => runner_tier(SCRIPT_RUNNERS, args, workspace),
        _ if READ_ONLY.contains(&cmd) => {
            if args
                .iter()
                .all(|a| !forbidden_arg(cmd, a) && read_path_ok(a, workspace, global))
            {
                BashTier::ReadOnly
            } else {
                BashTier::NotSafe
            }
        }
        _ => BashTier::NotSafe,
    }
}

/// `env` alone prints the environment; `env [-i] [A=1 …] cmd …` runs `cmd` with a
/// tweaked environment, so classify the command it would run.
fn env_tier(args: &[String], workspace: &Path, global: bool) -> BashTier {
    let mut rest = args;
    loop {
        let Some((first, tail)) = rest.split_first() else {
            return BashTier::ReadOnly;
        };
        if first == "-i" {
            rest = tail;
        } else if strip_assignments(rest).len() < rest.len() {
            rest = strip_assignments(rest);
        } else if first == "--" {
            rest = tail;
            break;
        } else if first.starts_with('-') {
            return BashTier::NotSafe; // -u/-0/…: not modelled
        } else {
            break;
        }
    }
    let Some((cmd, cmd_args)) = rest.split_first() else {
        return BashTier::ReadOnly;
    };
    command_tier(cmd, cmd_args, workspace, global)
}

/// Is `arg` a combined short flag bundle (`-la`, `-ni`) containing any of `chars`?
fn short_flag_has(arg: &str, chars: &str) -> bool {
    arg.starts_with('-')
        && !arg.starts_with("--")
        && arg.len() > 1
        && arg[1..].chars().any(|c| chars.contains(c))
}

fn git_tier(args: &[String], workspace: &Path, global: bool) -> BashTier {
    // `git --no-pager …` is the one global flag understood here; anything else
    // (`-c core.pager=…`, `-C dir`, …) means we cannot see the real subcommand.
    let mut rest = args;
    while rest.first().map(|a| a.as_str()) == Some("--no-pager") {
        rest = &rest[1..];
    }
    let Some((sub, sub_args)) = rest.split_first() else {
        return BashTier::NotSafe;
    };
    if rest.iter().any(|a| forbidden_arg("git", a)) {
        return BashTier::NotSafe;
    }
    let ok = match sub.as_str() {
        s if GIT_READ_ONLY.contains(&s) => true,
        // Listing branches/tags is read-only; creating/deleting/renaming is not.
        "branch" => list_form_ok(sub_args, "dmMcCfu", &["--contains", "--sort", "--format"]),
        "tag" => list_form_ok(
            sub_args,
            "damsuFe",
            &["--contains", "--sort", "--format", "--points-at"],
        ),
        // Bare `git remote` / `git remote -v` list; add/remove/show/… do not.
        "remote" => sub_args.iter().all(|a| a.starts_with('-')),
        "stash" => sub_args.first().map(|a| a.as_str()) == Some("list"),
        _ => false,
    };
    if ok && rest.iter().all(|a| read_path_ok(a, workspace, global)) {
        BashTier::ReadOnly
    } else {
        BashTier::NotSafe
    }
}

/// `git branch`/`git tag` listing forms: no creation/deletion flags, and a
/// positional argument only as a list pattern (with `-l`/`--list`).
fn list_form_ok(args: &[String], bad_short: &str, value_flags: &[&str]) -> bool {
    let has_list = args.iter().any(|a| a == "--list" || short_flag_has(a, "l"));
    let mut prev_was_value_flag = false;
    for a in args {
        if prev_was_value_flag {
            prev_was_value_flag = false;
            continue;
        }
        if value_flags.contains(&a.as_str()) {
            prev_was_value_flag = true;
            continue;
        }
        if a.starts_with("--") {
            let flag = a.split('=').next().unwrap_or(a.as_str());
            if matches!(
                flag,
                "--delete"
                    | "--force"
                    | "--annotate"
                    | "--message"
                    | "--file"
                    | "--sign"
                    | "--local-user"
                    | "--edit"
                    | "--cleanup"
                    | "--set-upstream-to"
                    | "--unset-upstream"
                    | "--track"
                    | "--no-track"
            ) {
                return false;
            }
            continue;
        }
        if short_flag_has(a, bad_short) {
            return false;
        }
        if !a.starts_with('-') && !has_list {
            return false; // a name to create (or delete/rename)
        }
    }
    true
}

fn sed_tier(args: &[String], workspace: &Path, global: bool) -> BashTier {
    let mut in_place = false;
    let mut scripts: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut script_file = false;
    let mut seen_dd = false;
    let mut expect: Option<&'static str> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(kind) = expect.take() {
            if kind == "e" {
                scripts.push(a.clone());
            } else {
                script_file = true;
                if !read_path_ok(a, workspace, global) {
                    return BashTier::NotSafe;
                }
            }
            i += 1;
            continue;
        }
        if !seen_dd && a == "--" {
            seen_dd = true;
            i += 1;
            continue;
        }
        if !seen_dd && a.starts_with('-') && a.len() > 1 {
            if a == "-e" || a == "--expression" {
                expect = Some("e");
            } else if a == "-f" || a == "--file" {
                expect = Some("f");
            } else if let Some(v) = a.strip_prefix("--expression=") {
                scripts.push(v.to_owned());
            } else if let Some(v) = a.strip_prefix("--file=") {
                script_file = true;
                if !read_path_ok(v, workspace, global) {
                    return BashTier::NotSafe;
                }
            } else if a.starts_with("--in-place") {
                in_place = true;
            } else if !a.starts_with("--") {
                if short_flag_has(a, "i") {
                    in_place = true;
                }
                if a.ends_with('e') && a.len() > 2 {
                    expect = Some("e"); // combined `-ne <script>`
                } else if short_flag_has(a, "f") {
                    expect = Some("f");
                }
            }
            i += 1;
            continue;
        }
        if scripts.is_empty() && !script_file {
            scripts.push(a.clone());
        } else {
            files.push(a.clone());
        }
        i += 1;
    }
    if expect.is_some() || script_file || scripts.is_empty() {
        // A `-f` script file's contents are unknown: they could write (`w`) or
        // execute (`e`) even to stdout. Conservative: not safe.
        return BashTier::NotSafe;
    }
    if !scripts.iter().all(|s| sed_script_safe(s)) {
        return BashTier::NotSafe;
    }
    if in_place {
        if !files.is_empty() && files.iter().all(|f| write_contained(f, workspace)) {
            BashTier::WorkspaceWrite
        } else {
            BashTier::NotSafe
        }
    } else if files.iter().all(|f| read_path_ok(f, workspace, global)) {
        BashTier::ReadOnly
    } else {
        BashTier::NotSafe
    }
}

/// A sed script is safe when no command writes (`w`), executes (`e`) or reads
/// another file (`r`) — the only ways sed escapes stdout without `-i`.
fn sed_script_safe(script: &str) -> bool {
    script.split([';', '\n']).all(sed_part_safe)
}

fn sed_part_safe(part: &str) -> bool {
    let chars: Vec<char> = part.chars().collect();
    let mut i = 0;
    // Skip an optional address: numbers, `,`, `$`, `/regex/`, `\cregexc`, `!`.
    loop {
        match chars.get(i) {
            Some(c) if c.is_ascii_digit() || matches!(c, ',' | '$' | ' ' | '\t' | '!') => {
                i += 1;
            }
            Some('/') => {
                i += 1;
                while i < chars.len() {
                    match chars[i] {
                        '\\' => i += 2,
                        '/' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            }
            Some('\\') if chars.get(i + 1) == Some(&'c') => {
                let Some(&delim) = chars.get(i + 2) else {
                    return false;
                };
                i += 3;
                while i < chars.len() && chars[i] != delim {
                    i += 1;
                }
                i += 1;
            }
            _ => break,
        }
    }
    match chars.get(i) {
        None => true,
        Some('w' | 'e' | 'r') => false,
        Some('s') => {
            let Some(&delim) = chars.get(i + 1) else {
                return false;
            };
            if delim.is_alphanumeric() || delim == '\\' {
                return false;
            }
            // `seen` counts the opening delimiter at `i + 1` already.
            let mut seen = 1;
            let mut j = i + 2;
            while j < chars.len() {
                match chars[j] {
                    '\\' => j += 2,
                    c if c == delim => {
                        seen += 1;
                        j += 1;
                        if seen == 3 {
                            break;
                        }
                    }
                    _ => j += 1,
                }
            }
            if seen < 3 {
                return false;
            }
            // Substitution flags: `w` writes the result to a file, `e` runs it.
            !chars[j..].iter().any(|c| *c == 'w' || *c == 'e')
        }
        Some(_) => true,
    }
}

fn awk_tier(args: &[String], workspace: &Path, global: bool) -> BashTier {
    let mut program: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if program.is_none() {
            if a == "-v" {
                i += 2; // `-v var=value` is not the program
            } else if a.starts_with('-') && a.len() > 1 {
                if short_flag_has(a, "f") || short_flag_has(a, "i") {
                    return BashTier::NotSafe; // program file (unknown) / gawk inplace
                }
                i += 1;
            } else {
                program = Some(a.clone());
                i += 1;
            }
        } else {
            files.push(a.clone());
            i += 1;
        }
    }
    let Some(prog) = program else {
        return BashTier::NotSafe;
    };
    // Print-only programs: no executing, no command pipes, no output redirection.
    if prog.contains("system")
        || prog.contains("getline")
        || prog.contains('>')
        || prog.contains('|')
    {
        return BashTier::NotSafe;
    }
    if files.iter().all(|f| read_path_ok(f, workspace, global)) {
        BashTier::ReadOnly
    } else {
        BashTier::NotSafe
    }
}

/// `mkdir`/`touch`/`cp`/`mv`/`tee`: `WorkspaceWrite` when every write target is
/// inside the workspace. `rm` is deliberately not here — deletion always asks.
fn write_cmd_tier(
    cmd: &str,
    args: &[String],
    workspace: &Path,
    global: bool,
    is_cp_mv: bool,
) -> BashTier {
    if cmd == "cp"
        && (args.iter().any(|a| short_flag_has(a, "s"))
            || args.iter().any(|a| a == "--symbolic-link"))
    {
        return BashTier::NotSafe; // `cp -s` plants links to arbitrary targets
    }
    let mut operands: Vec<String> = Vec::new();
    let mut target_dir: Option<String> = None;
    let mut seen_dd = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if !seen_dd && a == "--" {
            seen_dd = true;
            i += 1;
            continue;
        }
        if !seen_dd && let Some(v) = a.strip_prefix("--target-directory=") {
            target_dir = Some(v.to_owned());
            i += 1;
            continue;
        }
        if !seen_dd && (a == "-t" || a == "--target-directory") {
            let Some(v) = args.get(i + 1) else {
                return BashTier::NotSafe;
            };
            target_dir = Some(v.clone());
            i += 2;
            continue;
        }
        if !seen_dd && a.starts_with('-') && a.len() > 1 {
            i += 1;
            continue;
        }
        operands.push(a.clone());
        i += 1;
    }
    if operands.is_empty() && target_dir.is_none() {
        return BashTier::NotSafe;
    }
    if let Some(td) = &target_dir
        && !write_contained(td, workspace)
    {
        return BashTier::NotSafe;
    }
    if is_cp_mv && global && target_dir.is_none() {
        // Quick chats may copy *from* anywhere (a read); the destination — the
        // last operand — still has to land inside the workspace.
        let Some((dest, _)) = operands.split_last() else {
            return BashTier::NotSafe;
        };
        return if write_contained(dest, workspace) {
            BashTier::WorkspaceWrite
        } else {
            BashTier::NotSafe
        };
    }
    if operands.iter().all(|o| write_contained(o, workspace)) {
        BashTier::WorkspaceWrite
    } else {
        BashTier::NotSafe
    }
}

/// `cargo build`, `npm test`, …: trusted because they run workspace code, which
/// `auto` already trusts via `edit`. Any path-looking argument (a `--target-dir`
/// value, a `--manifest-path`, …) that escapes the workspace demotes it.
fn runner_tier(allowed: &[&str], args: &[String], workspace: &Path) -> BashTier {
    let Some(sub) = args.first() else {
        return BashTier::NotSafe;
    };
    if !allowed.contains(&sub.as_str()) {
        return BashTier::NotSafe;
    }
    for a in &args[1..] {
        let value = a.split_once('=').map_or(a.as_str(), |(_, v)| v);
        for candidate in [a.as_str(), value] {
            if candidate.contains('/')
                && !candidate.starts_with('-')
                && !write_contained(candidate, workspace)
            {
                return BashTier::NotSafe;
            }
        }
    }
    BashTier::WorkspaceWrite
}

/// Reads outside the workspace are not free: they could pull secrets into the model
/// context — unless the session has global access (quick chats), where the `read`
/// tool may read anywhere too.
fn read_path_ok(arg: &str, workspace: &Path, global: bool) -> bool {
    if global {
        return true;
    }
    path_ok(arg, workspace)
}

fn path_ok(arg: &str, workspace: &Path) -> bool {
    if arg == "/dev/null" {
        return true;
    }
    if arg.starts_with('~') || arg.split('/').any(|c| c == "..") {
        return false;
    }
    if arg.starts_with('/') && !Path::new(arg).starts_with(workspace) {
        return false;
    }
    true
}

/// Is `arg` a write target contained in the workspace? Relative paths without a
/// `..` step, or absolute paths under the workspace. (Symlink escapes are the
/// sandbox's problem, as everywhere else in the classifier.)
fn write_contained(arg: &str, workspace: &Path) -> bool {
    if arg.starts_with('~') || arg.split('/').any(|c| c == "..") {
        return false;
    }
    if arg.starts_with('/') {
        Path::new(arg).starts_with(workspace)
    } else {
        !arg.is_empty()
    }
}

/// Splits on `&&`, `||`, `;`, `|` and newlines into segments with their redirects.
/// `None` when the command uses anything we do not model: substitutions, subshells,
/// variables, backslashes, background jobs, heredocs, or fd tricks beyond
/// `2>&1`/`>/dev/null`-style neutral redirects. `> file`/`>> file`/`< file`
/// are recorded on the segment for tiering.
fn split(command: &str) -> Option<Vec<Segment>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Redirect {
        Out,
        In,
    }

    let chars: Vec<char> = command.chars().collect();
    let mut segments: Vec<Segment> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let mut inp: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut pending: Option<Redirect> = None;
    let mut i = 0;

    macro_rules! end_word {
        () => {
            if in_word {
                let w = std::mem::take(&mut word);
                in_word = false;
                match pending.take() {
                    Some(Redirect::Out) => out.push(w),
                    Some(Redirect::In) => inp.push(w),
                    None => words.push(w),
                }
            }
        };
    }
    macro_rules! end_segment {
        () => {
            if pending.is_some() {
                return None; // redirect with no target
            }
            end_word!();
            if words.is_empty() && out.is_empty() && inp.is_empty() {
                return None; // empty command between separators
            }
            segments.push(Segment {
                words: std::mem::take(&mut words),
                out: std::mem::take(&mut out),
                inp: std::mem::take(&mut inp),
            });
        };
    }

    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' => {
                in_word = true;
                i += 1;
                loop {
                    match chars.get(i) {
                        Some('\'') => break,
                        Some(&ch) => word.push(ch),
                        None => return None,
                    }
                    i += 1;
                }
            }
            '"' => {
                in_word = true;
                i += 1;
                loop {
                    match chars.get(i) {
                        Some('"') => break,
                        Some('$' | '`' | '\\') | None => return None,
                        Some(&ch) => word.push(ch),
                    }
                    i += 1;
                }
            }
            '$' | '`' | '\\' | '(' | ')' | '{' | '}' | '!' => return None,
            '#' if !in_word => return None,
            ' ' | '\t' => end_word!(),
            '\n' | ';' => {
                end_segment!();
            }
            '|' => {
                end_segment!();
                if chars.get(i + 1) == Some(&'|') {
                    i += 1;
                }
            }
            '&' => {
                if pending.is_some() {
                    return None;
                }
                if chars.get(i + 1) == Some(&'&') {
                    end_segment!();
                    i += 1;
                } else {
                    return None; // background job or `&>`
                }
            }
            '>' => {
                if pending.is_some() {
                    return None;
                }
                // An fd digit directly before `>` (`2>file`) is not an argument.
                if matches!(word.as_str(), "1" | "2") && in_word {
                    word.clear();
                    in_word = false;
                }
                end_word!();
                i += 1;
                if chars.get(i) == Some(&'>') {
                    i += 1; // `>>` append: same tier rule as `>`
                }
                while chars.get(i) == Some(&' ') {
                    i += 1;
                }
                let rest: String = chars[i..].iter().collect();
                let boundary = |skip: usize| {
                    matches!(
                        chars.get(i + skip),
                        None | Some(' ' | '\t' | '\n' | ';' | '|' | '&' | '>')
                    )
                };
                if rest.starts_with("&1") && boundary(2) {
                    i += 2;
                    continue;
                }
                if rest.starts_with("&2") && boundary(2) {
                    i += 2;
                    continue;
                }
                if rest.starts_with("/dev/null") && boundary(9) {
                    i += 9;
                    continue;
                }
                pending = Some(Redirect::Out);
                continue;
            }
            '<' => {
                if pending.is_some() {
                    return None; // heredoc `<<` / here-string `<<<`
                }
                end_word!();
                i += 1;
                while chars.get(i) == Some(&' ') {
                    i += 1;
                }
                let rest: String = chars[i..].iter().collect();
                let boundary = matches!(
                    chars.get(i + 9),
                    None | Some(' ' | '\t' | '\n' | ';' | '|' | '&' | '>')
                );
                if rest.starts_with("/dev/null") && boundary {
                    i += 9;
                    continue;
                }
                pending = Some(Redirect::In);
                continue;
            }
            _ => {
                in_word = true;
                word.push(c);
            }
        }
        i += 1;
    }
    if pending.is_some() && !in_word {
        return None; // dangling redirect
    }
    if in_word {
        let w = std::mem::take(&mut word);
        match pending.take() {
            Some(Redirect::Out) => out.push(w),
            Some(Redirect::In) => inp.push(w),
            None => words.push(w),
        }
    }
    // A dangling `&&`, `|` or `;` means the command is incomplete: not something to auto-run.
    let dangling = words.is_empty() && command.trim_end().ends_with(['&', '|']);
    if dangling {
        return None;
    }
    if !words.is_empty() || !out.is_empty() || !inp.is_empty() {
        segments.push(Segment { words, out, inp });
    }
    Some(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(cmd: &str) -> bool {
        is_read_only(cmd, Path::new("/work/space"))
    }

    fn tier(cmd: &str) -> BashTier {
        classify(cmd, Path::new("/work/space"))
    }

    fn tier_global(cmd: &str) -> BashTier {
        classify_for(cmd, Path::new("/work/space"), true)
    }

    #[test]
    fn plain_reads_are_safe() {
        for c in [
            "pwd",
            "ls -la",
            "pwd && ls -a | head -30",
            "cat src/main.rs | wc -l",
            "grep -rn 'fn main' src",
            "git status",
            "git diff --stat HEAD",
            "git log --oneline -n 5",
            "find . -name '*.rs' -type f",
            "ls 2>/dev/null",
            "ls nope 2>&1 | head",
            "echo 'a $HOME b'",
            "cat /work/space/Cargo.toml",
            "ls; pwd",
            // New read-only additions.
            "jq .name package.json",
            "jq -r .version < Cargo.toml",
            "sed -n '1p' src/main.rs",
            "sed 's/foo/bar/' src/main.rs",
            "awk '{print $1}' data.txt",
            "env",
            "printenv HOME",
            "ps aux",
            "git --no-pager log --oneline -n 3",
            "git branch",
            "git branch -a",
            "git branch --list 'feat/*'",
            "git tag -l 'v*'",
            "git remote -v",
            "git stash list",
            "FOO=1 ls",
            "env FOO=1 ls -la",
            "cat < input.txt",
            "cat < /work/space/input.txt",
        ] {
            assert!(ok(c), "should be safe: {c}");
        }
    }

    #[test]
    fn writers_and_executors_are_not_read_only() {
        for c in [
            "rm -rf x",
            "ls > out.txt",
            "echo hi >> f",
            "find . -exec rm {} ;",
            "find . -delete",
            "sort -o out in",
            "sort --output=out in",
            "git commit -m x",
            "git push",
            "git -c core.pager=sh log",
            "git diff --output=x",
            "git",
            "sed -i s/a/b/ f",
            "awk 'BEGIN{system(\"x\")}'",
            "xargs rm",
            "bash -c ls",
            "curl http://x",
            "npm test",
            "cargo build",
        ] {
            assert!(!ok(c), "should need approval: {c}");
        }
    }

    #[test]
    fn workspace_writes_are_the_middle_tier() {
        for c in [
            "mkdir -p build/out",
            "touch src/generated.rs",
            "cp src/a.rs src/b.rs",
            "mv old.txt new.txt",
            "tee out.txt",
            "echo hi | tee -a out.txt",
            "sed -i s/a/b/ src/main.rs",
            "sed -i.bak 's/a/b/' src/main.rs",
            "ls > out.txt",
            "echo hi >> log.txt",
            "echo oops 2> err.log",
            "cargo build",
            "cargo test --release",
            "cargo check",
            "cargo clippy -- -D warnings",
            "cargo fmt",
            "npm run build",
            "npm test",
            "pnpm build",
            "yarn test",
            "FOO=1 mkdir x",
            "ls && mkdir x",
            "mkdir x && ls -la",
            "cat f | tee out.txt",
        ] {
            assert_eq!(
                tier(c),
                BashTier::WorkspaceWrite,
                "should be a workspace write: {c}"
            );
        }
    }

    #[test]
    fn dangerous_commands_stay_other() {
        for c in [
            "rm -rf x",
            "rm file.txt",
            "git commit -m x",
            "git push origin main",
            "git branch new-feature",
            "git branch -d old",
            "git tag v1.0",
            "git tag -d v1.0",
            "git remote add upstream https://example.com/r.git",
            "git stash pop",
            "cargo add serde",
            "cargo install bat",
            "cargo build --target-dir /tmp/elsewhere",
            "npm install",
            "npm install lodash",
            "yarn add lodash",
            "pnpm remove lodash",
            "curl https://example.com > out.txt",
            "mkdir /tmp/outside",
            "touch ../outside.txt",
            "cp a.txt /etc/hosts-copy",
            "cp /etc/passwd stolen.txt",
            "mv a.txt ~/a.txt",
            "sed -i s/a/b/ /etc/config",
            "sed -n 'w stolen.txt' src/main.rs",
            "sed -i 's/a/b/w stolen.txt' src/main.rs",
            "sed -n '/x/w out.txt' f",
            "awk 'BEGIN{system(\"id\")}'",
            "awk '{print > \"out.txt\"}' f",
            "awk -f evil.awk f",
            "echo hi | tee /tmp/outside",
            "ls > /tmp/outside",
            "ls > ../outside",
            "echo $(touch x)",
            "echo `touch x`",
            "mkdir $(echo x)",
            "mkdir x && rm -rf x",
            "ls | rm x",
            "cat <<EOF",
            "ls >",
            "env rm x",
            "FOO=$(rm x) ls",
        ] {
            assert_eq!(tier(c), BashTier::NotSafe, "should stay Other: {c}");
        }
    }

    #[test]
    fn chained_tier_is_the_max_segment() {
        assert_eq!(tier("ls && pwd"), BashTier::ReadOnly);
        assert_eq!(tier("ls && mkdir x"), BashTier::WorkspaceWrite);
        assert_eq!(tier("mkdir x; touch x/f"), BashTier::WorkspaceWrite);
        assert_eq!(tier("mkdir x && git push"), BashTier::NotSafe);
        assert_eq!(tier("git push && mkdir x"), BashTier::NotSafe);
        assert_eq!(tier("cat f > out.txt && ls"), BashTier::WorkspaceWrite);
    }

    #[test]
    fn substitution_and_tricks_are_not() {
        for c in [
            "echo $(rm x)",
            "echo `rm x`",
            "echo \"$(id)\"",
            "echo $HOME",
            r"ls \; rm",
            "ls &",
            "ls & rm x",
            "(ls)",
            "ls && ",
            "ls ||",
            "",
            "   ",
            "ls <(echo)",
            "ls &> /dev/null",
            "echo hi > /dev/null2",
            "ls 'unterminated",
            "# comment",
        ] {
            assert!(!ok(c), "should need approval: {c:?}");
            assert_eq!(tier(c), BashTier::NotSafe, "should stay Other: {c:?}");
        }
    }

    #[test]
    fn reads_outside_the_workspace_are_not_free() {
        for c in [
            "cat /etc/passwd",
            "cat ~/.ssh/id_rsa",
            "cat ../secret",
            "ls /",
            "cat src/../../x",
            "cat < /etc/passwd",
        ] {
            assert!(!ok(c), "should need approval: {c}");
        }
        assert!(ok("cat /work/space/a.txt"));
        assert!(ok("ls ."));
    }

    #[test]
    fn global_access_frees_reads_but_not_writes_outside() {
        assert_eq!(tier_global("cat /etc/passwd"), BashTier::ReadOnly);
        assert_eq!(tier_global("ls ~/proj"), BashTier::ReadOnly);
        assert_eq!(tier_global("cat ../proj/src/main.rs"), BashTier::ReadOnly);
        assert_eq!(tier_global("cat < /abs/path/in.txt"), BashTier::ReadOnly);
        assert_eq!(tier_global("mkdir rel-out"), BashTier::WorkspaceWrite);
        assert_eq!(tier_global("mkdir /tmp/out"), BashTier::NotSafe);
        assert_eq!(tier_global("touch ~/x"), BashTier::NotSafe);
        assert_eq!(tier_global("sed -i s/a/b/ /etc/config"), BashTier::NotSafe);
        assert_eq!(
            tier_global("cp /etc/hosts hosts.txt"),
            BashTier::WorkspaceWrite
        );
        assert_eq!(tier_global("cp hosts.txt /tmp/hosts"), BashTier::NotSafe);
        assert_eq!(tier_global("ls > /tmp/out"), BashTier::NotSafe);
        assert_eq!(tier_global("rm -rf x"), BashTier::NotSafe);
    }

    #[test]
    fn quoted_separators_stay_inside_words() {
        assert!(ok("echo 'a && rm b; c | d'"));
        assert!(ok("grep \"a|b\" file"));
    }
}
