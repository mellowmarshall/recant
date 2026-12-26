//! Source spans and positions. A [`Span`] is a range of byte offsets into the
//! source; [`Lines`] is the one place a line and column are derived from an
//! offset, for the human and JSON renderings of diagnostics.

use std::fmt;

/// The bytes `start..end` of the source (`start == end` is a point, as the
/// end of the input is).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    /// The first byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
}

impl Span {
    /// The span `start..end`.
    pub const fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    /// The empty span at `at`.
    pub const fn point(at: usize) -> Self {
        Span { start: at, end: at }
    }

    /// The span from the start of `self` to the end of `other`.
    pub const fn to(self, other: Span) -> Self {
        Span {
            start: self.start,
            end: other.end,
        }
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// A line and column: both count from 1, and columns count characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    /// The line.
    pub line: u32,
    /// The column.
    pub col: u32,
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// The line starts of a source. A line ends at a line feed, at a carriage
/// return and line feed, or at a lone carriage return.
#[derive(Clone, Debug)]
pub struct Lines<'a> {
    src: &'a str,
    /// The byte offset of the first character of each line.
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    /// Index the lines of `src`.
    pub fn new(src: &'a str) -> Self {
        let bytes = src.as_bytes();
        let mut starts = vec![0];
        for (k, &b) in bytes.iter().enumerate() {
            let breaks = b == b'\n' || (b == b'\r' && bytes.get(k + 1) != Some(&b'\n'));
            if breaks {
                starts.push(k + 1);
            }
        }
        Lines { src, starts }
    }

    /// The line and column of byte offset `at` (clamped to the source, and
    /// down to the start of the character it falls in).
    pub fn pos(&self, at: usize) -> Pos {
        let mut at = at.min(self.src.len());
        while !self.src.is_char_boundary(at) {
            at -= 1;
        }
        let line = self.starts.partition_point(|&s| s <= at).max(1);
        let start = self.starts[line - 1];
        let slice = &self.src[start..at];
        let col = if slice.is_ascii() {
            slice.len() + 1
        } else {
            slice.chars().count() + 1
        };
        Pos {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            col: u32::try_from(col).unwrap_or(u32::MAX),
        }
    }

    /// The text of `span` (empty if it is not a span of this source).
    pub fn text(&self, span: Span) -> &'a str {
        self.src.get(span.start..span.end).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ref_pos(src: &str, at: usize) -> Pos {
        let mut at = at.min(src.len());
        while !src.is_char_boundary(at) {
            at -= 1;
        }
        let mut line = 1u32;
        let mut col = 1u32;
        let bytes = src.as_bytes();
        let mut i = 0;
        while i < at {
            if bytes[i] == b'\n' || (bytes[i] == b'\r' && bytes.get(i + 1) != Some(&b'\n')) {
                line += 1;
                col = 1;
                i += 1;
            } else {
                let ch = src[i..].chars().next().unwrap();
                col += 1;
                i += ch.len_utf8();
            }
        }
        Pos { line, col }
    }

    #[test]
    fn lines_pos_matches_char_count_for_ascii_utf8_and_line_endings() {
        for src in [
            "",
            "abc\ndef\r\nghi\rjkl",
            "aé€😀z\nplain\r\nαβγ\rxy",
            "ascii-only-first-line\nsecond-line",
        ] {
            let lines = Lines::new(src);
            for at in 0..=src.len() + 3 {
                assert_eq!(lines.pos(at), ref_pos(src, at), "src={src:?} at={at}");
            }
        }
        let lines = Lines::new("aé€😀z\nplain");
        assert_eq!(lines.pos(0), Pos { line: 1, col: 1 });
        assert_eq!(lines.pos(2), Pos { line: 1, col: 2 });
        assert_eq!(lines.pos(3), Pos { line: 1, col: 3 });
        assert_eq!(lines.pos(8), Pos { line: 1, col: 4 });
        assert_eq!(lines.pos(10), Pos { line: 1, col: 5 });
        assert_eq!(lines.pos(15), Pos { line: 2, col: 4 });
    }
}
