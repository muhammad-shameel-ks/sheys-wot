//! A reply while it streams: formatted as it grows, revealed at a steady pace.
//!
//! Text arrives in uneven bursts. [`LiveReply::step`] (run from `poll`) moves a reveal position
//! towards the end of the received text, faster the further behind it is, and shows whole words
//! only, so a word never jumps to the next line halfway through. Markup that is still being typed
//! (`##`, half a link, a table without its separator row) waits until it can be drawn properly
//! ([`presentable`]).
//!
//! Every block except an open code fence ends at a blank line, so everything before the last one
//! is parsed once and kept; only the text after it is parsed again.

use crate::markdown::{ParsedMd, is_fence};

/// Reveal ticks (30 a second, the pace of the app's loops).
const TICK: f64 = 1.0 / 30.0;
/// The backlog shrinks by this time constant: long enough to smooth over bursts.
const CATCH_UP: f64 = 0.3;
/// Once the reply is complete, the rest should not keep the reader waiting.
const CATCH_UP_DONE: f64 = 0.08;
/// Slowest reveal, bytes a second.
const MIN_RATE: f64 = 60.0;
/// More than this is a replay or one large chunk, not typing: jump to its tail.
const MAX_BACKLOG: usize = 800;
/// A longer run without spaces (a URL, Chinese or Japanese text) is shown in pieces.
const LONG_WORD: usize = 28;
/// Never hold back more than this for an unfinished link.
const MAX_LINK_HOLD: usize = 400;

#[derive(Clone, Debug)]
pub(crate) struct LiveReply {
    /// Item key of the reply this belongs to.
    pub(crate) key: String,
    /// Reveal position in bytes; fractional so a slow reveal still advances.
    pos: f64,
    /// Bytes shown, before [`presentable`] trims unfinished markup.
    shown: usize,
    last_t: Option<f64>,
    /// Finished blocks, parsed once, and the byte offset where they end.
    pub(crate) settled: ParsedMd,
    settled_to: usize,
    /// The blocks still growing.
    pub(crate) tail: ParsedMd,
}

/// What a [`LiveReply::step`] did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Step {
    /// The shown text moved.
    pub(crate) changed: bool,
    /// Seconds until the next step is due; `None` waits for more text.
    pub(crate) wake: Option<f64>,
    /// Everything is shown and no more text is coming.
    pub(crate) finished: bool,
}

impl LiveReply {
    /// `shown`: bytes of the reply that are on screen already.
    pub(crate) fn new(key: String, shown: usize) -> Self {
        Self {
            key,
            pos: shown as f64,
            shown,
            last_t: None,
            settled: ParsedMd::default(),
            settled_to: 0,
            tail: ParsedMd::default(),
        }
    }

    /// Advance to clock time `t`. `streaming`: more text may come. `animate: false` shows
    /// everything received at once.
    pub(crate) fn step(&mut self, text: &str, streaming: bool, animate: bool, t: f64) -> Step {
        let first = self.last_t.is_none();
        let end = text.len() as f64;
        if first && !streaming || text.get(..self.shown).is_none() {
            // Replayed after the fact, or no longer the text this was built from.
            return Step {
                changed: true,
                wake: None,
                finished: true,
            };
        }
        if !animate {
            self.pos = end;
        } else if self.pos < end {
            let dt = self.last_t.map_or(TICK, |last| t - last);
            if dt < TICK - 0.002 {
                return Step {
                    wake: Some(TICK - dt),
                    ..Step::default()
                };
            }
            self.pos = self.pos.max(end - MAX_BACKLOG as f64);
            let over = if streaming { CATCH_UP } else { CATCH_UP_DONE };
            let rate = ((end - self.pos) / over).max(MIN_RATE);
            self.pos = (self.pos + rate * dt.min(0.05)).min(end);
        }
        self.last_t = Some(t);

        let caught_up = self.pos >= end;
        let shown = if caught_up && !streaming {
            text.len()
        } else {
            whole_words(text, self.shown, self.pos as usize)
        };
        let changed = first || shown != self.shown;
        if changed {
            self.shown = shown;
            self.parse(&text[..shown], caught_up && !streaming);
        }
        Step {
            changed: changed || (caught_up && !streaming),
            wake: (!caught_up).then_some(TICK),
            finished: caught_up && !streaming,
        }
    }

    fn parse(&mut self, shown: &str, complete: bool) {
        let to = settled_end(shown, self.settled_to);
        if to > self.settled_to {
            self.settled
                .append(ParsedMd::parse_part(&shown[self.settled_to..to]));
            self.settled_to = to;
        }
        let tail = &shown[self.settled_to..];
        let keep = if complete {
            tail.len()
        } else {
            presentable(tail)
        };
        self.tail = ParsedMd::parse_part(&tail[..keep]);
    }
}

/// The furthest word end at or before `pos`, never before `shown`.
fn whole_words(text: &str, shown: usize, pos: usize) -> usize {
    let mut pos = pos.min(text.len());
    while !text.is_char_boundary(pos) {
        pos -= 1;
    }
    if pos <= shown {
        return shown;
    }
    let new = &text[shown..pos];
    let word = new
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(i, ch)| i + ch.len_utf8());
    if new.len() - word > LONG_WORD {
        pos
    } else {
        shown + word
    }
}

/// End of the last block in `text[from..]` that later text cannot change: just past a blank line
/// or a closing fence. `from` must be such an end itself (or 0).
fn settled_end(text: &str, from: usize) -> usize {
    let (mut at, mut end, mut fenced) = (from, from, false);
    for line in text[from..].split_inclusive('\n') {
        at += line.len();
        if !line.ends_with('\n') {
            break;
        }
        if is_fence(line) {
            fenced = !fenced;
            if !fenced {
                end = at;
            }
        } else if !fenced && line.trim().is_empty() {
            end = at;
        }
    }
    end
}

/// How much of the growing text can be drawn without showing raw markup that the next words turn
/// into something else.
fn presentable(tail: &str) -> usize {
    let mut at = 0;
    // Where the open fence starts, and whether it is a QR code (drawn only when complete).
    let mut fence: Option<(usize, bool)> = None;
    // Where the run of `|` lines reaching the end starts, and its finished lines.
    let mut table: Option<(usize, usize)> = None;
    let (mut last, mut last_at) = ("", 0);
    for line in tail.split_inclusive('\n') {
        let ended = line.ends_with('\n');
        if is_fence(line) {
            if !ended {
                return at;
            }
            let qr = line.trim().trim_start_matches('`').trim() == "qr";
            fence = if fence.is_some() {
                None
            } else {
                Some((at, qr))
            };
            table = None;
        } else if fence.is_none() && line.trim_start().starts_with('|') {
            let (start, lines) = table.unwrap_or((at, 0));
            table = Some((start, lines + usize::from(ended)));
        } else {
            table = None;
        }
        if !ended {
            (last, last_at) = (line, at);
        }
        at += line.len();
    }
    let word = last.trim();
    let backticks = !word.is_empty() && word.bytes().all(|b| b == b'`');
    if let Some((start, qr)) = fence {
        return if qr {
            start
        } else if backticks {
            last_at
        } else {
            tail.len()
        };
    }
    // A table is one only once its separator row is in.
    if let Some((start, lines)) = table
        && lines < 2
    {
        return start;
    }
    if backticks || is_marker(word) {
        return last_at;
    }
    // A line that so far is only a code span is either a command on its own (a code block) or
    // the start of a sentence: the next words tell.
    if word.starts_with('`') && word.len() <= MAX_LINK_HOLD {
        let ticks = word.len() - word.trim_start_matches('`').len();
        if word[ticks..]
            .split_once('`')
            .is_none_or(|(_, after)| after.trim_start_matches('`').is_empty())
        {
            return last_at;
        }
    }
    match open_link(last) {
        Some(i) if last.len() - i <= MAX_LINK_HOLD => last_at + i,
        _ => tail.len(),
    }
}

/// A line that so far is only a heading, list, quote, rule or emphasis marker.
fn is_marker(line: &str) -> bool {
    let number = line.trim_end_matches('.');
    !line.is_empty()
        && (line.bytes().all(|b| b"#-*_>".contains(&b))
            || (line.len() - number.len() <= 1
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())))
}

/// Where a link that has not been closed yet starts.
fn open_link(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let (mut i, mut code) = (0, false);
    while i < bytes.len() {
        match bytes[i] {
            b'`' => code = !code,
            b'[' if !code => {
                let Some(close) = line[i..].find(']').map(|n| i + n) else {
                    return Some(i);
                };
                match bytes.get(close + 1) {
                    None => return Some(i),
                    Some(b'(') => {
                        let mut depth = 0;
                        let end = line[close + 1..].bytes().position(|b| {
                            depth += i32::from(b == b'(') - i32::from(b == b')');
                            depth == 0
                        });
                        match end {
                            Some(n) => i = close + 1 + n,
                            None => return Some(i),
                        }
                    }
                    Some(_) => {}
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Plan\n\nSome **bold** words, `code` and a [link](https://example.com/a_(b)) here.\n\
        - one\n- two [x] done\n  1. nested\n\n> quoted\n> more\n\n```rust\nfn main() {\n\n    ok();\n}\n```\n\
        after the fence\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n\n日本語のテキストは空白なしで長く続くことがあります。\n\nDone.";

    /// Shown after revealing the first `n` bytes: what the reader sees mid-stream.
    fn at(text: &str) -> Vec<crate::markdown::Block> {
        let mut live = LiveReply::new("k".into(), 0);
        live.parse(text, false);
        live.settled.append(live.tail);
        live.settled.blocks
    }

    #[test]
    fn growing_in_any_steps_ends_as_the_full_parse() {
        let full = ParsedMd::parse(SAMPLE);
        for step in [1, 7, 40] {
            let mut live = LiveReply::new("k".into(), 0);
            let mut n = 0;
            while n < SAMPLE.len() {
                n = (n + step).min(SAMPLE.len());
                while !SAMPLE.is_char_boundary(n) {
                    n += 1;
                }
                live.parse(&SAMPLE[..n], n == SAMPLE.len());
            }
            assert!(live.settled_to > 0, "finished blocks are kept");
            live.settled.append(live.tail);
            assert_eq!(live.settled.blocks, full.blocks, "step {step}");
            assert_eq!(live.settled.spans, full.spans, "step {step}");
        }
    }

    #[test]
    fn unfinished_markup_waits() {
        for (typed, shown) in [
            ("Hi\n## ", "Hi\n"),
            ("Hi\n- ", "Hi\n"),
            ("Hi\n12. ", "Hi\n"),
            ("Hi\n``", "Hi\n"),
            ("Hi\n```ru", "Hi\n"),
            ("Hi\n```qr\nhttps://exam", "Hi\n"),
            ("see [the docs](https://ex", "see "),
            ("see [the", "see "),
            ("Run:\n`npm ins", "Run:\n"),
            ("Run:\n`npm install`", "Run:\n"),
            ("| a | b |\n|--", ""),
            ("```\nlet a = 1;\n``", "```\nlet a = 1;\n"),
        ] {
            assert_eq!(&typed[..presentable(typed)], shown, "{typed:?}");
        }
        for whole in [
            "some **bold te",
            "a `[x` b",
            "`npm i` adds",
            "item [1] and [2](u) more",
            "```\n| a |\n[x",
            "| a | b |\n|---|---|\n| 1",
            "It was 42",
        ] {
            assert_eq!(presentable(whole), whole.len(), "{whole:?}");
        }
    }

    #[test]
    fn formatting_applies_while_the_text_is_open() {
        use crate::markdown::Block;
        assert_eq!(at("## Title wo"), [Block::Heading(2, "Title wo".into())]);
        assert_eq!(
            at("```rust\nfn a"),
            [Block::Code("rust".into(), "fn a".into())]
        );
        assert_eq!(at(""), []);
    }

    #[test]
    fn a_burst_is_spread_over_frames_in_whole_words() {
        let text = "several words arrive together in one single burst of text ";
        let mut live = LiveReply::new("k".into(), 0);
        let (mut t, mut steps) = (0.0, 0);
        while live.shown < text.len() {
            let step = live.step(text, true, true, t);
            assert!(text[..live.shown].is_empty() || text[..live.shown].ends_with(' '));
            steps += usize::from(step.changed);
            t += TICK;
            assert!(t < 2.0, "never stalls");
        }
        assert!(steps > 4, "spread out, not dumped: {steps}");
        assert_eq!(
            live.step(text, true, true, t).wake,
            None,
            "idle until more text"
        );
    }

    #[test]
    fn a_step_too_early_only_asks_to_be_woken() {
        let text = "word ".repeat(40);
        let mut live = LiveReply::new("k".into(), 0);
        live.step(&text, true, true, 1.0);
        let step = live.step(&text, true, true, 1.01);
        assert!(!step.changed && step.wake.is_some_and(|w| w < TICK));
    }

    #[test]
    fn the_end_is_reached_quickly_once_the_reply_is_complete() {
        let text = "word ".repeat(100) + "end";
        let mut live = LiveReply::new("k".into(), 0);
        live.step(&text, true, true, 0.0);
        let mut t = 0.0;
        loop {
            t += TICK;
            if live.step(&text, false, true, t).finished {
                break;
            }
            assert!(t < 0.6);
        }
        assert_eq!(live.shown, text.len());
    }

    #[test]
    fn unanimated_and_replayed_replies_are_not_paced() {
        let text = "word ".repeat(400);
        let mut live = LiveReply::new("k".into(), 0);
        live.step(&text, true, false, 0.0);
        assert_eq!(live.shown, text.len());
        assert!(
            LiveReply::new("k".into(), 0)
                .step(&text, false, true, 0.0)
                .finished
        );
        let mut late = LiveReply::new("k".into(), 0);
        late.step(&text, true, true, 0.0);
        assert!(late.shown >= text.len() - MAX_BACKLOG - 5);
    }
}
