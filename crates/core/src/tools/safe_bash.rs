//! Decides whether a bash command is read-only enough to run without asking.
//!
//! This is deliberately conservative: anything it cannot fully understand is "not safe", which just
//! means the user gets asked. It is a convenience filter, not a security boundary (that is the
//! sandbox's job): it parses quoting, splits compound commands, and requires every segment to be an
//! allowlisted command with no way to write files or run other programs.

use std::path::Path;

/// Commands that only read and print, whatever their arguments (apart from the path guard below).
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
    "tree",
    "sort",
    "find",
    "git",
];

/// Git subcommands that never modify the repository or run external programs.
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

/// True when `command` can run without approval: every part is a known read-only command and it
/// stays inside `workspace`.
pub fn is_read_only(command: &str, workspace: &Path) -> bool {
    let Some(segments) = split(command) else {
        return false;
    };
    !segments.is_empty() && segments.iter().all(|words| segment_ok(words, workspace))
}

fn segment_ok(words: &[String], workspace: &Path) -> bool {
    let Some((cmd, args)) = words.split_first() else {
        return false;
    };
    let cmd = cmd.as_str();
    if !READ_ONLY.contains(&cmd) {
        return false;
    }
    if cmd == "git" {
        match args.first() {
            Some(sub) if GIT_READ_ONLY.contains(&sub.as_str()) => {}
            _ => return false,
        }
    }
    args.iter()
        .all(|a| !forbidden_arg(cmd, a) && path_ok(a, workspace))
}

/// Reads outside the workspace are not free: they could pull secrets into the model context.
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

/// Splits on `&&`, `||`, `;`, `|` and newlines into argv lists. `None` when the command uses
/// anything we do not model: substitutions, subshells, variables, backslashes, background jobs, or
/// redirects other than `2>&1` and `>/dev/null`.
fn split(command: &str) -> Option<Vec<Vec<String>>> {
    let chars: Vec<char> = command.chars().collect();
    let mut segments: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut i = 0;

    macro_rules! end_word {
        () => {
            if in_word {
                words.push(std::mem::take(&mut word));
                in_word = false;
            }
        };
    }
    macro_rules! end_segment {
        () => {
            end_word!();
            if words.is_empty() {
                return None; // empty command between separators
            }
            segments.push(std::mem::take(&mut words));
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
            '$' | '`' | '\\' | '(' | ')' | '{' | '}' | '<' | '!' => return None,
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
                if chars.get(i + 1) == Some(&'&') {
                    end_segment!();
                    i += 1;
                } else {
                    return None; // background job or `&>`
                }
            }
            '>' => {
                // Only `2>&1`, `>&2`-less forms and `>/dev/null` are understood.
                if matches!(word.as_str(), "1" | "2") && in_word {
                    word.clear();
                    in_word = false;
                }
                end_word!();
                i += 1;
                while chars.get(i) == Some(&' ') {
                    i += 1;
                }
                let rest: String = chars[i..].iter().collect();
                let skip = if rest.starts_with("&1") || rest.starts_with("&2") {
                    2
                } else if rest.starts_with("/dev/null") {
                    9
                } else {
                    return None;
                };
                match chars.get(i + skip) {
                    None | Some(' ' | '\t' | '\n' | ';' | '|' | '&') => {}
                    Some(_) => return None,
                }
                i += skip;
                continue;
            }
            _ => {
                in_word = true;
                word.push(c);
            }
        }
        i += 1;
    }
    if in_word {
        words.push(word);
    }
    // A dangling `&&`, `|` or `;` means the command is incomplete: not something to auto-run.
    let dangling = words.is_empty() && command.trim_end().ends_with(['&', '|']);
    if dangling {
        return None;
    }
    if !words.is_empty() {
        segments.push(words);
    }
    Some(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(cmd: &str) -> bool {
        is_read_only(cmd, Path::new("/work/space"))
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
        ] {
            assert!(ok(c), "should be safe: {c}");
        }
    }

    #[test]
    fn writers_and_executors_are_not() {
        for c in [
            "rm -rf x",
            "ls > out.txt",
            "echo hi >> f",
            "cat < f",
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
            "FOO=1 ls",
        ] {
            assert!(!ok(c), "should need approval: {c}");
        }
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
        ] {
            assert!(!ok(c), "should need approval: {c}");
        }
        assert!(ok("cat /work/space/a.txt"));
        assert!(ok("ls ."));
    }

    #[test]
    fn quoted_separators_stay_inside_words() {
        assert!(ok("echo 'a && rm b; c | d'"));
        assert!(ok("grep \"a|b\" file"));
    }
}
