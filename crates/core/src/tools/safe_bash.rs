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
//!
//! Path confinement is re-checked on the *resolved* path (the nearest existing
//! ancestor canonicalized, the remainder re-joined, failing closed on broken
//! symlinks), so a workspace symlink cannot smuggle a read/write outside. Caller-
//! supplied excluded directories (the secret vault) are never free at any tier,
//! even via symlink or `global_access`. Secret-looking paths (`.env*` other than
//! the `.example`/`.sample` templates, `*.pem`/`*.key`, SSH keys, `memory.db`,
//! vault files) are never `ReadOnly`, even for allowlisted readers. A whole
//! `bash -c <script>` invocation is classified by its plain-word script, and
//! transparent wrappers (`timeout`, `nice`, `nohup`, `stdbuf`, `command`,
//! `builtin`, bare `env`) are stripped so the wrapped command decides; `sudo`
//! and `xargs` are never stripped.

use std::path::{Component, Path, PathBuf};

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

/// Everything classification needs beyond the command text itself: the
/// canonicalized workspace, the global-access flag, and directories that must
/// never be readable or writable through bash (the secret vault, passed in by
/// the caller so this module stays free of daemon paths).
#[derive(Clone)]
struct Ctx {
    workspace: PathBuf,
    global: bool,
    excluded: Vec<PathBuf>,
}

/// How deep `bash -c` nesting may recurse before the whole thing is `NotSafe`.
const MAX_SHELL_DEPTH: u32 = 3;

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
/// (Secret paths and excluded directories are never free, even then.)
pub fn classify_for(command: &str, workspace: &Path, global_access: bool) -> BashTier {
    classify_with_exclusions(command, workspace, global_access, &[])
}

/// Like [`classify_for`], but any path resolving into one of `excluded_dirs`
/// is neither `ReadOnly` nor `WorkspaceWrite` — whatever symlinks or
/// `global_access` say. The bash tool passes the secret vault directory here.
pub fn classify_with_exclusions(
    command: &str,
    workspace: &Path,
    global_access: bool,
    excluded_dirs: &[PathBuf],
) -> BashTier {
    let ctx = Ctx {
        workspace: canonical_or_abs(workspace),
        global: global_access,
        excluded: excluded_dirs.iter().map(|p| canonical_or_abs(p)).collect(),
    };
    classify_inner(command, &ctx, 0)
}

fn classify_inner(command: &str, ctx: &Ctx, depth: u32) -> BashTier {
    let Some(segments) = split(command) else {
        return BashTier::NotSafe;
    };
    if segments.is_empty() {
        return BashTier::NotSafe;
    }
    segments
        .iter()
        .map(|s| segment_tier(s, ctx, depth))
        .max()
        .unwrap_or(BashTier::NotSafe)
}

fn segment_tier(seg: &Segment, ctx: &Ctx, depth: u32) -> BashTier {
    // Redirects are part of the segment's effect, whatever the command does.
    // (`read_path_ok` already encodes `global`, and refuses secret/excluded paths
    // even under global access, so input redirects need no special case.)
    if seg.out.iter().any(|t| !write_contained(t, ctx)) {
        return BashTier::NotSafe;
    }
    if seg.inp.iter().any(|t| !read_path_ok(t, ctx)) {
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
    command_tier(cmd, args, ctx, depth).max(floor)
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

fn command_tier(cmd: &str, args: &[String], ctx: &Ctx, depth: u32) -> BashTier {
    if let Some(tier) = wrapper_tier(cmd, args, ctx, depth) {
        return tier;
    }
    match cmd {
        "git" => git_tier(args, ctx),
        "sed" => sed_tier(args, ctx),
        "awk" => awk_tier(args, ctx),
        "env" => env_tier(args, ctx, depth),
        "mkdir" | "touch" | "tee" => write_cmd_tier(cmd, args, ctx, false),
        "cp" | "mv" => write_cmd_tier(cmd, args, ctx, true),
        "cargo" => runner_tier(CARGO_RUNNERS, args, ctx),
        "npm" | "pnpm" | "yarn" => runner_tier(SCRIPT_RUNNERS, args, ctx),
        _ if is_shell(cmd) => shell_c_tier(args, ctx, depth),
        _ if READ_ONLY.contains(&cmd) => {
            if args
                .iter()
                .all(|a| !forbidden_arg(cmd, a) && read_path_ok(a, ctx))
            {
                BashTier::ReadOnly
            } else {
                BashTier::NotSafe
            }
        }
        _ => BashTier::NotSafe,
    }
}

fn base_name(cmd: &str) -> &str {
    cmd.rsplit('/').next().unwrap_or(cmd)
}

fn is_shell(cmd: &str) -> bool {
    matches!(base_name(cmd), "bash" | "sh" | "zsh")
}

/// Strip a transparent wrapper and classify the command it runs, so the wrapped
/// command decides the tier; wrappers never weaken a `NotSafe` result.
/// `sudo`/`xargs` are deliberately absent (never stripped: `NotSafe` below) and
/// an unparseable wrapper invocation is `NotSafe`.
fn wrapper_tier(cmd: &str, args: &[String], ctx: &Ctx, depth: u32) -> Option<BashTier> {
    let parsed = match base_name(cmd) {
        "timeout" => timeout_cmd(args),
        "nice" => nice_cmd(args),
        "nohup" => nohup_cmd(args),
        "stdbuf" => stdbuf_cmd(args),
        "command" => command_cmd(args),
        "builtin" => args.split_first().map(|(c, r)| (c.as_str(), r)),
        _ => return None,
    };
    Some(match parsed {
        Some((inner, inner_args)) => command_tier(inner, inner_args, ctx, depth),
        None => BashTier::NotSafe,
    })
}

/// `timeout [-k N] [-s SIG] DURATION cmd …` → the wrapped command.
fn timeout_cmd(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            i += 1;
            break;
        }
        if a == "-k" || a == "--kill-after" || a == "-s" || a == "--signal" {
            i += 2;
            if i > args.len() {
                return None;
            }
            continue;
        }
        if a.starts_with("--kill-after=")
            || a.starts_with("--signal=")
            || a == "--preserve-status"
            || a == "--verbose"
        {
            i += 1;
            continue;
        }
        if a.starts_with("--") {
            return None;
        }
        if a.starts_with('-') && a.len() > 1 {
            // Short bundle: `-v`, plus `-k`/`-s` with an attached or separate value.
            let chars: Vec<char> = a[1..].chars().collect();
            let mut j = 0;
            let mut took_next = false;
            let mut valid = true;
            while j < chars.len() {
                match chars[j] {
                    'v' => j += 1,
                    'k' | 's' => {
                        if j + 1 < chars.len() {
                            j = chars.len();
                        } else {
                            took_next = true;
                            j += 1;
                        }
                    }
                    _ => {
                        valid = false;
                        break;
                    }
                }
            }
            if !valid {
                return None;
            }
            i += if took_next { 2 } else { 1 };
            if took_next && i > args.len() {
                return None;
            }
            continue;
        }
        break; // the duration slot
    }
    if !is_duration(args.get(i)?) {
        return None;
    }
    let cmd = args.get(i + 1)?;
    Some((cmd.as_str(), &args[i + 2..]))
}

fn is_duration(s: &str) -> bool {
    let core = s.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(s);
    !core.is_empty() && core.parse::<f64>().is_ok_and(|v| v.is_finite() && v >= 0.0)
}

/// `nice [-n N | -N] cmd …` → the wrapped command.
fn nice_cmd(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            i += 1;
            break;
        }
        if a == "-n" || a == "--adjustment" {
            if i + 1 >= args.len() {
                return None;
            }
            i += 2;
            continue;
        }
        if a.starts_with("--adjustment=") {
            i += 1;
            continue;
        }
        if a.starts_with("--") {
            return None;
        }
        if a.starts_with("-n") && a.len() > 2 {
            i += 1; // `-n5` / `-n-5`
            continue;
        }
        if a.len() > 1 && a.starts_with('-') && a[1..].parse::<i32>().is_ok() {
            i += 1; // `-5` form
            continue;
        }
        if a.starts_with('-') {
            return None;
        }
        break;
    }
    let cmd = args.get(i)?;
    Some((cmd.as_str(), &args[i + 1..]))
}

/// `nohup cmd …` → the wrapped command.
fn nohup_cmd(args: &[String]) -> Option<(&str, &[String])> {
    let rest = if args.first().map(|a| a.as_str()) == Some("--") {
        &args[1..]
    } else {
        args
    };
    rest.split_first().map(|(c, r)| (c.as_str(), r))
}

/// `stdbuf [-oMODE] [-eMODE] [-iMODE] cmd …` → the wrapped command.
fn stdbuf_cmd(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            i += 1;
            break;
        }
        if a == "--output" || a == "--error" || a == "--input" {
            if i + 1 >= args.len() {
                return None;
            }
            i += 2;
            continue;
        }
        if a.starts_with("--output=") || a.starts_with("--error=") || a.starts_with("--input=") {
            i += 1;
            continue;
        }
        if a.starts_with("--") {
            return None;
        }
        if a.starts_with('-') && matches!(a.chars().nth(1), Some('o' | 'e' | 'i')) {
            if a.len() > 2 {
                i += 1; // attached mode: `-oL`
            } else {
                if i + 1 >= args.len() {
                    return None;
                }
                i += 2; // separate mode: `-o L`
            }
            continue;
        }
        if a.starts_with('-') {
            return None;
        }
        break;
    }
    let cmd = args.get(i)?;
    Some((cmd.as_str(), &args[i + 1..]))
}

/// `command [-p|-v|-V] cmd …` → the wrapped command.
fn command_cmd(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            i += 1;
            break;
        }
        if a.starts_with('-')
            && a.len() > 1
            && !a.starts_with("--")
            && a[1..].chars().all(|c| matches!(c, 'p' | 'v' | 'V'))
        {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            return None;
        }
        break;
    }
    let cmd = args.get(i)?;
    Some((cmd.as_str(), &args[i + 1..]))
}

/// `[bash|sh|zsh] -[le]*c <script>` (flags may also be split: `-l -c`): classify
/// the script. Anything else about the invocation (no `-c`, extra positional
/// arguments after the script, an empty script) is `NotSafe`.
fn shell_c_tier(args: &[String], ctx: &Ctx, depth: u32) -> BashTier {
    if depth >= MAX_SHELL_DEPTH {
        return BashTier::NotSafe;
    }
    let mut i = 0usize;
    let mut seen_c = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a.starts_with('-')
            && a.len() > 1
            && !a.starts_with("--")
            && a[1..].chars().all(|c| matches!(c, 'l' | 'e' | 'c'))
        {
            if a.contains('c') {
                seen_c = true;
                i += 1;
                break;
            }
            i += 1;
            continue;
        }
        break;
    }
    if !seen_c {
        return BashTier::NotSafe;
    }
    let Some(script) = args.get(i) else {
        return BashTier::NotSafe;
    };
    if i + 1 != args.len() {
        return BashTier::NotSafe; // `$0`/`$@` positional args after the script
    }
    classify_shell_script(script, ctx, depth + 1)
}

/// Classify a `bash -c` script by splitting it into its linear, plain-word
/// segments (reusing the main tokenizer, so substitutions/subshells/unsupported
/// redirects already fail there) and taking the max segment tier. Scripts with
/// control keywords, or quotes containing separators/metacharacters (which
/// would make the "top-level" split untrustworthy), stay whole: `NotSafe`.
fn classify_shell_script(script: &str, ctx: &Ctx, depth: u32) -> BashTier {
    const KEYWORDS: &[&str] = &[
        "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
        "select", "function", "time", "coproc",
    ];
    if script.trim().is_empty() || quoted_metachar(script) {
        return BashTier::NotSafe;
    }
    let Some(segments) = split(script) else {
        return BashTier::NotSafe;
    };
    if segments.is_empty() {
        return BashTier::NotSafe;
    }
    for seg in &segments {
        let words = strip_assignments(&seg.words);
        if let Some((first, _)) = words.split_first()
            && KEYWORDS.contains(&first.as_str())
        {
            return BashTier::NotSafe;
        }
    }
    segments
        .iter()
        .map(|s| segment_tier(s, ctx, depth))
        .max()
        .unwrap_or(BashTier::NotSafe)
}

/// True when a quote inside `script` contains a separator or metacharacter, or
/// a quote is left unterminated.
fn quoted_metachar(script: &str) -> bool {
    const META: &[char] = &[
        ';', '|', '&', '$', '`', '\\', '<', '>', '(', ')', '{', '}', '!', '#', '\n',
    ];
    #[derive(PartialEq)]
    enum Quote {
        None,
        Single,
        Double,
    }
    let mut quote = Quote::None;
    for c in script.chars() {
        match quote {
            Quote::Single => {
                if c == '\'' {
                    quote = Quote::None;
                } else if META.contains(&c) {
                    return true;
                }
            }
            Quote::Double => {
                if c == '"' {
                    quote = Quote::None;
                } else if META.contains(&c) {
                    return true;
                }
            }
            Quote::None => match c {
                '\'' => quote = Quote::Single,
                '"' => quote = Quote::Double,
                _ => {}
            },
        }
    }
    quote != Quote::None
}

/// `env` alone prints the environment; `env [-i] [A=1 …] cmd …` runs `cmd` with a
/// tweaked environment, so classify the command it would run.
fn env_tier(args: &[String], ctx: &Ctx, depth: u32) -> BashTier {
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
    command_tier(cmd, cmd_args, ctx, depth)
}

/// Is `arg` a combined short flag bundle (`-la`, `-ni`) containing any of `chars`?
fn short_flag_has(arg: &str, chars: &str) -> bool {
    arg.starts_with('-')
        && !arg.starts_with("--")
        && arg.len() > 1
        && arg[1..].chars().any(|c| chars.contains(c))
}

fn git_tier(args: &[String], ctx: &Ctx) -> BashTier {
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
    if ok && rest.iter().all(|a| read_path_ok(a, ctx)) {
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

fn sed_tier(args: &[String], ctx: &Ctx) -> BashTier {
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
                if !read_path_ok(a, ctx) {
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
                if !read_path_ok(v, ctx) {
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
        if !files.is_empty() && files.iter().all(|f| write_contained(f, ctx)) {
            BashTier::WorkspaceWrite
        } else {
            BashTier::NotSafe
        }
    } else if files.iter().all(|f| read_path_ok(f, ctx)) {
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

fn awk_tier(args: &[String], ctx: &Ctx) -> BashTier {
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
    if files.iter().all(|f| read_path_ok(f, ctx)) {
        BashTier::ReadOnly
    } else {
        BashTier::NotSafe
    }
}

/// `mkdir`/`touch`/`cp`/`mv`/`tee`: `WorkspaceWrite` when every write target is
/// inside the workspace. `rm` is deliberately not here — deletion always asks.
fn write_cmd_tier(cmd: &str, args: &[String], ctx: &Ctx, is_cp_mv: bool) -> BashTier {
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
        && !write_contained(td, ctx)
    {
        return BashTier::NotSafe;
    }
    if is_cp_mv && ctx.global && target_dir.is_none() {
        // Quick chats may copy *from* anywhere (a read); the destination — the
        // last operand — still has to land inside the workspace. A secret or
        // excluded *source* demotes even here: global access frees ordinary
        // reads, not credential files.
        let Some((dest, sources)) = operands.split_last() else {
            return BashTier::NotSafe;
        };
        if sources.iter().any(|o| path_is_sensitive(o, ctx)) {
            return BashTier::NotSafe;
        }
        return if write_contained(dest, ctx) {
            BashTier::WorkspaceWrite
        } else {
            BashTier::NotSafe
        };
    }
    if operands.iter().all(|o| write_contained(o, ctx)) {
        BashTier::WorkspaceWrite
    } else {
        BashTier::NotSafe
    }
}

/// `cargo build`, `npm test`, …: trusted because they run workspace code, which
/// `auto` already trusts via `edit`. Any path-looking argument (a `--target-dir`
/// value, a `--manifest-path`, …) that escapes the workspace demotes it.
fn runner_tier(allowed: &[&str], args: &[String], ctx: &Ctx) -> BashTier {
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
                && !write_contained(candidate, ctx)
            {
                return BashTier::NotSafe;
            }
        }
    }
    BashTier::WorkspaceWrite
}

/// Reads outside the workspace are not free: they could pull secrets into the model
/// context — unless the session has global access (quick chats), where the `read`
/// tool may read anywhere too. Secret-looking paths and excluded directories
/// (the vault) are never free, and the confinement check runs on the resolved
/// path, so a symlink inside the workspace pointing out demotes the read. The
/// same resolved check is what frees a `~/…` path that really is inside.
fn read_path_ok(arg: &str, ctx: &Ctx) -> bool {
    if arg == "/dev/null" {
        return true;
    }
    if is_secret_str(arg) {
        return false;
    }
    // No `$HOME` to expand against: keep the old global-access behaviour for
    // `~/…` reads rather than failing every one of them closed.
    if (arg == "~" || arg.starts_with("~/")) && std::env::var_os("HOME").is_none() {
        return ctx.global;
    }
    let Some(resolved) = resolved_path(arg, ctx) else {
        return false;
    };
    if is_secret_str(&resolved.to_string_lossy()) || is_excluded(&resolved, ctx) {
        return false;
    }
    ctx.global || resolved.starts_with(&ctx.workspace)
}

/// Is `arg` a write target contained in the workspace *after resolving
/// symlinks*? Not-yet-existing targets resolve through their nearest existing
/// ancestor. Secret paths and excluded directories are never contained.
fn write_contained(arg: &str, ctx: &Ctx) -> bool {
    if arg.is_empty() || is_secret_str(arg) {
        return false;
    }
    let Some(resolved) = resolved_path(arg, ctx) else {
        return false;
    };
    !is_secret_str(&resolved.to_string_lossy())
        && !is_excluded(&resolved, ctx)
        && resolved.starts_with(&ctx.workspace)
}

/// Is `arg` a sensitive *source* path (secret name, or resolving into a secret
/// path / excluded directory)? Unresolvable paths fail closed.
fn path_is_sensitive(arg: &str, ctx: &Ctx) -> bool {
    if is_secret_str(arg) {
        return true;
    }
    match resolved_path(arg, ctx) {
        Some(resolved) => is_secret_str(&resolved.to_string_lossy()) || is_excluded(&resolved, ctx),
        None => true,
    }
}

fn is_excluded(path: &Path, ctx: &Ctx) -> bool {
    ctx.excluded.iter().any(|e| path.starts_with(e))
}

/// Secret-looking paths are never free at any tier, in any mode: `.env*`
/// configuration (except the `.env.example`/`.env.sample` templates, whose
/// whole point is to be shared), PEM/key material, SSH private keys and
/// anything under a `.ssh` component, plus the daemon's own `memory.db` and
/// vault files. Applies to the basename (and, for `.ssh`, to any component).
///
/// Shared with the `read`/`write`/`edit` tools so `cat` via bash and the fs
/// tools demote the same paths; extracted verbatim, so the classifier's
/// tiers are unchanged.
pub(crate) fn is_credential_path(path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, Component::Normal(n) if n == ".ssh"))
    {
        return true;
    }
    let base = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let lower = base.to_ascii_lowercase();
    if lower == ".env.example" || lower == ".env.sample" {
        return false;
    }
    lower.starts_with(".env")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.starts_with("id_rsa")
        || lower.starts_with("id_ed25519")
        || lower.starts_with("memory.db")
        || lower == "vault.json"
        || lower == "vault.key"
}

fn is_secret_str(s: &str) -> bool {
    is_credential_path(Path::new(s))
}

/// Resolve `arg` (relative to the workspace, `~` expanded via `$HOME`) the way
/// the kernel would: canonicalize the nearest existing ancestor and re-join
/// the remainder, so symlinked components land on their real targets.
/// `None` — fail closed — for `~user` forms, canonicalize errors on paths that
/// walk through a *broken* symlink, and anything else unresolvable.
fn resolved_path(arg: &str, ctx: &Ctx) -> Option<PathBuf> {
    let candidate: PathBuf = if arg == "~" || arg.starts_with("~/") {
        let mut p = PathBuf::from(std::env::var_os("HOME")?);
        if arg.len() > 1 {
            p.push(&arg[2..]);
        }
        p
    } else if arg.starts_with('~') {
        return None; // `~user/…`: no defined expansion here
    } else {
        let raw = Path::new(arg);
        if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            ctx.workspace.join(raw)
        }
    };
    canonical_resolved(&candidate)
}

#[derive(Clone)]
enum SuffixPart {
    Name(std::ffi::OsString),
    Parent,
    Cur,
}

/// Canonicalize the nearest existing ancestor of `path` and re-join the
/// not-yet-existing remainder component by component (handling `..`/`.` in
/// the remainder against the *resolved* prefix). Fails closed (`None`) when a
/// remainder component is itself a symlink — typically a broken one, whose
/// real target cannot be known without following it blind.
fn canonical_resolved(path: &Path) -> Option<PathBuf> {
    let mut cur = path.to_path_buf();
    let mut suffix: Vec<SuffixPart> = Vec::new();
    loop {
        if let Ok(canon) = cur.canonicalize() {
            let mut check = cur.clone();
            for part in suffix.iter().rev() {
                match part {
                    SuffixPart::Name(name) => {
                        check.push(name);
                        if check
                            .symlink_metadata()
                            .is_ok_and(|m| m.file_type().is_symlink())
                        {
                            return None;
                        }
                    }
                    SuffixPart::Parent => check.push(".."),
                    SuffixPart::Cur => check.push("."),
                }
            }
            let mut resolved = canon;
            for part in suffix.iter().rev() {
                match part {
                    SuffixPart::Name(name) => resolved.push(name),
                    SuffixPart::Parent => {
                        resolved.pop();
                    }
                    SuffixPart::Cur => {}
                }
            }
            return Some(resolved);
        }
        match cur.components().next_back()? {
            Component::Normal(name) => suffix.push(SuffixPart::Name(name.to_owned())),
            Component::ParentDir => suffix.push(SuffixPart::Parent),
            Component::CurDir => suffix.push(SuffixPart::Cur),
            Component::RootDir | Component::Prefix(_) => return None,
        }
        if !cur.pop() {
            return None;
        }
        if cur.as_os_str().is_empty() {
            cur = std::env::current_dir().ok()?;
        }
    }
}

/// `p` canonicalized if possible (through its nearest existing ancestor when
/// `p` itself does not exist yet), else made absolute lexically.
fn canonical_or_abs(p: &Path) -> PathBuf {
    if let Some(resolved) = canonical_resolved(p) {
        return resolved;
    }
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    };
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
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
    fn credential_path_predicate_matches_the_classifier_guard() {
        for p in [
            ".env",
            "config/.env.production",
            "cert.pem",
            "tls.key",
            "id_rsa",
            "id_ed25519-work",
            "/home/u/.ssh/config",
            "/home/u/.ssh/id_rsa",
            "memory.db",
            "memory.db-wal",
            "vault.json",
            "vault.key",
            ".ENV",
        ] {
            assert!(is_credential_path(Path::new(p)), "{p}");
            assert!(is_secret_str(p), "{p}");
        }
        for p in [
            ".env.example",
            "sub/.env.sample",
            "src/main.rs",
            "keystore.txt",
            "notes.md",
        ] {
            assert!(!is_credential_path(Path::new(p)), "{p}");
            assert!(!is_secret_str(p), "{p}");
        }
        // Even a template name under .ssh stays credential-looking.
        assert!(is_credential_path(Path::new(".ssh/.env.example")));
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
            "env ls",
            "bash -c ls",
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
            "bash -c 'rm -rf x'",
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

    #[test]
    fn secret_paths_are_never_free() {
        for c in [
            "cat .env",
            "cat .env.local",
            "grep x .env.local",
            "cat sub/.env",
            "sed -n 1p .env",
            "awk '{print}' .env",
            "cat .ssh/config",
            "cat ~/.ssh/id_rsa",
            "head key.pem",
            "cat cert.key",
            "cat id_rsa",
            "cat id_ed25519.pub",
            "cat memory.db",
            "cat vault.key",
            "cat vault.json",
            "cat < .env",
            "echo .env",
            // Writes to credential files ask too.
            "touch .env",
            "echo hi > .env",
        ] {
            assert_eq!(tier(c), BashTier::NotSafe, "should stay Other: {c}");
            assert_eq!(
                tier_global(c),
                BashTier::NotSafe,
                "global access must not free secret paths: {c}"
            );
        }
        // Templates and lookalikes stay free.
        for c in [
            "cat .env.example",
            "cat .env.sample",
            "grep x .env.example",
            "cat sub/.env.example",
            "cat env.txt",
            "cat keyboard.txt",
        ] {
            assert!(ok(c), "should be safe: {c}");
            assert_eq!(tier_global(c), BashTier::ReadOnly, "should be safe: {c}");
        }
        assert_eq!(tier_global("cat /home/u/.env"), BashTier::NotSafe);
        assert_eq!(tier_global("cat /home/u/.env.example"), BashTier::ReadOnly);
        assert_eq!(tier_global("cat ~/.ssh/id_rsa"), BashTier::NotSafe);
        assert_eq!(tier_global("cat < /home/u/.env"), BashTier::NotSafe);
        assert_eq!(tier_global("head ~/key.pem"), BashTier::NotSafe);
        assert_eq!(tier_global("cp /home/u/.env copy.txt"), BashTier::NotSafe);
        assert_eq!(
            tier_global("cp /home/u/.env.example copy.txt"),
            BashTier::WorkspaceWrite
        );
    }

    #[test]
    fn bash_c_scripts_are_split_and_classified() {
        assert_eq!(tier("bash -c 'cargo test && ls'"), BashTier::WorkspaceWrite);
        assert_eq!(tier("bash -c 'ls; rm -rf x'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'echo $(id)'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c ls"), BashTier::ReadOnly);
        assert_eq!(tier("sh -c 'ls | head -1'"), BashTier::ReadOnly);
        assert_eq!(tier("zsh -lc 'mkdir x'"), BashTier::WorkspaceWrite);
        assert_eq!(tier("bash -lc 'pwd'"), BashTier::ReadOnly);
        assert_eq!(tier("/bin/bash -c 'ls'"), BashTier::ReadOnly);
        assert_eq!(tier("bash -c 'ls > out.txt'"), BashTier::WorkspaceWrite);
        assert_eq!(tier("bash -c 'ls > /tmp/out'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'ls && cat .env'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'FOO=$(id) ls'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'echo `id`'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c '(ls)'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'ls $HOME'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c 'if true; then ls; fi'"), BashTier::NotSafe);
        assert_eq!(tier("bash -c"), BashTier::NotSafe);
        assert_eq!(tier("bash --version"), BashTier::NotSafe);
        assert_eq!(tier("bash -c ls extra"), BashTier::NotSafe);
        assert_eq!(
            tier("bash -c 'bash -c \"mkdir x\"'"),
            BashTier::WorkspaceWrite
        );
        assert_eq!(
            tier("bash -c 'timeout 5 cargo test'"),
            BashTier::WorkspaceWrite
        );
        // A quoted separator inside the script keeps it unsplittable: the
        // whole invocation stays NotSafe rather than being split apart.
        assert_eq!(tier("bash -c 'echo \"a; b\"'"), BashTier::NotSafe);
    }

    #[test]
    fn wrappers_are_stripped_but_sudo_and_xargs_are_not() {
        for c in [
            "timeout 5 ls",
            "timeout -k 2 5 ls -la",
            "timeout --kill-after=2 5 ls",
            "timeout 5s ls",
            "timeout -k2s 5 ls",
            "nice ls",
            "nice -n 5 ls",
            "nice -n5 ls",
            "nice -5 ls",
            "nohup ls",
            "stdbuf -oL cat f",
            "stdbuf -oL -eL -i0 ls",
            "stdbuf -o L ls",
            "command ls",
            "command -p ls",
            "command -v ls",
            "builtin pwd",
            "env ls",
            "env -i ls",
            "env timeout 5 ls",
            "timeout 5 nice -n 3 ls",
            "FOO=1 timeout 5 ls",
            "timeout 5 bash -c 'ls'",
        ] {
            assert!(ok(c), "should be safe: {c}");
        }
        // The wrapped command decides the tier, whatever it is.
        assert_eq!(tier("nice make"), tier("make"));
        assert_eq!(tier("timeout 5 cargo test"), BashTier::WorkspaceWrite);
        assert_eq!(tier("nice mkdir x"), BashTier::WorkspaceWrite);
        assert_eq!(tier("nohup touch x"), BashTier::WorkspaceWrite);
        // …and wrappers never weaken a denial.
        assert_eq!(tier("timeout 5 rm x"), BashTier::NotSafe);
        assert_eq!(tier("sudo ls"), BashTier::NotSafe);
        assert_eq!(tier("sudo timeout 5 ls"), BashTier::NotSafe);
        assert_eq!(tier("timeout 5 sudo ls"), BashTier::NotSafe);
        assert_eq!(tier("xargs ls"), BashTier::NotSafe);
        assert_eq!(tier("timeout ls"), BashTier::NotSafe);
        assert_eq!(tier("timeout 5"), BashTier::NotSafe);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_escapes_are_demoted_by_resolution() {
        use crate::tools::testutil::TempDir;
        use std::os::unix::fs::symlink;

        let ws = TempDir::new();
        let outside = TempDir::new();
        std::fs::write(outside.path().join("secret.txt"), "x").unwrap();
        symlink(outside.path(), ws.path().join("link")).unwrap();
        symlink(
            outside.path().join("secret.txt"),
            ws.path().join("filelink"),
        )
        .unwrap();

        // Reads and writes through a link out of the workspace demote…
        assert_eq!(
            classify("cat link/secret.txt", ws.path()),
            BashTier::NotSafe
        );
        assert_eq!(classify("cat filelink", ws.path()), BashTier::NotSafe);
        assert_eq!(classify("touch link/new.txt", ws.path()), BashTier::NotSafe);
        assert_eq!(
            classify("echo hi > link/new.txt", ws.path()),
            BashTier::NotSafe
        );
        // …while global access still frees the ordinary outside read, and
        // writes outside stay demoted there too.
        assert_eq!(
            classify_for("cat link/secret.txt", ws.path(), true),
            BashTier::ReadOnly
        );
        assert_eq!(
            classify_for("echo hi > link/new.txt", ws.path(), true),
            BashTier::NotSafe
        );

        // A symlink to a subdirectory inside the workspace stays fine.
        let real = ws.path().join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("file.txt"), "x").unwrap();
        symlink(&real, ws.path().join("inlink")).unwrap();
        assert_eq!(
            classify("cat inlink/file.txt", ws.path()),
            BashTier::ReadOnly
        );
        assert_eq!(
            classify("touch inlink/new.txt", ws.path()),
            BashTier::WorkspaceWrite
        );
        assert_eq!(
            classify("echo hi > inlink/new2.txt", ws.path()),
            BashTier::WorkspaceWrite
        );

        // Broken symlinks fail closed, for reads and writes alike.
        symlink(
            outside.path().join("missing-target"),
            ws.path().join("brokenfile"),
        )
        .unwrap();
        symlink(
            outside.path().join("missing-dir"),
            ws.path().join("brokendir"),
        )
        .unwrap();
        assert_eq!(classify("cat brokenfile", ws.path()), BashTier::NotSafe);
        assert_eq!(
            classify("echo hi > brokenfile", ws.path()),
            BashTier::NotSafe
        );
        assert_eq!(
            classify("cat brokendir/new.txt", ws.path()),
            BashTier::NotSafe
        );
        assert_eq!(
            classify("touch brokendir/new.txt", ws.path()),
            BashTier::NotSafe
        );

        // Excluded directories (the vault) are never free, even when the link
        // stays inside the workspace and the filename looks innocent.
        let vault = TempDir::new();
        std::fs::write(vault.path().join("innocent.txt"), "x").unwrap();
        symlink(vault.path(), ws.path().join("vlink")).unwrap();
        let ex = [vault.path().to_path_buf()];
        assert_eq!(
            classify_with_exclusions("cat vlink/innocent.txt", ws.path(), true, &ex),
            BashTier::NotSafe
        );
        let abs = vault.path().join("innocent.txt");
        assert_eq!(
            classify_with_exclusions(&format!("cat {}", abs.display()), ws.path(), true, &ex),
            BashTier::NotSafe
        );
        let inner_vault = ws.path().join("inner-vault");
        std::fs::create_dir(&inner_vault).unwrap();
        std::fs::write(inner_vault.join("data.txt"), "x").unwrap();
        symlink(&inner_vault, ws.path().join("vinner")).unwrap();
        let ex_inner = [inner_vault.clone()];
        assert_eq!(
            classify_with_exclusions("cat vinner/data.txt", ws.path(), false, &ex_inner),
            BashTier::NotSafe
        );
        assert_eq!(
            classify_with_exclusions("touch vinner/new.txt", ws.path(), false, &ex_inner),
            BashTier::NotSafe
        );
    }
}
