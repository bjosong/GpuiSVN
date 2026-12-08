//! Decodes SVN command output that may mix UTF-8 metadata with file content in
//! a legacy locale encoding such as GBK.
//!
//! SVN itself runs with a UTF-8 locale on Unix, so paths, XML and messages are
//! UTF-8, while `diff` and `cat` copy the file bytes unchanged. A GBK file
//! therefore produces a stream where the header lines are UTF-8 and the content
//! lines are GBK. Decoding the whole stream with either encoding corrupts the
//! other part, so each line is decoded independently once the dominant encoding
//! has been detected.

use encoding_rs::{Encoding, GB18030, UTF_8};

/// How far the streaming decoder looks ahead before deciding the legacy
/// encoding. Diff headers are short, so the first content line is usually well
/// inside this window.
const DETECTION_SAMPLE_LIMIT: usize = 64 * 1024;

/// Lets the caller stop a stream once it has seen enough (a binary marker, an
/// unprintable line, or a size limit).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LineAction {
    Continue,
    Stop,
}

/// Outcome of one `StreamDecoder::feed` call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FeedResult {
    /// Every complete line was decoded and kept.
    Done,
    /// `on_line` asked to stop; the offending line was kept.
    Stopped,
    /// The decoded text exceeded the limit and the document was discarded.
    TooLarge,
}

/// Decodes a command's stdout incrementally, one line at a time.
///
/// The whole output is never held as raw bytes: complete lines are decoded and
/// appended as chunks arrive. Valid UTF-8 lines are copied unchanged; the first
/// invalid line decides the legacy encoding from the bytes seen so far (or from
/// the line itself when the early sample was all UTF-8), mirroring
/// [`decode_output`]. A chunk boundary may split a character, so an unfinished
/// line is kept until its newline arrives.
pub(crate) struct StreamDecoder {
    text: String,
    offsets: Vec<u32>,
    encoding: Option<&'static Encoding>,
    sample: Vec<u8>,
    pending: Vec<u8>,
}

impl StreamDecoder {
    pub(crate) fn new() -> Self {
        Self {
            text: String::new(),
            offsets: Vec::new(),
            encoding: None,
            sample: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Decodes every complete line in `bytes`. `on_line` receives each decoded
    /// line (including its trailing `\n`) and may stop the stream.
    pub(crate) fn feed(
        &mut self,
        bytes: &[u8],
        max_chars: usize,
        on_line: &mut dyn FnMut(&str) -> LineAction,
    ) -> FeedResult {
        self.pending.extend_from_slice(bytes);
        let pending = std::mem::take(&mut self.pending);
        let mut start = 0usize;
        let mut result = FeedResult::Done;
        for (index, byte) in pending.iter().enumerate() {
            if *byte != b'\n' {
                continue;
            }
            result = self.push_line(&pending[start..=index], max_chars, on_line);
            start = index + 1;
            if result != FeedResult::Done {
                break;
            }
        }
        if result == FeedResult::Done {
            // A single unfinished line larger than the budget can never be kept.
            if pending.len() - start > max_chars {
                self.discard();
                return FeedResult::TooLarge;
            }
            self.pending.extend_from_slice(&pending[start..]);
        }
        result
    }

    /// Decodes a trailing line that has no newline. The callback runs for it too,
    /// so a marker or binary content in the last line is still caught.
    pub(crate) fn finish(
        &mut self,
        max_chars: usize,
        on_line: &mut dyn FnMut(&str) -> LineAction,
    ) -> FeedResult {
        if self.pending.is_empty() {
            return FeedResult::Done;
        }
        let pending = std::mem::take(&mut self.pending);
        self.push_line(&pending, max_chars, on_line)
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    #[cfg(test)]
    pub(crate) fn offsets(&self) -> &[u32] {
        &self.offsets
    }

    pub(crate) fn into_parts(self) -> (String, Vec<u32>) {
        (self.text, self.offsets)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn push_line(
        &mut self,
        line: &[u8],
        max_chars: usize,
        on_line: &mut dyn FnMut(&str) -> LineAction,
    ) -> FeedResult {
        if self.encoding.is_none() {
            if self.sample.len() < DETECTION_SAMPLE_LIMIT {
                let room = DETECTION_SAMPLE_LIMIT - self.sample.len();
                self.sample.extend_from_slice(&line[..line.len().min(room)]);
            }
            if std::str::from_utf8(line).is_err() {
                self.encoding = Some(self.detect_from_sample(line));
            }
        }
        let start = self.text.len();
        if start >= max_chars {
            self.discard();
            return FeedResult::TooLarge;
        }
        match std::str::from_utf8(line) {
            Ok(text) => self.text.push_str(text),
            Err(_) => {
                let encoding = self.encoding.unwrap_or(GB18030);
                let (decoded, _, _) = encoding.decode(line);
                self.text.push_str(&decoded);
            }
        }
        if self.text.len() > max_chars {
            self.discard();
            return FeedResult::TooLarge;
        }
        self.offsets.push(u32::try_from(start).unwrap_or(u32::MAX));
        if on_line(&self.text[start..]) == LineAction::Stop {
            return FeedResult::Stopped;
        }
        FeedResult::Done
    }

    fn detect_from_sample(&self, failing: &[u8]) -> &'static Encoding {
        if std::str::from_utf8(&self.sample).is_ok() {
            // A late mixed-encoding line: the early sample cannot describe it.
            detect_encoding(failing)
        } else {
            detect_encoding(&self.sample)
        }
    }

    fn discard(&mut self) {
        self.text.clear();
        self.offsets.clear();
    }
}

/// Decodes bytes from an SVN process into a Rust string.
///
/// Valid UTF-8 is returned unchanged. Otherwise the encoding is guessed from the
/// whole sample and each invalid line is decoded with it.
pub fn decode_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // An explicit BOM describes the entire stream; mixed SVN output never starts
    // with one because the diff header comes first.
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (text, _, _) = encoding.decode(&bytes[bom_len..]);
        return text.into_owned();
    }
    decode_lines(bytes, detect_encoding(bytes))
}

/// Returns true when `bytes` look like text in a legacy multi-byte CJK encoding
/// (GBK, Big5, Shift_JIS, EUC-JP, EUC-KR or ISO-2022-JP) rather than binary.
///
/// Preview samples are cut at a fixed size and may end mid-character, so up to
/// three trailing bytes are dropped before re-checking whether the bytes decode
/// cleanly.
pub fn is_legacy_cjk_text(bytes: &[u8]) -> bool {
    if bytes.is_empty() || std::str::from_utf8(bytes).is_ok() {
        return false;
    }
    let encoding = detect_encoding(bytes);
    if encoding == UTF_8 || encoding.is_single_byte() {
        return false;
    }
    (0..=3).any(|trim| {
        let end = bytes.len().saturating_sub(trim);
        encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[..end])
            .is_some()
    })
}

/// Returns true when `bytes` look like human-readable text: valid UTF-8 (a
/// fixed-size sample may end in the middle of a character) or a legacy CJK
/// encoding, and contain no binary control bytes.
pub fn is_text_sample(bytes: &[u8]) -> bool {
    let utf8 = match std::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(error) => bytes.len() == 8192 && error.error_len().is_none(),
    };
    (utf8 || is_legacy_cjk_text(bytes))
        && !bytes
            .iter()
            .any(|byte| byte.is_ascii_control() && !matches!(byte, b'\n' | b'\r' | b'\t' | 12))
}

/// Returns true when already-decoded command output still looks like text.
///
/// Used before retrying a binary-marked diff with `--force`: real binary
/// content leaves replacement characters or control bytes behind.
pub fn is_displayable_text(text: &str) -> bool {
    !text.contains('\u{FFFD}')
        && !text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t' | '\u{c}'))
}

/// Encodes edited text back into the encoding of `original`.
///
/// A working-copy file edited through the UI must keep its own encoding, so a
/// GBK file stays GBK after a conflict is resolved instead of being rewritten as
/// UTF-8. Valid UTF-8 originals are always written as UTF-8. Legacy encodings
/// round-trip only when they can represent every character; otherwise the text
/// is written as UTF-8 so the content is preserved rather than mangled into
/// numeric character references.
pub fn encode_like(original: &[u8], text: &str) -> Vec<u8> {
    if std::str::from_utf8(original).is_ok() {
        return text.as_bytes().to_vec();
    }
    let encoding = detect_encoding(original);
    if encoding == UTF_8 {
        return text.as_bytes().to_vec();
    }
    let (encoded, _, had_errors) = encoding.encode(text);
    if had_errors {
        text.as_bytes().to_vec()
    } else {
        encoded.into_owned()
    }
}

fn detect_encoding(bytes: &[u8]) -> &'static Encoding {
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    let encoding = detector.guess(None, true);
    // The input is already known to be invalid UTF-8, so a UTF-8 guess is a
    // detector tie; GB18030 keeps Chinese legacy text readable.
    if encoding == UTF_8 {
        return GB18030;
    }
    // Short Chinese samples are often guessed as a single-byte encoding (the
    // Cyrillic model in particular), so override that guess when the bytes
    // actually look like GBK double-byte pairs. Western legacy text, whose high
    // bytes are mostly isolated, keeps its detected encoding.
    if encoding.is_single_byte() && looks_like_gbk(bytes) {
        return GB18030;
    }
    encoding
}

/// Returns true when most non-ASCII bytes start a valid GBK lead/trail pair.
fn looks_like_gbk(bytes: &[u8]) -> bool {
    let mut high = 0usize;
    let mut paired = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte < 0x80 {
            index += 1;
            continue;
        }
        high += 1;
        if byte >= 0x81
            && byte <= 0xFE
            && bytes
                .get(index + 1)
                .is_some_and(|next| (0x40..=0xFE).contains(next) && *next != 0x7F)
        {
            paired += 1;
            index += 2;
            continue;
        }
        index += 1;
    }
    high > 0 && paired * 2 >= high
}

fn decode_lines(bytes: &[u8], encoding: &'static Encoding) -> String {
    let mut text = String::with_capacity(bytes.len());
    // `\n` cannot appear inside a GBK/Big5/Shift_JIS multi-byte sequence, so
    // splitting on it never cuts a character in half.
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        match std::str::from_utf8(line) {
            Ok(line) => text.push_str(line),
            Err(_) => {
                let (decoded, _, _) = encoding.decode(line);
                text.push_str(&decoded);
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_valid_utf8_untouched() {
        let text = "Index: 中文.txt\n+新增\n-删除\n";
        assert_eq!(decode_output(text.as_bytes()), text);
    }

    #[test]
    fn decodes_gbk_content_with_utf8_headers() {
        // GBK for "中文内容" is D6 D0 CE C4 C4 DA C8 DD.
        let mut bytes = "Index: 中文.txt\n+".as_bytes().to_vec();
        bytes.extend_from_slice(&[0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD]);
        bytes.extend_from_slice(b"\n");
        let decoded = decode_output(&bytes);
        assert_eq!(decoded, "Index: 中文.txt\n+中文内容\n");
    }

    #[test]
    fn decodes_ascii_without_changes() {
        assert_eq!(decode_output(b"plain\n"), "plain\n");
        assert_eq!(decode_output(b""), "");
    }

    #[test]
    fn detects_legacy_cjk_text_samples() {
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD, b'\n'];
        assert!(is_legacy_cjk_text(&gbk));
        // A sample cut in the middle of the last character still counts.
        assert!(is_legacy_cjk_text(&gbk[..gbk.len() - 2]));
        assert!(!is_legacy_cjk_text(b"plain ascii\n"));
        assert!(!is_legacy_cjk_text("正文\n".as_bytes()));
        assert!(!is_legacy_cjk_text(&[0xff, 0xfe]));
    }

    #[test]
    fn distinguishes_text_samples_from_binary() {
        assert!(is_text_sample("正文\nhello\tworld\r\n".as_bytes()));
        assert!(is_text_sample(b""));
        assert!(is_text_sample(&[0xD6, 0xD0, 0xCE, 0xC4]));
        assert!(!is_text_sample(b"binary\0data"));
        assert!(!is_text_sample(&[0xff, 0xfe]));
        let split_utf8 = format!("{}汉", "a".repeat(8191));
        assert!(is_text_sample(&split_utf8.as_bytes()[..8192]));
    }

    #[test]
    fn rejects_binary_decoded_output() {
        assert!(is_displayable_text("Index: a.txt\n+中文内容\n"));
        assert!(!is_displayable_text("Index: a.txt\n+\u{FFFD}\n"));
        assert!(!is_displayable_text("Index: a.txt\n+\u{0}\n"));
    }

    #[test]
    fn keeps_western_legacy_text_on_its_own_encoding() {
        // Windows-1252 for "cafe\u{e9}" is 63 61 66 65 E9; the high byte is
        // isolated, so it must not be mistaken for GBK.
        let decoded = decode_output(b"caf\xE9\n");
        assert_eq!(decoded, "caf\u{e9}\n");
    }

    #[test]
    fn encodes_edits_back_to_the_original_encoding() {
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4, b'\n'];
        let edited = encode_like(&gbk, "新增中文\n");
        assert_eq!(
            edited,
            vec![0xD0, 0xC2, 0xD4, 0xF6, 0xD6, 0xD0, 0xCE, 0xC4, b'\n']
        );
        assert!(std::str::from_utf8(&edited).is_err());
        // UTF-8 files keep UTF-8 even when the text is Chinese.
        assert_eq!(
            encode_like("初稿\n".as_bytes(), "定稿\n"),
            "定稿\n".as_bytes().to_vec()
        );
    }

    #[test]
    fn stream_decoder_handles_split_chunks_and_mixed_encodings() {
        let mut decoder = StreamDecoder::new();
        let mut lines = Vec::new();
        let mut on_line = |line: &str| {
            lines.push(line.to_string());
            LineAction::Continue
        };
        // A UTF-8 header first, then a GBK line cut across two chunks.
        assert_eq!(
            decoder.feed(b"Index: a\n\xD6\xD0", 1 << 20, &mut on_line),
            FeedResult::Done
        );
        assert_eq!(
            decoder.feed(b"\xCE\xC4\nfinal", 1 << 20, &mut on_line),
            FeedResult::Done
        );
        assert_eq!(decoder.finish(1 << 20, &mut on_line), FeedResult::Done);
        assert_eq!(decoder.text(), "Index: a\n中文\nfinal");
        // "Index: a\n" is 9 bytes, "中文\n" is 7.
        assert_eq!(decoder.offsets(), &[0, 9, 16]);
        assert_eq!(lines, ["Index: a\n", "中文\n", "final"]);
        let (text, offsets) = decoder.into_parts();
        assert_eq!(text.lines().count(), offsets.len());
    }

    #[test]
    fn stream_decoder_stops_on_callback_and_discards_on_limit() {
        let mut decoder = StreamDecoder::new();
        let mut on_line = |line: &str| {
            if line.contains("MARK") {
                LineAction::Stop
            } else {
                LineAction::Continue
            }
        };
        assert_eq!(
            decoder.feed(b"a\nMARK\nb\n", 1 << 20, &mut on_line),
            FeedResult::Stopped
        );
        // The offending line is kept so a binary-marker placeholder stays visible.
        assert_eq!(decoder.text(), "a\nMARK\n");

        let mut unlimited = |_: &str| LineAction::Continue;
        let mut decoder = StreamDecoder::new();
        let chunk = "a\n".repeat(100);
        assert_eq!(
            decoder.feed(chunk.as_bytes(), 32, &mut unlimited),
            FeedResult::TooLarge
        );
        assert!(decoder.is_empty());
        assert!(decoder.offsets().is_empty());
    }

    #[test]
    fn stream_decoder_matches_whole_buffer_results() {
        let gbk: &[u8] = &[0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD, b'\n'];
        let inputs: [&[u8]; 3] = [
            "Index: 中文.txt\n+新增\n-删除\n".as_bytes(),
            gbk,
            b"plain\r\nlines",
        ];
        for input in inputs {
            let expected = decode_output(input);
            let mut decoder = StreamDecoder::new();
            let mut noop = |_: &str| LineAction::Continue;
            let mut offset = 0usize;
            // Feed in tiny chunks to exercise the line splitter.
            while offset < input.len() {
                let end = (offset + 3).min(input.len());
                assert_eq!(
                    decoder.feed(&input[offset..end], 1 << 20, &mut noop),
                    FeedResult::Done
                );
                offset = end;
            }
            assert_eq!(decoder.finish(1 << 20, &mut noop), FeedResult::Done);
            assert_eq!(decoder.text(), expected);
            assert_eq!(
                crate::diff_document::line_offsets(&expected),
                decoder.offsets()
            );
        }
    }
}
