//! Minimal incremental Server-Sent Events parser (data lines only).

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    /// Feed raw bytes; returns the `data` payload of every event completed by them.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        // Walk a cursor over the whole buffer and drop the consumed prefix
        // once, instead of shifting the remainder per completed event.
        let mut start = 0usize;
        while let Some((rel_end, sep_len)) = find_boundary(&self.buf[start..]) {
            let end = start + rel_end;
            let text = String::from_utf8_lossy(&self.buf[start..end]);
            let mut data: Vec<&str> = Vec::new();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("data:") {
                    data.push(rest.strip_prefix(' ').unwrap_or(rest));
                }
            }
            if !data.is_empty() {
                out.push(data.join("\n"));
            }
            start = end + sep_len;
        }
        if start > 0 {
            self.buf.drain(..start);
        }
        out
    }
}

/// Earliest blank-line boundary: returns (index of block end, separator length).
fn find_boundary(buf: &[u8]) -> Option<(usize, usize)> {
    let lf = buf.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2));
    let crlf = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, 4));
    match (lf, crlf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_split_chunks_and_crlf() {
        let mut p = SseParser::default();
        assert!(p.push(b"data: {\"a\":").is_empty());
        assert_eq!(p.push(b"1}\n\ndata: two\r\n\r\n"), vec!["{\"a\":1}", "two"]);
    }

    #[test]
    fn joins_multiline_and_skips_comments() {
        let mut p = SseParser::default();
        let out = p.push(b": keepalive\n\nevent: x\ndata: a\ndata: b\n\n");
        assert_eq!(out, vec!["a\nb"]);
    }

    #[test]
    fn many_events_one_chunk_and_split_boundaries() {
        let mut p = SseParser::default();
        let chunk = b"data: one\n\ndata: two\r\n\r\ndata: three\n\ndata: par";
        assert_eq!(p.push(chunk), vec!["one", "two", "three"]);
        assert_eq!(p.push(b"tial\n\ndata: four\r\n\r"), vec!["partial"]);
        assert_eq!(p.push(b"\ndata: five\n\n"), vec!["four", "five"]);
        assert!(p.push(b"").is_empty());
    }
}
