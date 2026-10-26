/// Incremental SSE line buffer.
///
/// Network chunks are not aligned to UTF-8 code points. Decoding each chunk
/// independently turns a multi-byte character split across two chunks into
/// U+FFFD. This buffer keeps raw bytes until a complete newline-terminated line
/// is available, then decodes the complete line.
#[derive(Default)]
pub(crate) struct SseBuffer {
    bytes: Vec<u8>,
}

impl SseBuffer {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.bytes.extend_from_slice(chunk);
        let mut lines = Vec::new();
        let mut start = 0;
        while let Some(offset) = self.bytes[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + offset;
            let line = &self.bytes[start..end];
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            lines.push(String::from_utf8_lossy(line).into_owned());
            start = end + 1;
        }
        if start > 0 {
            self.bytes.drain(..start);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::SseBuffer;

    #[test]
    fn keeps_multibyte_characters_split_across_chunks() {
        let mut buffer = SseBuffer::new();
        assert!(buffer.push("data: 你".as_bytes()).is_empty());
        let lines = buffer.push("好\n\n".as_bytes());
        assert_eq!(lines, vec!["data: 你好".to_string(), String::new()]);
        assert!(!lines[0].contains('\u{fffd}'));
    }

    #[test]
    fn strips_crlf_and_returns_complete_lines() {
        let mut buffer = SseBuffer::new();
        let lines = buffer.push(b"data: one\r\ndata: two\n");
        assert_eq!(
            lines,
            vec!["data: one".to_string(), "data: two".to_string()]
        );
    }
}
