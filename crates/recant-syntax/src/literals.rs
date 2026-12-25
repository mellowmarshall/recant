pub(crate) fn quoted_extent(bytes: &[u8], start: usize) -> Option<(usize, bool)> {
    let (quote, content) = match bytes.get(start..)? {
        [b'\'', ..] => (b'\'', start + 1),
        [b'b', b'"', ..] => (b'"', start + 2),
        _ => return None,
    };
    let mut escaped = false;
    for (offset, &byte) in bytes[content..].iter().enumerate() {
        if matches!(byte, b'\n' | b'\r') {
            return Some((content + offset, quote == b'"'));
        }
        if byte == quote && !escaped {
            return Some((content + offset + 1, quote == b'"'));
        }
        escaped = byte == b'\\' && !escaped;
    }
    Some((bytes.len(), quote == b'"'))
}

#[doc = "The bytes a `b\"...\"` byte-string literal spells, or `None` when it is unterminated or holds an invalid escape."]
pub fn decode_byte_string(text: &str) -> Option<Vec<u8>> {
    decode(text, true)
}

pub(crate) fn decode(text: &str, byte_string: bool) -> Option<Vec<u8>> {
    let quote = if byte_string { b'"' } else { b'\'' };
    let prefix = if byte_string { "b\"" } else { "'" };
    let body = text.strip_prefix(prefix)?.strip_suffix(char::from(quote))?;
    let mut bytes = Vec::with_capacity(body.len());
    let mut chars = body.bytes();
    while let Some(byte) = chars.next() {
        let value = match byte {
            b'\\' => match chars.next()? {
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'0' => 0,
                b'\\' => b'\\',
                q if q == quote => q,
                b'x' => {
                    let hi = char::from(chars.next()?).to_digit(16)?;
                    let lo = char::from(chars.next()?).to_digit(16)?;
                    (16 * hi + lo) as u8
                }
                _ => return None,
            },
            b if b.is_ascii() && b != quote && !matches!(b, b'\r' | b'\n') => b,
            _ => return None,
        };
        bytes.push(value);
    }
    (byte_string || bytes.len() == 1).then_some(bytes)
}
