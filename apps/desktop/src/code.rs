//! Quiet syntax colours for the side panel's read-only code: one small lexer that knows comments,
//! strings, numbers and a shared keyword list. Colours are resolved per visible row, so a theme
//! change needs no re-parse.

use rune::{El, Span};

use crate::{AMBER, State, TEXT3, body, c};

/// Row height of code at text size 1; long lines wrap, so rows can be taller.
pub(crate) const LINE_H: f32 = 18.0;
const KEYWORD: &str = "#5aa9ff";
const STRING: &str = "#7ee0c3";

pub(crate) struct Lang {
    /// What starts a comment that runs to the end of the line.
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: bool,
}

static PLAIN: Lang = Lang {
    line: &[],
    block: None,
    quotes: &[],
    keywords: false,
};
static CURLY: Lang = Lang {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"', '\'', '`'],
    keywords: true,
};
/// `'` starts a lifetime as often as a character.
static RUST: Lang = Lang {
    line: &["//"],
    block: Some(("/*", "*/")),
    quotes: &['"'],
    keywords: true,
};
static HASH: Lang = Lang {
    line: &["#"],
    block: None,
    quotes: &['"', '\'', '`'],
    keywords: true,
};
static CSS: Lang = Lang {
    line: &[],
    block: Some(("/*", "*/")),
    quotes: &['"', '\''],
    keywords: false,
};
static MARKUP: Lang = Lang {
    line: &[],
    block: Some(("<!--", "-->")),
    quotes: &['"'],
    keywords: false,
};
static SQL: Lang = Lang {
    line: &["--"],
    block: Some(("/*", "*/")),
    quotes: &['\'', '"'],
    keywords: true,
};
static JSON: Lang = Lang {
    line: &[],
    block: None,
    quotes: &['"'],
    keywords: true,
};

pub(crate) fn lang(path: &str) -> &'static Lang {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit('.').next().unwrap_or("") {
        "rs" => &RUST,
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "c" | "h" | "cc" | "cpp" | "hpp" | "cs"
        | "java" | "kt" | "swift" | "go" | "scala" | "dart" | "php" | "zig" | "proto" => &CURLY,
        "py" | "rb" | "sh" | "bash" | "zsh" | "fish" | "toml" | "yaml" | "yml" | "ini" | "conf"
        | "env" | "Dockerfile" | "Makefile" | "justfile" | "gitignore" | "lock" => &HASH,
        "css" | "scss" | "less" => &CSS,
        "html" | "htm" | "xml" | "svg" | "vue" | "svelte" => &MARKUP,
        "sql" | "lua" => &SQL,
        "json" | "jsonc" => &JSON,
        _ => &PLAIN,
    }
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "abstract"
            | "and"
            | "as"
            | "async"
            | "await"
            | "begin"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "crate"
            | "def"
            | "default"
            | "defer"
            | "del"
            | "do"
            | "done"
            | "dyn"
            | "elif"
            | "else"
            | "end"
            | "enum"
            | "except"
            | "export"
            | "extends"
            | "extern"
            | "false"
            | "False"
            | "fi"
            | "final"
            | "finally"
            | "fn"
            | "for"
            | "from"
            | "func"
            | "function"
            | "go"
            | "if"
            | "impl"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "is"
            | "lambda"
            | "let"
            | "local"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "new"
            | "nil"
            | "None"
            | "not"
            | "null"
            | "or"
            | "package"
            | "pass"
            | "private"
            | "protected"
            | "pub"
            | "public"
            | "raise"
            | "ref"
            | "return"
            | "select"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "switch"
            | "then"
            | "this"
            | "throw"
            | "trait"
            | "true"
            | "True"
            | "try"
            | "type"
            | "typeof"
            | "undefined"
            | "unsafe"
            | "use"
            | "using"
            | "var"
            | "void"
            | "where"
            | "while"
            | "with"
            | "yield"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "INTO"
            | "UPDATE"
            | "DELETE"
            | "CREATE"
            | "TABLE"
            | "JOIN"
            | "ON"
            | "AND"
            | "OR"
            | "NOT"
            | "NULL"
            | "ORDER"
            | "BY"
            | "GROUP"
            | "LIMIT"
            | "VALUES"
            | "SET"
            | "INDEX"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Comment,
    Str,
    Number,
    Keyword,
}

/// Coloured byte ranges of one line. `in_block` says whether the line starts inside a block
/// comment, and is left saying whether the next one does.
pub(crate) fn tokens(lang: &Lang, line: &str, in_block: &mut bool) -> Vec<(usize, usize, Token)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        if let Some((open, close)) = lang.block
            && (*in_block || rest.starts_with(open))
        {
            let skip = if *in_block { 0 } else { open.len() };
            let end = rest[skip..].find(close).map(|i| skip + i + close.len());
            *in_block = end.is_none();
            let end = at + end.unwrap_or(rest.len());
            out.push((at, end, Token::Comment));
            at = end;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        // `#` and `--` inside a word or a URL are not comments.
        let boundary = line[..at]
            .chars()
            .next_back()
            .is_none_or(|p| !p.is_alphanumeric() && p != ':');
        if boundary && lang.line.iter().any(|m| rest.starts_with(m)) {
            out.push((at, line.len(), Token::Comment));
            break;
        }
        if lang.quotes.contains(&ch) {
            let mut escaped = false;
            let end = rest[ch.len_utf8()..]
                .char_indices()
                .find(|(_, x)| {
                    let hit = *x == ch && !escaped;
                    escaped = *x == '\\' && !escaped;
                    hit
                })
                .map_or(line.len(), |(i, x)| at + ch.len_utf8() + i + x.len_utf8());
            out.push((at, end, Token::Str));
            at = end;
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' {
            let len = rest
                .find(|x: char| !x.is_alphanumeric() && x != '_')
                .unwrap_or(rest.len());
            let word = &rest[..len];
            if lang.keywords {
                if ch.is_ascii_digit() {
                    out.push((at, at + len, Token::Number));
                } else if is_keyword(word) {
                    out.push((at, at + len, Token::Keyword));
                }
            }
            at += len;
            continue;
        }
        at += ch.len_utf8();
    }
    out
}

/// For each line, whether it starts inside a block comment.
pub(crate) fn block_flags<'a>(lang: &Lang, lines: impl Iterator<Item = &'a str>) -> Vec<bool> {
    let mut inside = false;
    lines
        .map(|line| {
            let before = inside;
            if let Some((open, _)) = lang.block
                && (inside || line.contains(open))
            {
                tokens(lang, line, &mut inside);
            }
            before
        })
        .collect()
}

/// One line of code in the code font, wrapping anywhere so nothing is cut off.
pub(crate) fn line_el(lang: &Lang, line: &str, mut in_block: bool, ink: &str) -> El {
    let line = line.replace('\t', "    ");
    let spans = tokens(lang, &line, &mut in_block)
        .into_iter()
        .map(|(start, end, token)| {
            Span::new(start, end).color(c(match token {
                Token::Comment => TEXT3,
                Token::Str => STRING,
                Token::Number => AMBER,
                Token::Keyword => KEYWORD,
            }))
        })
        .collect();
    rune::rich(if line.is_empty() { " ".into() } else { line }, spans)
        .font(crate::body_lh(12.0, 400.0, LINE_H).mono())
        .color(c(ink))
        .wrap_anywhere()
        .selectable(true)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
}

/// Right-aligned line number, wide enough for `digits`.
pub(crate) fn gutter(number: Option<usize>, digits: usize) -> El {
    rune::row()
        .w((digits.max(2) as f32 * 7.4 + 2.0) * crate::theme::text_scale())
        .shrink_by(0.0)
        .justify_end()
        .child(
            rune::text(number.map(|n| n.to_string()).unwrap_or_default())
                .font(crate::body_lh(12.0, 400.0, LINE_H).mono())
                .color(c("#5c5c61"))
                .selectable(false),
        )
}

/// Height estimate of a code row, before it is measured.
pub(crate) fn row_h() -> f32 {
    LINE_H * crate::theme::text_scale()
}

/// A full-height scroller around a long virtual list of `count` rows.
pub(crate) fn rows(
    key: &str,
    count: usize,
    version: impl std::hash::Hash,
    row_key: impl Fn(&State, usize) -> String + 'static,
    build: impl Fn(&State, usize) -> El + 'static,
) -> El {
    rune::col()
        .key(format!("{key}-list"))
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count,
            row_h(),
            move |s: &State, i| std::borrow::Cow::Owned(row_key(s, i)),
            build,
        )
        .virtual_rows_version(version)
        .virtual_overscan(1.0, 0.5)
}

pub(crate) fn caption(key: &str, words: String) -> El {
    rune::text(words)
        .key(key.to_string())
        .font(body(13.0, 400.0))
        .color(c(TEXT3))
        .wrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(path: &str, line: &str) -> Vec<(String, Token)> {
        tokens(lang(path), line, &mut false)
            .into_iter()
            .map(|(a, b, t)| (line[a..b].to_string(), t))
            .collect()
    }

    #[test]
    fn colours_keywords_strings_numbers_and_comments() {
        assert_eq!(
            kinds("src/a.rs", "let x = \"a \\\" b\"; // 1 note"),
            [
                ("let".to_string(), Token::Keyword),
                ("\"a \\\" b\"".to_string(), Token::Str),
                ("// 1 note".to_string(), Token::Comment),
            ]
        );
        assert_eq!(kinds("a.py", "x = 42")[0], ("42".into(), Token::Number));
        assert_eq!(
            kinds("a.rs", "fn f<'a>(x: &'a str)"),
            [("fn".to_string(), Token::Keyword)]
        );
        // A URL is not a comment, and prose has no keywords.
        assert!(kinds("a.js", "see http://x.dev").is_empty());
        assert!(kinds("notes.md", "if this is for you").is_empty());
    }

    #[test]
    fn block_comments_span_lines_and_any_text_is_cut_on_char_boundaries() {
        let mut open = false;
        tokens(&CURLY, "a /* start", &mut open);
        assert!(open);
        let t = tokens(&CURLY, "still é */ let b", &mut open);
        assert!(!open);
        assert_eq!(t.len(), 2);
        for line in ["\"é", "`", "/*", "é'ü\\", "#é", "\\"] {
            for path in ["a.js", "a.py", "a.html", "a.sql"] {
                for (a, b, _) in tokens(lang(path), line, &mut false) {
                    assert!(line.get(a..b).is_some());
                }
            }
        }
    }
}
