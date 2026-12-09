//! snapcompact: archive discarded history as dense bitmap pages instead of summarizing it.
//!
//! No model call. The history is serialized to text, wrapped onto fixed-size grayscale pages with
//! a built-in 8x8 font, PNG-encoded, and replayed to the (vision) model as image parts. Nothing is
//! paraphrased, so exact strings survive; the cost is that image recall is imperfect and the log
//! grows by the PNG bytes. Later compactions re-render from the archive *text*, never from old
//! PNGs, so quality does not decay.

use base64::Engine;
use font8x8::legacy::BASIC_LEGACY;
use wot_protocol::SessionEvent;

use super::summary::{files, head_tail, previous_text, serialize};
use super::{CompactError, Ctx, Events, Piece};

/// Page size in pixels (square). 1568 is the long edge Claude and GPT models take unscaled.
pub const PAGE: usize = 1568;
const CELL_W: usize = 8;
const CELL_H: usize = 9;
pub const COLS: usize = PAGE / CELL_W;
pub const ROWS: usize = PAGE / CELL_H;
/// Pixel multiplier for glyphs (1 = densest; 2 = twice as large, a quarter of the text per page).
pub const SCALE: usize = 1;
/// Hard cap on pages per compaction; beyond it the summary method takes over.
pub const MAX_FRAMES: usize = 24;
const TOOL_CAP: usize = 2_000;

fn glyph(c: char) -> &'static [u8; 8] {
    let i = if (c as u32) < 128 && (c == '\t' || (c as u32) >= 32) {
        if c == '\t' { 32 } else { c as usize }
    } else {
        '?' as usize
    };
    &BASIC_LEGACY[i]
}

/// Wrap `text` onto lines that fit a page at `scale` (hard wrap, tabs as 2 spaces).
fn wrap(text: &str, scale: usize) -> Vec<String> {
    let cols = COLS / scale;
    let mut lines = Vec::new();
    for raw in text.replace('\t', "  ").split('\n') {
        let chars: Vec<char> = raw.chars().filter(|c| *c != '\r').collect();
        if chars.is_empty() {
            lines.push(String::new());
            continue;
        }
        for chunk in chars.chunks(cols) {
            lines.push(chunk.iter().collect());
        }
    }
    lines
}

fn render_page(lines: &[String], scale: usize) -> Result<Vec<u8>, CompactError> {
    let mut px = vec![255u8; PAGE * PAGE];
    for (row, line) in lines.iter().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            let g = glyph(ch);
            for (gy, bits) in g.iter().enumerate() {
                for gx in 0..8usize {
                    if bits >> gx & 1 == 1 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let x = (col * CELL_W + gx) * scale + dx;
                                let y = (row * CELL_H + gy) * scale + dy;
                                if x < PAGE && y < PAGE {
                                    px[y * PAGE + x] = 0;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, PAGE as u32, PAGE as u32);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc
            .write_header()
            .map_err(|e| CompactError::Render(e.to_string()))?;
        w.write_image_data(&px)
            .map_err(|e| CompactError::Render(e.to_string()))?;
    }
    Ok(out)
}

/// Render `text` into base64 PNG pages. `None` when it would need more than `MAX_FRAMES`.
pub fn render(text: &str) -> Result<Option<Vec<String>>, CompactError> {
    render_scaled(text, SCALE)
}

pub fn render_scaled(text: &str, scale: usize) -> Result<Option<Vec<String>>, CompactError> {
    let scale = scale.max(1);
    let lines = wrap(text, scale);
    let rows = ROWS / scale;
    if lines.len().div_ceil(rows) > MAX_FRAMES {
        return Ok(None);
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut frames = Vec::new();
    for page in lines.chunks(rows) {
        frames.push(b64.encode(render_page(page, scale)?));
    }
    Ok(Some(frames))
}

pub(crate) fn compact(
    cx: &Ctx<'_>,
    discarded: &Events,
    prev: Option<&SessionEvent>,
) -> Result<Option<Piece>, CompactError> {
    if !cx.cfg.vision {
        return Ok(None);
    }
    let mut archive = String::new();
    if let Some(p) = previous_text(prev) {
        archive.push_str(&p);
        archive.push_str("\n\n");
    }
    archive.push_str(&serialize(discarded, TOOL_CAP));
    let _ = head_tail; // (tool results are already capped head+tail by `serialize`)
    let Some(frames) = render_scaled(&archive, cx.cfg.snap_scale)? else {
        return Ok(None); // too big for pages: let the summary tier handle it
    };
    // Only worth it when the pages are clearly cheaper than the same text.
    let text_tokens = super::estimate_tokens(archive.len());
    if frames.len() as u64 * cx.cfg.frame_tokens * 10 > text_tokens * 6 {
        return Ok(None);
    }
    let (read, modified) = files(discarded, prev);
    let mut guide = format!(
        "{} page(s). Transcript markers: [User], [Assistant], \
[Assistant tool calls], [Tool result]. Long tool results are shortened in the middle.",
        frames.len()
    );
    if !read.is_empty() {
        guide.push_str(&format!(
            "\n\n<read-files>\n{}\n</read-files>",
            read.join("\n")
        ));
    }
    if !modified.is_empty() {
        guide.push_str(&format!(
            "\n\n<modified-files>\n{}\n</modified-files>",
            modified.join("\n")
        ));
    }
    Ok(Some(Piece {
        summary: guide,
        files_read: read,
        files_modified: modified,
        frames,
        archive,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual probe: `SNAP_OUT=/path/page.png cargo test -p wot-core dump_sample -- --ignored`.
    #[test]
    #[ignore]
    fn dump_sample() {
        let text = std::env::var("SNAP_TEXT").unwrap_or_else(|_| "hello".into());
        let out = std::env::var("SNAP_OUT").unwrap();
        let scale = std::env::var("SNAP_SCALE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let f = render_scaled(&text, scale).unwrap().unwrap();
        let png = base64::engine::general_purpose::STANDARD
            .decode(&f[0])
            .unwrap();
        std::fs::write(out, png).unwrap();
    }

    #[test]
    fn renders_pages_and_refuses_oversize() {
        let f = render("hello\nworld").unwrap().unwrap();
        assert_eq!(f.len(), 1);
        let png = base64::engine::general_purpose::STANDARD
            .decode(&f[0])
            .unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let huge = "x".repeat(COLS * ROWS * (MAX_FRAMES + 1));
        assert!(render(&huge).unwrap().is_none());
        // Pages: one past the page height needs two frames.
        let two = (0..ROWS + 1).map(|_| "line").collect::<Vec<_>>().join("\n");
        assert_eq!(render(&two).unwrap().unwrap().len(), 2);
    }

    #[test]
    fn wrap_splits_long_lines_and_keeps_blanks() {
        let w = wrap(&format!("{}\n\nab", "a".repeat(COLS + 3)), 1);
        assert_eq!(w.len(), 4);
        assert_eq!(w[1].len(), 3);
        assert_eq!(w[2], "");
    }
}
