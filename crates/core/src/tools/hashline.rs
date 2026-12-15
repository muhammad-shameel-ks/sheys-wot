//! Hashline edits: every line shown to the model is tagged `LINE:HASH`, and edits
//! target those anchors. Anchors are validated against the pre-edit snapshot, edits
//! are applied bottom-up, and fresh anchors are returned so the model never has to
//! re-read the file or reproduce unchanged text.

use serde::Deserialize;
use xxhash_rust::xxh32::xxh32;

/// 2-hex-char hash of a line with all whitespace removed.
pub fn line_hash(line: &str) -> String {
    let stripped: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    format!("{:02x}", xxh32(stripped.as_bytes(), 0) & 0xff)
}

/// Split into lines, remembering whether the text ended with a newline.
pub fn split_lines(text: &str) -> (Vec<&str>, bool) {
    if text.is_empty() {
        return (Vec::new(), false);
    }
    let trailing = text.ends_with('\n');
    let body = if trailing {
        &text[..text.len() - 1]
    } else {
        text
    };
    (body.split('\n').collect(), trailing)
}

/// Render `lines` as `N:HH|text`, numbering from `first_line_no` (1-based).
pub fn render<S: AsRef<str>>(lines: &[S], first_line_no: usize) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let l = l.as_ref();
        out.push_str(&format!("{}:{}|{}\n", first_line_no + i, line_hash(l), l));
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    /// Replace `anchor` (or the inclusive range `anchor..=end`) with `text`.
    /// Empty `text` deletes the lines.
    Replace {
        anchor: String,
        #[serde(default)]
        end: Option<String>,
        text: String,
    },
    /// Insert `text` after the anchored line. Anchor `0` means start of file.
    InsertAfter { anchor: String, text: String },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EditError {
    #[error("{0}")]
    Invalid(String),
    #[error("stale anchors (nothing was changed):\n{0}")]
    Stale(String),
}

#[derive(Debug)]
pub struct Applied {
    pub content: String,
    /// Fresh anchors for the changed regions (with a little context).
    pub fresh: String,
    /// Display-only unified diff of the change (see [`Diff`]).
    pub diff: String,
}

struct Anchor {
    line: usize,
    hash: Option<String>,
}

fn parse_anchor(s: &str) -> Result<Anchor, EditError> {
    let s = s.trim();
    let bad = || EditError::Invalid(format!("bad anchor {s:?}; expected LINE:HASH like 12:ab"));
    let (line, hash) = match s.split_once(':') {
        Some((l, h)) => (l, Some(h.trim().to_ascii_lowercase())),
        None => (s, None),
    };
    let line: usize = line.trim().parse().map_err(|_| bad())?;
    if line > 0 && hash.is_none() {
        return Err(bad());
    }
    Ok(Anchor { line, hash })
}

fn text_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let t = text.strip_suffix('\n').unwrap_or(text);
    t.split('\n').map(str::to_owned).collect()
}

struct Splice {
    at: usize,
    remove: usize,
    insert: Vec<String>,
}

pub fn apply(content: &str, ops: &[EditOp]) -> Result<Applied, EditError> {
    if ops.is_empty() {
        return Err(EditError::Invalid("no edits given".into()));
    }
    let (orig, trailing) = split_lines(content);
    let total = orig.len();

    // Resolve and validate everything against the pre-edit snapshot first.
    let mut splices = Vec::new();
    let mut stale = Vec::new();
    let check = |a: &Anchor, stale: &mut Vec<String>| -> bool {
        if a.line == 0 {
            return true;
        }
        match orig.get(a.line - 1) {
            None => {
                stale.push(format!(
                    "anchor line {} is past the end of the file ({total} lines)",
                    a.line
                ));
                false
            }
            Some(l) => {
                let h = line_hash(l);
                if a.hash.as_deref() == Some(h.as_str()) {
                    true
                } else {
                    stale.push(format!(
                        "anchor {}:{} does not match; current line is {}:{}|{}",
                        a.line,
                        a.hash.clone().unwrap_or_default(),
                        a.line,
                        h,
                        l
                    ));
                    false
                }
            }
        }
    };

    for op in ops {
        match op {
            EditOp::Replace { anchor, end, text } => {
                let start = parse_anchor(anchor)?;
                if start.line == 0 {
                    return Err(EditError::Invalid(
                        "replace needs a real line anchor, not 0".into(),
                    ));
                }
                let end = match end {
                    Some(e) => parse_anchor(e)?,
                    None => Anchor {
                        line: start.line,
                        hash: start.hash.clone(),
                    },
                };
                if end.line < start.line {
                    return Err(EditError::Invalid(format!(
                        "range end {} is before start {}",
                        end.line, start.line
                    )));
                }
                let ok_s = check(&start, &mut stale);
                let ok_e = end.line == start.line || check(&end, &mut stale);
                if ok_s && ok_e {
                    splices.push(Splice {
                        at: start.line - 1,
                        remove: end.line - start.line + 1,
                        insert: text_lines(text),
                    });
                }
            }
            EditOp::InsertAfter { anchor, text } => {
                let a = parse_anchor(anchor)?;
                if check(&a, &mut stale) {
                    splices.push(Splice {
                        at: a.line,
                        remove: 0,
                        insert: text_lines(text),
                    });
                }
            }
        }
    }
    if !stale.is_empty() {
        return Err(EditError::Stale(stale.join("\n")));
    }

    // Reject overlaps. Inserts sort before replaces at the same position.
    splices.sort_by_key(|s| (s.at, s.remove));
    for w in splices.windows(2) {
        if w[1].at < w[0].at + w[0].remove {
            return Err(EditError::Invalid(
                "overlapping edits; merge them into one range".into(),
            ));
        }
    }

    // Where each splice's new text lands in the final file (ascending pass).
    let mut regions = Vec::new();
    let mut delta: isize = 0;
    for s in &splices {
        regions.push(((s.at as isize + delta) as usize, s.insert.len()));
        delta += s.insert.len() as isize - s.remove as isize;
    }

    // Apply bottom-up so earlier indices stay valid.
    let mut lines: Vec<String> = orig.iter().map(|s| s.to_string()).collect();
    for s in splices.iter().rev() {
        lines.splice(s.at..s.at + s.remove, s.insert.iter().cloned());
    }

    let mut out = lines.join("\n");
    if trailing || total == 0 {
        out.push('\n');
    }
    let fresh = fresh_anchors(&lines, &regions);
    let diff = splice_diff(&orig, &splices);
    Ok(Applied {
        content: out,
        fresh,
        diff,
    })
}

/// Context lines around each diff hunk.
const DIFF_CONTEXT: usize = 2;
/// Diff body caps: a huge rewrite must not bloat the event log.
const DIFF_MAX_LINES: usize = 400;
const DIFF_MAX_BYTES: usize = 32 * 1024;

/// Bounded unified-diff builder: `@@ -a,n +b,m @@` headers, then
/// ` `/`-`/`+` lines. Past the caps it stops and ends with
/// `\ diff truncated`.
struct Diff {
    out: String,
    lines: usize,
    full: bool,
}

impl Diff {
    fn new() -> Self {
        Self {
            out: String::new(),
            lines: 0,
            full: false,
        }
    }
    fn push(&mut self, mark: char, line: &str) {
        if self.full {
            return;
        }
        if self.lines >= DIFF_MAX_LINES || self.out.len() + line.len() > DIFF_MAX_BYTES {
            self.out.push_str("\\ diff truncated\n");
            self.full = true;
            return;
        }
        self.out.push(mark);
        self.out.push_str(line);
        self.out.push('\n');
        self.lines += 1;
    }
    fn hunk(&mut self, old_start: usize, old_n: usize, new_start: usize, new_n: usize) {
        if !self.full {
            self.out.push_str(&format!(
                "@@ -{},{old_n} +{},{new_n} @@\n",
                old_start + 1,
                new_start + 1
            ));
        }
    }
}

/// Unified diff of sorted, non-overlapping splices over `orig`; nearby
/// splices share one hunk.
fn splice_diff(orig: &[&str], splices: &[Splice]) -> String {
    let mut d = Diff::new();
    let mut delta: isize = 0;
    let mut i = 0;
    while i < splices.len() && !d.full {
        // Group splices whose context windows touch.
        let mut j = i;
        while j + 1 < splices.len()
            && splices[j + 1].at <= splices[j].at + splices[j].remove + 2 * DIFF_CONTEXT
        {
            j += 1;
        }
        let group = &splices[i..=j];
        let lo = group[0].at.saturating_sub(DIFF_CONTEXT);
        let last = &group[group.len() - 1];
        let hi = (last.at + last.remove + DIFF_CONTEXT).min(orig.len());
        let removed: usize = group.iter().map(|s| s.remove).sum();
        let inserted: usize = group.iter().map(|s| s.insert.len()).sum();
        let old_n = hi - lo;
        let new_n = old_n - removed + inserted;
        d.hunk(lo, old_n, (lo as isize + delta).max(0) as usize, new_n);
        let mut pos = lo;
        for s in group {
            for l in &orig[pos..s.at] {
                d.push(' ', l);
            }
            for l in &orig[s.at..s.at + s.remove] {
                d.push('-', l);
            }
            for l in &s.insert {
                d.push('+', l);
            }
            pos = s.at + s.remove;
        }
        for l in &orig[pos..hi] {
            d.push(' ', l);
        }
        delta += inserted as isize - removed as isize;
        i = j + 1;
    }
    d.out
}

/// Unified diff of a whole-file rewrite (`write`): common leading and
/// trailing lines are trimmed, the rest is one `-`/`+` hunk. Cheap (no
/// LCS) and exact for the usual single-region change; a new file is all
/// `+`. Empty when nothing changed.
pub fn text_diff(old: &str, new: &str) -> String {
    let (a, _) = split_lines(old);
    let (b, _) = split_lines(new);
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    if pre == a.len() && pre == b.len() {
        return String::new();
    }
    let splice = Splice {
        at: pre,
        remove: a.len() - pre - suf,
        insert: b[pre..b.len() - suf]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
    };
    splice_diff(&a, &[splice])
}

fn fresh_anchors(lines: &[String], regions: &[(usize, usize)]) -> String {
    const CONTEXT: usize = 2;
    const MAX_LINES: usize = 60;
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &(start, len) in regions {
        let lo = start.saturating_sub(CONTEXT);
        let hi = (start + len + CONTEXT).min(lines.len());
        match ranges.last_mut() {
            Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
            _ => ranges.push((lo, hi)),
        }
    }
    let mut out = String::new();
    let mut shown = 0;
    for (lo, hi) in ranges {
        if !out.is_empty() {
            out.push_str("...\n");
        }
        let hi = hi.min(lo + MAX_LINES.saturating_sub(shown));
        if lo < hi {
            out.push_str(&render(&lines[lo..hi], lo + 1));
            shown += hi - lo;
        }
        if shown >= MAX_LINES {
            out.push_str("[more changed lines not shown]\n");
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(content: &str, line: usize) -> String {
        let (lines, _) = split_lines(content);
        format!("{}:{}", line, line_hash(lines[line - 1]))
    }
    fn replace(a: &str, end: Option<&str>, text: &str) -> EditOp {
        EditOp::Replace {
            anchor: a.into(),
            end: end.map(Into::into),
            text: text.into(),
        }
    }

    const SRC: &str = "one\ntwo\nthree\nfour\n";

    #[test]
    fn hash_ignores_whitespace() {
        assert_eq!(line_hash("  let x =  1;"), line_hash("let x=1;"));
        assert_eq!(line_hash("a").len(), 2);
    }

    #[test]
    fn replaces_one_line_and_keeps_trailing_newline() {
        let r = apply(SRC, &[replace(&anchor(SRC, 2), None, "TWO")]).unwrap();
        assert_eq!(r.content, "one\nTWO\nthree\nfour\n");
        assert!(r.fresh.contains("2:") && r.fresh.contains("|TWO"));
    }

    #[test]
    fn edit_diff_shows_removed_and_added_lines_with_context() {
        let r = apply(SRC, &[replace(&anchor(SRC, 2), None, "TWO")]).unwrap();
        assert_eq!(r.diff, "@@ -1,4 +1,4 @@\n one\n-two\n+TWO\n three\n four\n");
        let ops = [
            replace(&anchor(SRC, 1), None, "ONE"),
            EditOp::InsertAfter {
                anchor: anchor(SRC, 4),
                text: "five".into(),
            },
        ];
        let r = apply(SRC, &ops).unwrap();
        assert_eq!(
            r.diff,
            "@@ -1,4 +1,5 @@\n-one\n+ONE\n two\n three\n four\n+five\n"
        );
    }

    #[test]
    fn text_diff_trims_common_lines_and_handles_new_files() {
        assert_eq!(text_diff("", "a\nb\n"), "@@ -1,0 +1,2 @@\n+a\n+b\n");
        assert_eq!(text_diff("a\nb\n", "a\nb\n"), "");
        let long_a = "1\n2\n3\n4\n5\n6\n7\n";
        let long_b = "1\n2\n3\nX\n5\n6\n7\n";
        assert_eq!(
            text_diff(long_a, long_b),
            "@@ -2,5 +2,5 @@\n 2\n 3\n-4\n+X\n 5\n 6\n"
        );
        let big: String = (0..1000).map(|i| format!("{i}\n")).collect();
        let d = text_diff("", &big);
        assert!(d.ends_with("\\ diff truncated\n"));
        assert!(d.lines().count() <= DIFF_MAX_LINES + 2);
    }

    #[test]
    fn replaces_range_and_deletes() {
        let r = apply(SRC, &[replace(&anchor(SRC, 2), Some(&anchor(SRC, 3)), "")]).unwrap();
        assert_eq!(r.content, "one\nfour\n");
    }

    #[test]
    fn inserts_after_and_at_start() {
        let ops = [
            EditOp::InsertAfter {
                anchor: anchor(SRC, 4),
                text: "five\n".into(),
            },
            EditOp::InsertAfter {
                anchor: "0".into(),
                text: "zero".into(),
            },
        ];
        let r = apply(SRC, &ops).unwrap();
        assert_eq!(r.content, "zero\none\ntwo\nthree\nfour\nfive\n");
    }

    #[test]
    fn multiple_edits_use_original_line_numbers() {
        // Both anchors refer to the pre-edit snapshot even though the first edit adds lines.
        let ops = [
            replace(&anchor(SRC, 1), None, "a\nb\nc"),
            replace(&anchor(SRC, 4), None, "FOUR"),
        ];
        let r = apply(SRC, &ops).unwrap();
        assert_eq!(r.content, "a\nb\nc\ntwo\nthree\nFOUR\n");
    }

    #[test]
    fn insert_before_adjacent_replace_is_not_an_overlap() {
        let ops = [
            replace(&anchor(SRC, 3), Some(&anchor(SRC, 4)), "X"),
            EditOp::InsertAfter {
                anchor: anchor(SRC, 2),
                text: "ins".into(),
            },
        ];
        assert_eq!(apply(SRC, &ops).unwrap().content, "one\ntwo\nins\nX\n");
    }

    #[test]
    fn stale_anchor_changes_nothing_and_shows_current_line() {
        let err = apply(SRC, &[replace("2:00", None, "x")]).unwrap_err();
        match err {
            EditError::Stale(m) => assert!(m.contains("|two"), "{m}"),
            e => panic!("unexpected {e:?}"),
        }
    }

    #[test]
    fn rejects_overlap_and_bad_input() {
        let ops = [
            replace(&anchor(SRC, 1), Some(&anchor(SRC, 3)), "x"),
            replace(&anchor(SRC, 2), None, "y"),
        ];
        assert!(matches!(apply(SRC, &ops), Err(EditError::Invalid(_))));
        assert!(matches!(
            apply(SRC, &[replace("zz", None, "x")]),
            Err(EditError::Invalid(_))
        ));
        assert!(matches!(apply(SRC, &[]), Err(EditError::Invalid(_))));
    }

    #[test]
    fn preserves_missing_trailing_newline_and_fills_empty_file() {
        let src = "a\nb";
        let r = apply(src, &[replace(&anchor(src, 2), None, "B")]).unwrap();
        assert_eq!(r.content, "a\nB");
        let r = apply(
            "",
            &[EditOp::InsertAfter {
                anchor: "0".into(),
                text: "hi".into(),
            }],
        )
        .unwrap();
        assert_eq!(r.content, "hi\n");
    }
}
