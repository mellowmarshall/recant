//! Token-slice debug-info metadata node checks (`#582`, `#594`), written
//! apart from `recant_lift::gate_meta_di`. Trusted code.

use crate::llvm_gate_define::numbered;
use crate::llvm_lex_line::Tok;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type MetaIndex<'a> = BTreeMap<&'a str, Vec<Tok<'a>>>;
pub(crate) type KvSet<'t, 'a> = (u32, Vec<(usize, &'t [Tok<'a>])>);

const SCOPE_HEADS: [&str; 3] = ["!DISubprogram", "!DILexicalBlock", "!DILexicalBlockFile"];
const TYPE_HEADS: [&str; 3] = ["!DIDerivedType", "!DICompositeType", "!DISubroutineType"];
const DWARF_ATES: [&str; 5] = [
    "DW_ATE_unsigned",
    "DW_ATE_signed",
    "DW_ATE_boolean",
    "DW_ATE_float",
    "DW_ATE_UTF",
];

fn touches(left: &str, right: &str) -> bool {
    left.as_ptr() as usize + left.len() == right.as_ptr() as usize
}

pub(crate) fn uint_le(s: &str, max: u64) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_digit())
        && (s == "0" || !s.starts_with('0'))
        && s.parse::<u64>().is_ok_and(|v| v <= max)
}

pub(crate) fn sint_bits(s: &str, bits: u32) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let bound = 1i128 << (bits - 1);
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && ((digits == "0" && s == "0") || !digits.starts_with('0'))
        && s.parse::<i128>().is_ok_and(|v| v >= -bound && v < bound)
}

/// Split `toks` at depth-0 `,` tokens, rejecting empty segments.
pub(crate) fn comma_parts<'t, 'a>(toks: &'t [Tok<'a>]) -> Option<Vec<&'t [Tok<'a>]>> {
    if toks.is_empty() {
        return None;
    }
    let (mut out, mut from, mut depth) = (Vec::new(), 0usize, 0i32);
    for (idx, &(cls, txt)) in toks.iter().enumerate() {
        if cls == b'p' {
            match txt {
                "(" | "{" | "[" | "<" => depth += 1,
                ")" | "}" | "]" | ">" => depth -= 1,
                "," if depth == 0 => {
                    if idx == from {
                        return None;
                    }
                    out.push(&toks[from..idx]);
                    from = idx + 1;
                }
                _ => {}
            }
            if depth < 0 {
                return None;
            }
        }
    }
    if depth != 0 || from == toks.len() {
        return None;
    }
    out.push(&toks[from..]);
    Some(out)
}

/// Extract inner `(...)` token slice of `[distinct ]!Head(...)`.
pub(crate) fn outer_di<'t, 'a>(
    toks: &'t [Tok<'a>],
    must_distinct: bool,
    heads: &[&str],
) -> Option<&'t [Tok<'a>]> {
    let rest = match toks.first() {
        Some(&(b'w', "distinct")) => &toks[1..],
        _ if must_distinct => return None,
        _ => toks,
    };
    let [(b'!', head), (b'p', "("), body @ .., (b'p', ")")] = rest else {
        return None;
    };
    if !heads.contains(head) || body.is_empty() {
        return None;
    }
    let mut depth = 0i32;
    for &(cls, txt) in body {
        if cls == b'p' {
            match txt {
                "(" => depth += 1,
                ")" => {
                    depth -= 1;
                    if depth < 0 {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    (depth == 0).then_some(body)
}

fn kv_list<'t, 'a>(body: &'t [Tok<'a>], order: &[&str]) -> Option<Vec<(&'a str, &'t [Tok<'a>])>> {
    let parts = comma_parts(body)?;
    let (mut out, mut last_idx) = (Vec::with_capacity(parts.len()), None);
    for seg in parts {
        let [(b'w', key), (b'p', colon), val @ ..] = seg else {
            return None;
        };
        if *colon != ":" || !touches(key, colon) || val.is_empty() {
            return None;
        }
        let key = *key;
        let pos = order.iter().position(|k| *k == key)?;
        if last_idx.is_some_and(|p| pos <= p) {
            return None;
        }
        last_idx = Some(pos);
        out.push((key, val));
    }
    Some(out)
}

/// Unordered non-duplicate `key: val` field parser returning `(seen_mask, pairs)`.
pub(crate) fn kv_set<'t, 'a>(body: &'t [Tok<'a>], keys: &[&str]) -> Option<KvSet<'t, 'a>> {
    let parts = comma_parts(body)?;
    let (mut out, mut seen) = (Vec::with_capacity(parts.len()), 0u32);
    for seg in parts {
        let [(b'w', key), (b'p', colon), val @ ..] = seg else {
            return None;
        };
        if *colon != ":" || !touches(key, colon) || val.is_empty() {
            return None;
        }
        let idx = keys.iter().position(|k| *k == *key)?;
        let bit = 1u32 << idx;
        if (seen & bit) != 0 {
            return None;
        }
        seen |= bit;
        out.push((idx, val));
    }
    Some((seen, out))
}

pub(crate) fn check_basic_type(toks: &[Tok<'_>], allow_distinct: bool) -> bool {
    if !allow_distinct && matches!(toks.first(), Some(&(b'w', "distinct"))) {
        return false;
    }
    let Some(body) = outer_di(toks, false, &["!DIBasicType"]) else {
        return false;
    };
    let Some(kvs) = kv_list(body, &["name", "size", "encoding"]) else {
        return false;
    };
    let mut mask = 0u8;
    for (k, v) in kvs {
        let ok = match (k, v) {
            ("name", [(b'"', _)]) => {
                mask |= 1;
                true
            }
            ("size", [(b'0', n)]) => uint_le(n, u64::MAX),
            ("encoding", [(b'w', e)]) if DWARF_ATES.contains(e) => {
                mask |= 2;
                true
            }
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    mask == 0b11
}

pub(crate) fn check_local_var(toks: &[Tok<'_>], index: &MetaIndex<'_>) -> bool {
    let Some(body) = outer_di(toks, false, &["!DILocalVariable"]) else {
        return false;
    };
    let Some(kvs) = kv_list(
        body,
        &["name", "arg", "scope", "file", "line", "type", "align"],
    ) else {
        return false;
    };
    let mut mask = 0u8;
    for (k, v) in kvs {
        let ok = match (k, v) {
            ("name", [(b'"', _)]) => true,
            ("arg", [(b'0', n)]) => uint_le(n, u64::from(u16::MAX)),
            ("scope", [(b'!', m)]) if numbered(m) => {
                mask |= 1;
                index
                    .get(m)
                    .is_some_and(|r| outer_di(r, false, &SCOPE_HEADS).is_some())
            }
            ("file", [(b'!', m)]) if numbered(m) => {
                mask |= 2;
                index
                    .get(m)
                    .is_some_and(|r| outer_di(r, false, &["!DIFile"]).is_some())
            }
            ("line", [(b'0', n)]) => {
                mask |= 4;
                uint_le(n, u64::from(u32::MAX))
            }
            ("type", [(b'!', m)]) if numbered(m) => {
                mask |= 8;
                index.get(m).is_some_and(|r| {
                    check_basic_type(r, true) || outer_di(r, false, &TYPE_HEADS).is_some()
                })
            }
            ("type", inline) => {
                mask |= 8;
                check_basic_type(inline, false)
            }
            ("align", [(b'0', n)]) => uint_le(n, u64::from(u32::MAX)),
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    mask == 0b1111
}

pub(crate) fn check_location<'a>(
    start: &'a str,
    index: &MetaIndex<'a>,
    ok_locs: &mut BTreeSet<&'a str>,
) -> bool {
    if ok_locs.contains(start) {
        return true;
    }
    let mut trail = BTreeSet::new();
    let mut id = start;
    loop {
        if ok_locs.contains(id) {
            ok_locs.extend(trail);
            return true;
        }
        if !trail.insert(id) {
            return false;
        }
        let Some(toks) = index.get(id) else {
            return false;
        };
        let Some(body) = outer_di(toks, false, &["!DILocation"]) else {
            return false;
        };
        let Some(kvs) = kv_list(body, &["line", "column", "scope", "inlinedAt"]) else {
            return false;
        };
        let (mut mask, mut inlined) = (0u8, None);
        for (k, v) in kvs {
            let ok = match (k, v) {
                ("line", [(b'0', n)]) => {
                    mask |= 1;
                    uint_le(n, u64::from(u32::MAX))
                }
                ("column", [(b'0', n)]) => uint_le(n, u64::from(u16::MAX)),
                ("scope", [(b'!', m)]) if numbered(m) => {
                    mask |= 2;
                    index
                        .get(m)
                        .is_some_and(|r| outer_di(r, false, &SCOPE_HEADS).is_some())
                }
                ("inlinedAt", [(b'!', m)]) if numbered(m) => {
                    inlined = Some(*m);
                    true
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        if mask != 0b11 {
            return false;
        }
        match inlined {
            Some(next) => id = next,
            None => {
                ok_locs.extend(trail);
                return true;
            }
        }
    }
}
