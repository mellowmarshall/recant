//! Minimal Rust lexer utilities for `arch_rust`: comment/string/raw-string/char
//! literal skipping, `#[cfg(test)]` item skipping, single-pass `mod` / `crate::`
//! scanning, and non-blank/non-comment code-line counting.

use std::collections::BTreeSet;

/// Count non-blank, non-comment Rust code lines (handles raw strings, char
/// literals, quoted strings, and nested comments).
pub fn count_rust_code_lines(src: &str) -> usize {
    lex_rust(src, LexMode::CountOnly)
}

pub(crate) fn scan_entry_file(src: &str, mods: &mut BTreeSet<String>) -> usize {
    lex_rust(src, LexMode::Entry(mods, Vec::new()))
}

pub(crate) fn scan_rust_file(
    src: &str,
    mod_set: &BTreeSet<String>,
    deps: &mut BTreeSet<String>,
) -> usize {
    lex_rust(src, LexMode::Refs { mod_set, deps })
}

enum LexMode<'a> {
    CountOnly,
    Entry(&'a mut BTreeSet<String>, Vec<u8>),
    Refs {
        mod_set: &'a BTreeSet<String>,
        deps: &'a mut BTreeSet<String>,
    },
}

#[derive(Default)]
struct CfgTestState {
    brace_depth: usize,
    paren_depth: usize,
    bracket_depth: usize,
    saw_brace: bool,
}

impl CfgTestState {
    fn advance(&mut self, byte: u8) -> bool {
        match byte {
            b'(' => self.paren_depth += 1,
            b')' => self.paren_depth = self.paren_depth.saturating_sub(1),
            b'[' => self.bracket_depth += 1,
            b']' => self.bracket_depth = self.bracket_depth.saturating_sub(1),
            b'{' => {
                self.brace_depth += 1;
                self.saw_brace = true;
            }
            b'}' if self.saw_brace => {
                self.brace_depth -= 1;
                if self.brace_depth == 0 {
                    return true;
                }
            }
            b';' if !self.saw_brace && self.paren_depth == 0 && self.bracket_depth == 0 => {
                return true;
            }
            _ => {}
        }
        false
    }
}

enum ScanState {
    Normal,
    AfterCrate,
    InGroup { depth: usize, expect_head: bool },
    InCfgTest(CfgTestState),
}

fn lex_rust(src: &str, mut mode: LexMode<'_>) -> usize {
    let b = src.as_bytes();
    let n = b.len();
    let mut count = 0usize;
    let mut has_code = false;
    let mut depth = 0usize;
    let mut state = ScanState::Normal;
    let mut i = 0;

    while i < n {
        if b[i] == b'\n' {
            if has_code {
                count += 1;
            }
            has_code = false;
            if let LexMode::Entry(mods, line) = &mut mode
                && !matches!(state, ScanState::InCfgTest(_))
            {
                parse_mod_decl_line(line, mods);
                line.clear();
            }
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
            on_literal(&mut mode, &mut state, nls);
            i = end;
            continue;
        }
        if let Some(end) = skip_char_literal(b, i) {
            has_code = true;
            on_literal(&mut mode, &mut state, 0);
            i = end;
            continue;
        }
        if b[i] == b'"' {
            let (end, nls) = skip_quoted_string(b, i);
            count += nls;
            has_code = true;
            on_literal(&mut mode, &mut state, nls);
            i = end;
            continue;
        }

        if !b[i].is_ascii_whitespace() {
            has_code = true;
        }
        match &mut mode {
            LexMode::CountOnly => i += 1,
            LexMode::Entry(_, line) => {
                if let ScanState::InCfgTest(st) = &mut state {
                    if st.advance(b[i]) {
                        state = ScanState::Normal;
                    }
                    i += 1;
                } else if b[i] == b'#' && b[i..].starts_with(b"#[cfg(test)]") {
                    state = ScanState::InCfgTest(CfgTestState::default());
                    i += b"#[cfg(test)]".len();
                } else {
                    line.push(b[i]);
                    i += 1;
                }
            }
            LexMode::Refs { mod_set, deps } => {
                i = step_refs(src, b, i, &mut state, mod_set, deps);
            }
        }
    }

    if let LexMode::Entry(mods, line) = &mut mode {
        parse_mod_decl_line(line, mods);
    }
    count + usize::from(has_code)
}

fn on_literal(mode: &mut LexMode<'_>, state: &mut ScanState, nls: usize) {
    if let LexMode::Entry(mods, line) = mode
        && !matches!(state, ScanState::InCfgTest(_))
    {
        line.push(b' ');
        if nls > 0 {
            parse_mod_decl_line(line, mods);
            line.clear();
        }
    } else if matches!(state, ScanState::AfterCrate) {
        *state = ScanState::Normal;
    }
}

fn step_refs(
    src: &str,
    b: &[u8],
    mut i: usize,
    state: &mut ScanState,
    mod_set: &BTreeSet<String>,
    deps: &mut BTreeSet<String>,
) -> usize {
    let n = b.len();
    match state {
        ScanState::InCfgTest(st) => {
            if st.advance(b[i]) {
                *state = ScanState::Normal;
            }
            i + 1
        }
        ScanState::AfterCrate => {
            if b[i].is_ascii_whitespace() {
                i + 1
            } else if b[i] == b'{' {
                *state = ScanState::InGroup {
                    depth: 1,
                    expect_head: true,
                };
                i + 1
            } else if is_ident_byte(b[i]) {
                let start = i;
                while i < n && is_ident_byte(b[i]) {
                    i += 1;
                }
                let ident = &src[start..i];
                if !deps.contains(ident) && mod_set.contains(ident) {
                    deps.insert(ident.to_string());
                }
                *state = ScanState::Normal;
                i
            } else {
                *state = ScanState::Normal;
                i
            }
        }
        ScanState::InGroup { depth, expect_head } => match b[i] {
            b'{' => {
                *depth += 1;
                *expect_head = false;
                i + 1
            }
            b'}' => {
                *depth -= 1;
                if *depth == 0 {
                    *state = ScanState::Normal;
                }
                i + 1
            }
            b',' if *depth == 1 => {
                *expect_head = true;
                i + 1
            }
            c if c.is_ascii_whitespace() => i + 1,
            _ if *depth == 1 && *expect_head && (b[i].is_ascii_alphabetic() || b[i] == b'_') => {
                let start = i;
                while i < n && is_ident_byte(b[i]) {
                    i += 1;
                }
                let ident = &src[start..i];
                if ident != "self" && !deps.contains(ident) && mod_set.contains(ident) {
                    deps.insert(ident.to_string());
                }
                *expect_head = false;
                i
            }
            _ => {
                if *depth == 1 {
                    *expect_head = false;
                }
                i + 1
            }
        },
        ScanState::Normal => {
            if b[i] == b'#' && b[i..].starts_with(b"#[cfg(test)]") {
                *state = ScanState::InCfgTest(CfgTestState::default());
                i + b"#[cfg(test)]".len()
            } else if b[i] == b'c'
                && b[i..].starts_with(b"crate::")
                && (i == 0 || !is_ident_byte(b[i - 1]))
            {
                *state = ScanState::AfterCrate;
                i + b"crate::".len()
            } else {
                i + 1
            }
        }
    }
}

fn parse_mod_decl_line(line: &[u8], out: &mut BTreeSet<String>) {
    let mut t = line.trim_ascii();
    while let Some(after_attr) = t.strip_prefix(b"#[") {
        let Some(end) = after_attr.iter().position(|&c| c == b']') else {
            break;
        };
        t = after_attr[end + 1..].trim_ascii_start();
    }
    let rest = if let Some(r) = t.strip_prefix(b"pub(") {
        let Some(end) = r.iter().position(|&c| c == b')') else {
            return;
        };
        r[end + 1..].trim_ascii_start()
    } else if let Some(r) = t.strip_prefix(b"pub ") {
        r.trim_ascii_start()
    } else {
        t
    };
    if let Some(after) = rest.strip_prefix(b"mod ") {
        let after = after.trim_ascii_start();
        let ident_len = after.iter().take_while(|&&c| is_ident_byte(c)).count();
        let tail = after[ident_len..].trim_ascii_start();
        if ident_len > 0
            && tail.starts_with(b";")
            && let Ok(ident) = std::str::from_utf8(&after[..ident_len])
        {
            out.insert(ident.to_string());
        }
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_raw_string(b: &[u8], i: usize) -> Option<(usize, usize)> {
    if i > 0 && is_ident_byte(b[i - 1]) {
        return None;
    }
    let mut j = i;
    if j < b.len() && matches!(b[j], b'b' | b'c') {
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{count_rust_code_lines, scan_entry_file, scan_rust_file};

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().copied().map(String::from).collect()
    }

    #[test]
    fn raw_c_strings_do_not_leak_comments_or_crate_refs() {
        let src = concat!(
            "let a = cr#\"crate::ghost\n",
            "// still inside raw c string\n",
            "\"#;\n",
            "use crate::real;\n",
        );
        let mods = set(&["ghost", "real"]);
        let mut deps = BTreeSet::new();
        let loc = scan_rust_file(src, &mods, &mut deps);
        assert_eq!(loc, 4);
        assert_eq!(count_rust_code_lines(src), 4);
        assert_eq!(deps, set(&["real"]));
    }

    #[test]
    fn fused_scan_extracts_grouped_refs_and_skips_cfg_test_deps() {
        let src = concat!(
            "use crate::{\n",
            "    /* comment */\n",
            "    alpha::Foo,\n",
            "    self,\n",
            "    beta::{Bar, Baz},\n",
            "};\n",
            "#[cfg(test)]\n",
            "mod tests {\n",
            "    use crate::gamma;\n",
            "}\n",
        );
        let mods = set(&["alpha", "beta", "gamma"]);
        let mut deps = BTreeSet::new();
        let loc = scan_rust_file(src, &mods, &mut deps);
        assert_eq!(loc, count_rust_code_lines(src));
        assert_eq!(loc, 9);
        assert_eq!(deps, set(&["alpha", "beta"]));
    }

    #[test]
    fn scan_entry_file_parses_mod_decls_and_skips_cfg_test() {
        let src = concat!(
            "pub mod a;\n",
            "#[allow(dead_code)] pub(crate) mod b;\n",
            "mod inline {}\n",
            "#[cfg(test)]\n",
            "mod hidden;\n",
        );
        let mut mods = BTreeSet::new();
        let loc = scan_entry_file(src, &mut mods);
        assert_eq!(loc, count_rust_code_lines(src));
        assert_eq!(loc, 5);
        assert_eq!(mods, set(&["a", "b"]));
    }
}
