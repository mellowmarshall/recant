use crate::json::{Json, number, object};
use recant_ast::span::Span;
use std::path::{Path, PathBuf};

pub(crate) struct Lines(Vec<Span>);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Position {
    pub(crate) line: usize,
    pub(crate) character: usize,
}

impl Position {
    pub(crate) fn read(value: &Json) -> Option<Self> {
        Some(Self {
            line: value.get("line")?.integer()?,
            character: value.get("character")?.integer()?,
        })
    }

    pub(crate) fn json(self) -> Json {
        object([
            ("line", number(self.line)),
            ("character", number(self.character)),
        ])
    }
}

pub(crate) fn point() -> Json {
    let zero = Position {
        line: 0,
        character: 0,
    };
    object([("start", zero.json()), ("end", zero.json())])
}

impl Lines {
    pub(crate) fn new(src: &str) -> Self {
        let mut lines = Vec::new();
        let mut bytes = src.bytes().enumerate().peekable();
        let mut start = 0;
        while let Some((index, byte)) = bytes.next() {
            if matches!(byte, b'\r' | b'\n') {
                lines.push(Span::new(start, index));
                start = index + 1;
                if byte == b'\r' && bytes.next_if(|(_, b)| *b == b'\n').is_some() {
                    start += 1;
                }
            }
        }
        lines.push(Span::new(start, src.len()));
        Self(lines)
    }

    pub(crate) fn offset(&self, src: &str, pos: Position) -> Option<usize> {
        let span = self.0.get(pos.line)?;
        let line = src.get(span.start..span.end)?;
        if line.is_ascii() {
            return Some(span.start + pos.character.min(line.len()));
        }
        let mut units = 0;
        for (offset, ch) in line.char_indices() {
            if units >= pos.character {
                return (units == pos.character).then_some(span.start + offset);
            }
            units += ch.len_utf16();
        }
        (units <= pos.character).then_some(span.end)
    }

    pub(crate) fn position(&self, src: &str, offset: usize) -> Position {
        let line = self.0.partition_point(|span| span.start <= offset) - 1;
        let span = self.0[line];
        let mut end = offset.min(span.end);
        while !src.is_char_boundary(end) {
            end -= 1;
        }
        let prefix = &src[span.start..end];
        let character = if prefix.is_ascii() {
            prefix.len()
        } else {
            prefix.encode_utf16().count()
        };
        Position { line, character }
    }

    pub(crate) fn range(&self, src: &str, span: Span) -> Json {
        object([
            ("start", self.position(src, span.start).json()),
            ("end", self.position(src, span.end).json()),
        ])
    }
}

pub(crate) fn file_path(uri: &str) -> Option<PathBuf> {
    let (scheme, uri) = uri.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let slash = uri.find('/')?;
    let authority = &uri[..slash];
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let mut input = uri[slash..].bytes();
    let mut decoded = Vec::new();
    while let Some(byte) = input.next() {
        let byte = match byte {
            b'%' => {
                let high = char::from(input.next()?).to_digit(16)?;
                let low = char::from(input.next()?).to_digit(16)?;
                (high * 16 + low) as u8
            }
            b'?' | b'#' => return None,
            other => other,
        };
        if byte == 0 {
            return None;
        }
        decoded.push(byte);
    }
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_vec(decoded))
    };
    #[cfg(not(unix))]
    let path = {
        let text = String::from_utf8(decoded).ok()?;
        #[cfg(windows)]
        let text = text.strip_prefix('/')?;
        PathBuf::from(text)
    };
    path.is_absolute().then_some(path)
}

pub(crate) fn file_uri(path: &Path) -> String {
    #[cfg(unix)]
    let text = path.as_os_str().as_encoded_bytes();
    #[cfg(not(unix))]
    let portable = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let portable = portable.strip_prefix("//?/").unwrap_or(&portable);
    #[cfg(not(unix))]
    let text = portable.as_bytes();
    let mut uri = String::from("file://");
    if !text.starts_with(b"/") {
        uri.push('/');
    }
    for &byte in text {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

impl Lines {
    pub(crate) fn spans(&self) -> impl Iterator<Item = Span> + '_ {
        self.0.iter().copied()
    }

    pub(crate) fn clamped_offset(&self, text: &str, value: &Json) -> usize {
        let position = Position {
            line: value.get("line").and_then(Json::integer).unwrap_or(0),
            character: value.get("character").and_then(Json::integer).unwrap_or(0),
        };
        self.clamp(text, position)
    }

    #[doc = "The byte offset of `pos`, clamped into the text: a line past the end gives the end of the text, a character inside a surrogate pair steps back one unit, and a character past the line end gives the line end."]
    pub(crate) fn clamp(&self, text: &str, pos: Position) -> usize {
        if let Some(offset) = self.offset(text, pos) {
            return offset;
        }
        let Some(span) = self.0.get(pos.line) else {
            return text.len();
        };
        self.offset(
            text,
            Position {
                line: pos.line,
                character: pos.character.saturating_sub(1),
            },
        )
        .unwrap_or(span.end)
    }
}
