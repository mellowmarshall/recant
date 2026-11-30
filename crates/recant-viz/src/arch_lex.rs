//! Minimal Rust lexer utilities for `arch_rust`: comment/string/raw-string/char
//! literal skipping, `#[cfg(test)]` item stripping, and non-blank/non-comment
//! code-line counting.

/// Count non-blank, non-comment Rust code lines (handles raw strings, char
/// literals, quoted strings, and nested comments).
pub fn count_rust_code_lines(src: &str) -> usize {
    let b = src.as_bytes();
    let n = b.len();
    let mut count = 0usize;
    let mut has_code = false;
    let mut depth = 0usize;
    let mut i = 0;
    while i < n {
        if b[i] == b'\n' {
            if has_code {
                count += 1;
            }
            has_code = false;
            i += 1;
            continue;
        }
        if depth > 0 {
            if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
                depth += 1;
                i += 2;
            } else if i + 1 < n && b[i] == b'*' && b[i + 1] == b'/' {
                depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'/' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
            depth = 1;
            i += 2;
            continue;
        }
        if let Some((end, nls)) = skip_raw_string(b, i) {
            count += nls;
            has_code = true;
            i = end;
            continue;
        }
        if let Some(end) = skip_char_literal(b, i) {
            has_code = true;
            i = end;
            continue;
        }
        if b[i] == b'"' {
            let (end, nls) = skip_quoted_string(b, i);
            count += nls;
            has_code = true;
            i = end;
            continue;
        }
        if !b[i].is_ascii_whitespace() {
            has_code = true;
        }
        i += 1;
    }
    count + usize::from(has_code)
}

/// Strip comments, string/raw-string/char literals, and `#[cfg(test)]` items
/// so module and `crate::` scanning ignores comments, literals, and tests.
pub(crate) fn strip_rust_noise(src: &str) -> String {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;
    let mut depth = 0usize;
    while i < n {
        if depth > 0 {
            if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
                depth += 1;
                i += 2;
            } else if i + 1 < n && b[i] == b'*' && b[i + 1] == b'/' {
                depth -= 1;
                i += 2;
            } else {
                if b[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'/' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
            depth = 1;
            i += 2;
            continue;
        }
        if let Some((end, nls)) = skip_raw_string(b, i) {
            out.push(' ');
            for _ in 0..nls {
                out.push('\n');
            }
            i = end;
            continue;
        }
        if let Some(end) = skip_char_literal(b, i) {
            out.push(' ');
            i = end;
            continue;
        }
        if b[i] == b'"' {
            let (end, nls) = skip_quoted_string(b, i);
            out.push(' ');
            for _ in 0..nls {
                out.push('\n');
            }
            i = end;
            continue;
        }
        if src[i..].starts_with("#[cfg(test)]") {
            i = skip_cfg_test_item(b, i + "#[cfg(test)]".len());
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_raw_string(b: &[u8], i: usize) -> Option<(usize, usize)> {
    if i > 0 && is_ident_byte(b[i - 1]) {
        return None;
    }
    let mut j = i;
    if j < b.len() && b[j] == b'b' {
        j += 1;
    }
    if j >= b.len() || b[j] != b'r' {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while j < b.len() && b[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= b.len() || b[j] != b'"' {
        return None;
    }
    j += 1;
    let mut newlines = 0usize;
    while j < b.len() {
        if b[j] == b'\n' {
            newlines += 1;
            j += 1;
            continue;
        }
        if b[j] == b'"' {
            let mut k = 0;
            while k < hashes && j + 1 + k < b.len() && b[j + 1 + k] == b'#' {
                k += 1;
            }
            if k == hashes {
                return Some((j + 1 + hashes, newlines));
            }
        }
        j += 1;
    }
    Some((b.len(), newlines))
}

fn skip_char_literal(b: &[u8], i: usize) -> Option<usize> {
    let prev_ident = i > 0 && is_ident_byte(b[i - 1]);
    let j = if b[i] == b'b' && !prev_ident && i + 1 < b.len() && b[i + 1] == b'\'' {
        i + 2
    } else if b[i] == b'\'' {
        i + 1
    } else {
        return None;
    };
    if j >= b.len() || b[j] == b'\n' {
        return None;
    }
    if b[j] == b'\\' {
        let mut k = j + 2;
        while k < b.len() && k <= j + 12 && b[k] != b'\n' {
            if b[k] == b'\'' {
                return Some(k + 1);
            }
            k += 1;
        }
        return None;
    }
    let ch_len = std::str::from_utf8(&b[j..])
        .ok()
        .and_then(|s| s.chars().next())
        .map(char::len_utf8)?;
    if j + ch_len < b.len() && b[j + ch_len] == b'\'' {
        Some(j + ch_len + 1)
    } else {
        None
    }
}

fn skip_quoted_string(b: &[u8], mut i: usize) -> (usize, usize) {
    let mut newlines = 0usize;
    i += 1;
    while i < b.len() {
        if b[i] == b'\\' {
            i = (i + 2).min(b.len());
        } else if b[i] == b'"' {
            return (i + 1, newlines);
        } else {
            if b[i] == b'\n' {
                newlines += 1;
            }
            i += 1;
        }
    }
    (b.len(), newlines)
}

fn skip_cfg_test_item(b: &[u8], mut i: usize) -> usize {
    let n = b.len();
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut saw_brace = false;
    let mut comment_depth = 0usize;
    while i < n {
        if comment_depth > 0 {
            if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
                comment_depth += 1;
                i += 2;
            } else if i + 1 < n && b[i] == b'*' && b[i + 1] == b'/' {
                comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'/' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < n && b[i] == b'/' && b[i + 1] == b'*' {
            comment_depth = 1;
            i += 2;
            continue;
        }
        if let Some((end, _)) = skip_raw_string(b, i) {
            i = end;
            continue;
        }
        if let Some(end) = skip_char_literal(b, i) {
            i = end;
            continue;
        }
        if b[i] == b'"' {
            i = skip_quoted_string(b, i).0;
            continue;
        }
        match b[i] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b'[' => bracket_depth += 1,
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'{' => {
                brace_depth += 1;
                saw_brace = true;
            }
            b'}' if saw_brace => {
                brace_depth -= 1;
                if brace_depth == 0 {
                    return i + 1;
                }
            }
            b';' if !saw_brace && paren_depth == 0 && bracket_depth == 0 => {
                return i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    n
}
