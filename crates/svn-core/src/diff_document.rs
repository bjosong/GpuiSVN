//! Line index for the virtualized diff panes.
//!
//! The GPUI list elements need to jump to an arbitrary line without rescanning
//! the diff from the beginning, so each loaded diff stores the byte offset where
//! every line starts. The offsets are built while the diff streams in, so the UI
//! thread never scans a multi-megabyte document.

/// Byte offsets of the first character of each line yielded by `str::lines`.
pub fn line_offsets(text: &str) -> Vec<u32> {
    if text.is_empty() {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut offsets = Vec::with_capacity(bytes.len() / 40 + 1);
    offsets.push(0);
    for (index, byte) in bytes.iter().enumerate() {
        // A trailing newline does not produce another line in `str::lines`.
        if *byte == b'\n' && index + 1 < bytes.len() {
            offsets.push((index + 1) as u32);
        }
    }
    offsets
}

/// Returns one line without its `\n` or `\r\n`, matching `str::lines`.
pub fn line_at<'a>(text: &'a str, offsets: &[u32], index: usize) -> Option<&'a str> {
    let start = *offsets.get(index)? as usize;
    let end = if let Some(next) = offsets.get(index + 1) {
        *next as usize - 1
    } else if text.ends_with('\n') {
        text.len() - 1
    } else {
        text.len()
    };
    let line = text.get(start..end)?;
    Some(line.strip_suffix('\r').unwrap_or(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(text: &str) -> Vec<&str> {
        let offsets = line_offsets(text);
        (0..offsets.len())
            .map(|index| line_at(text, &offsets, index).unwrap())
            .collect()
    }

    #[test]
    fn indexes_match_str_lines() {
        for text in [
            "",
            "a",
            "a\n",
            "\n",
            "\n\n",
            "a\nb\r\nc\nd",
            "--- old\r\n+++ new\r\n@@ -1 +1 @@\r\n-old\r\n+new\r\n",
        ] {
            assert_eq!(collect(text), text.lines().collect::<Vec<_>>(), "{text:?}");
        }
    }

    #[test]
    fn returns_none_after_the_last_line() {
        let text = "a\nb";
        let offsets = line_offsets(text);
        assert!(line_at(text, &offsets, offsets.len()).is_none());
        assert!(line_at("", &line_offsets(""), 0).is_none());
    }
}
