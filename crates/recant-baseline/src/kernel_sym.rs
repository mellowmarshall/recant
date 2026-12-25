//! RFC 2603 v0 and legacy Rust symbol matching for [`crate::kernel`].

use crate::elf::FuncSym;

fn parse_v0_base62(bytes: &[u8], pos: &mut usize) -> Option<usize> {
    if bytes.get(*pos) == Some(&b'_') {
        *pos += 1;
        return Some(0);
    }
    let start = *pos;
    let mut acc = 0usize;
    while let Some(&b) = bytes.get(*pos) {
        if b == b'_' {
            if *pos == start {
                return None;
            }
            *pos += 1;
            return acc.checked_add(1);
        }
        let d = match b {
            b'0'..=b'9' => (b - b'0') as usize,
            b'a'..=b'z' => (b - b'a' + 10) as usize,
            b'A'..=b'Z' => (b - b'A' + 36) as usize,
            _ => return None,
        };
        acc = acc.checked_mul(62)?.checked_add(d)?;
        *pos += 1;
    }
    None
}

fn skip_v0_disambiguator(bytes: &[u8], pos: &mut usize) -> Option<()> {
    if bytes.get(*pos) == Some(&b's') {
        *pos += 1;
        parse_v0_base62(bytes, pos)?;
    }
    Some(())
}

fn parse_v0_ident<'a>(s: &'a str, pos: &mut usize) -> Option<&'a str> {
    let bytes = s.as_bytes();
    skip_v0_disambiguator(bytes, pos)?;
    if bytes.get(*pos) == Some(&b'u') {
        return None;
    }
    let first = *bytes.get(*pos)?;
    let len = if first == b'0' {
        *pos += 1;
        0usize
    } else if first.is_ascii_digit() {
        let mut n = 0usize;
        while let Some(&b) = bytes.get(*pos) {
            if !b.is_ascii_digit() {
                break;
            }
            n = n.checked_mul(10)?.checked_add((b - b'0') as usize)?;
            *pos += 1;
        }
        n
    } else {
        return None;
    };
    if bytes.get(*pos) == Some(&b'_') {
        *pos += 1;
    }
    let end = pos.checked_add(len)?;
    let ident = s.get(*pos..end)?;
    *pos = end;
    Some(ident)
}

fn parse_v0_path<'a>(
    s: &'a str,
    pos: &mut usize,
    depth: u8,
    saw_impl: &mut bool,
) -> Option<Vec<&'a str>> {
    if depth > 32 {
        return None;
    }
    let bytes = s.as_bytes();
    match *bytes.get(*pos)? {
        b'C' => {
            *pos += 1;
            let id = parse_v0_ident(s, pos)?;
            Some(vec![id])
        }
        b'M' => {
            *pos += 1;
            *saw_impl = true;
            skip_v0_disambiguator(bytes, pos)?;
            let mut dummy = false;
            let _impl_ns = parse_v0_path(s, pos, depth + 1, &mut dummy)?;
            parse_v0_path(s, pos, depth + 1, saw_impl)
        }
        b'N' => {
            *pos += 1;
            let ns = *bytes.get(*pos)?;
            if !matches!(ns, b't' | b'v') {
                return None;
            }
            *pos += 1;
            let mut segs = parse_v0_path(s, pos, depth + 1, saw_impl)?;
            let id = parse_v0_ident(s, pos)?;
            segs.push(id);
            Some(segs)
        }
        b'B' => {
            let ref_pos = *pos;
            *pos += 1;
            let target = parse_v0_base62(bytes, pos)?;
            if target >= ref_pos {
                return None;
            }
            let mut tpos = target;
            parse_v0_path(s, &mut tpos, depth + 1, saw_impl)
        }
        _ => None,
    }
}

fn parse_legacy_segments(sym: &str) -> Option<Vec<&str>> {
    let mut rest = sym.strip_prefix("_ZN")?;
    let mut segs = Vec::new();
    while !rest.is_empty() && !rest.starts_with('E') {
        let digit_end = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digit_end == 0 {
            return None;
        }
        let len: usize = rest[..digit_end].parse().ok()?;
        let body = rest.get(digit_end..digit_end.checked_add(len)?)?;
        segs.push(body);
        rest = &rest[digit_end + len..];
    }
    if rest != "E" {
        return None;
    }
    let hash = segs.pop()?;
    let hex = hash.strip_prefix('h')?;
    if hex.len() != 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(segs)
}

/// Strictly match a mangled Rust inherent method symbol (RFC 2603 v0 `_RNvM...`
/// or legacy `_ZN...17h<16hex>E`) whose exact full path equals `name` with no
/// skipped or extra intervening module segments.
pub(crate) fn matches_method_sym(sym: &str, name: &str) -> bool {
    let want: Vec<&str> = name.split("::").collect();
    if want.len() < 3 || want.iter().any(|s| s.is_empty()) {
        return false;
    }
    if let Some(body) = sym.strip_prefix("_R") {
        let mut pos = 0usize;
        let mut saw_impl = false;
        let Some(segs) = parse_v0_path(body, &mut pos, 0, &mut saw_impl) else {
            return false;
        };
        saw_impl && pos == body.len() && segs == want
    } else if sym.starts_with("_ZN") {
        parse_legacy_segments(sym).is_some_and(|segs| segs == want)
    } else {
        false
    }
}

/// Whether LLVM/ELF symbol `sym` strictly matches Rust target path `path`
/// under either external-rlib linking (`is_extern == true`) or local `#[path]`
/// inclusion (`<harness_crate>::<path>`).
pub(crate) fn symbol_matches_target(
    sym: &str,
    path: &str,
    is_extern: bool,
    harness_crate: &str,
) -> bool {
    if sym == path || recant_lift::parse::names(sym, path) || matches_method_sym(sym, path) {
        return true;
    }
    if is_extern {
        return false;
    }
    let harness_path = format!("{harness_crate}::{path}");
    recant_lift::parse::names(sym, &harness_path) || matches_method_sym(sym, &harness_path)
}

/// The one function symbol of Rust path `path` in the harness (or external crate).
pub(crate) fn code_of(
    funcs: &[FuncSym],
    path: &str,
    is_extern: bool,
    harness_crate: &str,
) -> Result<FuncSym, String> {
    let name = if is_extern {
        path.to_string()
    } else {
        format!("{harness_crate}::{path}")
    };
    let found: Vec<&FuncSym> = funcs
        .iter()
        .filter(|f| recant_lift::parse::names(&f.name, &name) || matches_method_sym(&f.name, &name))
        .collect();
    match found.as_slice() {
        [one] if one.size > 0 => Ok((*one).clone()),
        [] | [_] => Err(format!("no code for `{path}` in the RV32 build")),
        _ => Err(format!(
            "{} codes for `{path}` in the RV32 build",
            found.len()
        )),
    }
}

/// Diverging core panic callees whose execution traps via `#[panic_handler]`
/// (`ebreak`) without writing `DONE`. An untaken cold panic branch cannot hide
/// executed instructions outside `[lo, hi)` on a completed run.
pub(crate) fn is_panic_callee(sym: &str) -> bool {
    if let Some(rest) = sym.strip_prefix("_ZN4core") {
        return rest.starts_with("9panicking")
            || (rest.starts_with("5slice5index") && rest.contains("fail"));
    }
    let Some(mut rest) = sym.strip_prefix("_RNv") else {
        return false;
    };
    while let Some(r) = rest.strip_prefix("Nt") {
        rest = r;
    }
    let Some(rest) = rest.strip_prefix('C') else {
        return false;
    };
    let rest = rest
        .strip_prefix('s')
        .and_then(|r| r.split_once('_'))
        .map_or(rest, |(_, r)| r);
    let Some(rest) = rest.strip_prefix("4core") else {
        return false;
    };
    rest.starts_with("9panicking") || (rest.starts_with("5slice5index") && rest.contains("fail"))
}
