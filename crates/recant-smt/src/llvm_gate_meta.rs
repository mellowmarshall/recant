//! Metadata attachment, obligation, and frontier reachability checks (`#582`,
//! `#594`), written apart from `recant_lift::gate_meta`. Trusted code.

use crate::llvm_gate_define::numbered;
use crate::llvm_gate_meta_di::{
    MetaIndex, check_local_var, check_location, comma_parts, outer_di, sint_bits,
};
use crate::llvm_gate_meta_nodes::check_node;
use crate::llvm_gate_text::code;
use crate::llvm_lex::Token;
use crate::llvm_lex_line::{Tok, tokens as lex_tokens};
use std::collections::BTreeSet;

const INST_ORDER: [&str; 9] = [
    "!dbg",
    "!prof",
    "!llvm.loop",
    "!alias.scope",
    "!noalias",
    "!range",
    "!nonnull",
    "!align",
    "!noundef",
];
const GLOB_ORDER: [&str; 2] = ["!dbg", "!guid"];
const ALIAS_PRODS: [&str; 8] = [
    "load", "store", "memcpy", "memset", "lifetime", "panic", "scope", "assume",
];

/// Cut the `, !...` attachment slice of `raw` via [`crate::llvm_tail::text`].
fn cut_tail(raw: &str) -> Result<Option<&str>, String> {
    let bare = code(raw).trim_end();
    let head = crate::llvm_tail::text(bare)?;
    Ok((head.len() < bare.len()).then(|| bare[head.len()..].trim_start()))
}

pub(crate) fn has_tail(raw: &str) -> bool {
    cut_tail(raw).map_or(true, |t| t.is_some())
}

fn is_meta_str(t: Tok<'_>) -> bool {
    t.0 == b'!' && t.1.starts_with("!\"") && t.1.ends_with('"')
}

fn check_guid(toks: &[Tok<'_>]) -> bool {
    matches!(
        toks,
        [(b'p', "!"), (b'p', "{"), (b'w', "i64"), (b'0', v), (b'p', "}")] if sint_bits(v, 64)
    )
}

fn check_range(toks: &[Tok<'_>]) -> bool {
    let [(b'p', "!"), (b'p', "{"), inner @ .., (b'p', "}")] = toks else {
        return false;
    };
    let Some(parts) = comma_parts(inner) else {
        return false;
    };
    if parts.len() < 2 || !parts.len().is_multiple_of(2) {
        return false;
    }
    let mut ty: Option<&str> = None;
    for part in parts {
        let [(b'w', w), (b'0', v)] = part else {
            return false;
        };
        let bits = match *w {
            "i8" => 8,
            "i16" => 16,
            "i32" => 32,
            "i64" => 64,
            _ => return false,
        };
        if let Some(prev) = ty {
            if prev != *w {
                return false;
            }
        } else {
            ty = Some(*w);
        }
        if !sint_bits(v, bits) {
            return false;
        }
    }
    true
}

fn check_noundef(toks: &[Tok<'_>]) -> bool {
    matches!(toks, [(b'p', "!"), (b'p', "{"), (b'p', "}")])
}

fn check_align(toks: &[Tok<'_>]) -> bool {
    matches!(
        toks,
        [(b'p', "!"), (b'p', "{"), (b'w', "i64"), (b'0', v), (b'p', "}")]
            if !v.starts_with('0')
                && v.bytes().all(|b| b.is_ascii_digit())
                && v.parse::<u64>().is_ok_and(u64::is_power_of_two)
    )
}

fn check_prof(toks: &[Tok<'_>]) -> bool {
    let [
        (b'p', "!"),
        (b'p', "{"),
        (b'!', "!\"branch_weights\""),
        mid @ ..,
        (b'p', "}"),
    ] = toks
    else {
        return false;
    };
    let rest = match mid {
        [(b'p', ","), (b'!', "!\"expected\""), tail @ ..] => tail,
        _ => mid,
    };
    matches!(
        rest,
        [(b'p', ","), (b'w', "i32"), (b'0', a), (b'p', ","), (b'w', "i32"), (b'0', b)]
            if sint_bits(a, 32) && sint_bits(b, 32)
    )
}

fn check_loop(self_id: &str, toks: &[Tok<'_>]) -> bool {
    let [
        (b'w', "distinct"),
        (b'p', "!"),
        (b'p', "{"),
        inner @ ..,
        (b'p', "}"),
    ] = toks
    else {
        return false;
    };
    let Some(parts) = comma_parts(inner) else {
        return false;
    };
    matches!(parts[0], [(b'!', first)] if *first == self_id)
        && parts[1..]
            .iter()
            .all(|seg| matches!(seg, [(b'!', m)] if numbered(m)))
}

fn check_domain(id: &str, index: &MetaIndex<'_>) -> bool {
    let Some(toks) = index.get(id) else {
        return false;
    };
    let [
        (b'w', "distinct"),
        (b'p', "!"),
        (b'p', "{"),
        inner @ ..,
        (b'p', "}"),
    ] = toks.as_slice()
    else {
        return false;
    };
    let Some(parts) = comma_parts(inner) else {
        return false;
    };
    match parts.as_slice() {
        [[(b'!', d)]] => *d == id,
        [[(b'!', d)], [s]] => *d == id && is_meta_str(*s),
        _ => false,
    }
}

fn check_scope_node(id: &str, index: &MetaIndex<'_>) -> bool {
    let Some(toks) = index.get(id) else {
        return false;
    };
    let [
        (b'w', "distinct"),
        (b'p', "!"),
        (b'p', "{"),
        inner @ ..,
        (b'p', "}"),
    ] = toks.as_slice()
    else {
        return false;
    };
    let Some(parts) = comma_parts(inner) else {
        return false;
    };
    match parts.as_slice() {
        [[(b'!', s)], [(b'!', d)]] if *s == id && numbered(d) => check_domain(d, index),
        [[(b'!', s)], [(b'!', d)], [tag]] if *s == id && numbered(d) && is_meta_str(*tag) => {
            check_domain(d, index)
        }
        _ => false,
    }
}

fn check_scope_list(toks: &[Tok<'_>], single: bool, index: &MetaIndex<'_>) -> bool {
    let [(b'p', "!"), (b'p', "{"), inner @ .., (b'p', "}")] = toks else {
        return false;
    };
    let Some(parts) = comma_parts(inner) else {
        return false;
    };
    if single && parts.len() != 1 {
        return false;
    }
    parts.into_iter().all(|seg| match seg {
        [(b'!', s)] if numbered(s) => check_scope_node(s, index),
        _ => false,
    })
}

fn read_attachments<'a>(tail: &'a str, order: &[&str]) -> Option<Vec<(&'a str, &'a str)>> {
    let toks = lex_tokens(tail, true).ok()?;
    if toks.is_empty() || !toks.len().is_multiple_of(3) {
        return None;
    }
    let (mut out, mut prev) = (Vec::with_capacity(toks.len() / 3), None);
    for chunk in toks.as_chunks::<3>().0 {
        let [(b'p', ","), (b'!', kind), (b'!', id)] = *chunk else {
            return None;
        };
        if kind.starts_with("!\"") || !numbered(id) {
            return None;
        }
        let pos = order.iter().position(|k| *k == kind)?;
        if prev.is_some_and(|p| pos <= p) {
            return None;
        }
        prev = Some(pos);
        out.push((kind, id));
    }
    Some(out)
}

enum Duty<'a> {
    DebugVar(&'a str),
    DebugLoc(&'a str),
    Define(&'a str, &'a str),
    Global(&'a str, &'a str),
    ScopeCall(&'a str),
    Body(&'a str, bool, bool, &'a str, &'a str),
}

fn discharge<'a>(
    ln: usize,
    duty: Duty<'a>,
    index: &MetaIndex<'a>,
    tainted: &BTreeSet<&'a str>,
    ok_locs: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    let fetch = |id: &str| -> Result<&[Tok<'a>], String> {
        if tainted.contains(id) {
            return Err(format!("line {ln}: invalid metadata node `{id}`"));
        }
        index.get(id).map(Vec::as_slice).ok_or_else(|| {
            format!("line {ln}: the metadata `{id}` has no definition in the module")
        })
    };
    match duty {
        Duty::DebugVar(v) => {
            let def = index.get(v).ok_or_else(|| {
                format!(
                    "line {ln}: the debug record metadata `{v}` has no definition in the module"
                )
            })?;
            if tainted.contains(v) || !check_local_var(def, index) {
                return Err(format!(
                    "line {ln}: the debug record metadata `{v}` is not a `!DILocalVariable`"
                ));
            }
        }
        Duty::DebugLoc(d) => {
            if !index.contains_key(d) {
                return Err(format!(
                    "line {ln}: the debug record metadata `{d}` has no definition in the module"
                ));
            }
            if tainted.contains(d) || !check_location(d, index, ok_locs) {
                return Err(format!(
                    "line {ln}: the debug record metadata `{d}` is not a `!DILocation`"
                ));
            }
        }
        Duty::Define(kind, id) => {
            let def = fetch(id)?;
            let ok = if kind == "!dbg" {
                outer_di(def, true, &["!DISubprogram"]).is_some()
            } else {
                check_guid(def)
            };
            if !ok {
                return Err(format!(
                    "line {ln}: invalid `{kind}` metadata `{id}` on `define`"
                ));
            }
        }
        Duty::Global(kind, id) => {
            let def = fetch(id)?;
            let ok = if kind == "!dbg" {
                outer_di(def, false, &["!DIGlobalVariableExpression"]).is_some()
            } else {
                check_guid(def)
            };
            if !ok {
                return Err(format!(
                    "line {ln}: invalid `{kind}` metadata `{id}` on global"
                ));
            }
        }
        Duty::ScopeCall(id) => {
            if !check_scope_list(fetch(id)?, true, index) {
                return Err(format!("line {ln}: invalid scope list `{id}`"));
            }
        }
        Duty::Body(p, cond_br, load_ptr, kind, id) => {
            let def = fetch(id)?;
            let ok = match kind {
                "!dbg" => {
                    !matches!(p, "switch_head" | "switch_case" | "switch_end")
                        && check_location(id, index, ok_locs)
                }
                "!prof" => (p == "select" || cond_br) && check_prof(def),
                "!llvm.loop" => p == "br" && check_loop(id, def),
                "!alias.scope" | "!noalias" => {
                    ALIAS_PRODS.contains(&p) && check_scope_list(def, false, index)
                }
                "!range" => p == "load" && check_range(def),
                "!nonnull" => p == "load" && load_ptr && check_noundef(def),
                "!align" => p == "load" && load_ptr && check_align(def),
                "!noundef" => p == "load" && check_noundef(def),
                _ => false,
            };
            if !ok {
                return Err(format!(
                    "line {ln}: invalid `{kind}` metadata `{id}` on `{p}`"
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn check(
    lines: &[&str],
    first: usize,
    read: &[(&str, Vec<Token>)],
    global_lines: &[usize],
) -> Result<(), String> {
    let mut index: MetaIndex<'_> = MetaIndex::new();
    let mut tainted: BTreeSet<&str> = BTreeSet::new();
    for &l in lines {
        if l.starts_with('!')
            && let Some((lhs, rhs)) = code(l).split_once('=')
        {
            let id = lhs.trim_end();
            if numbered(id) {
                match lex_tokens(rhs.trim(), true) {
                    Ok(toks) => {
                        index.insert(id, toks);
                    }
                    Err(_) => {
                        tainted.insert(id);
                    }
                }
            }
        }
    }
    let mut duties: Vec<(usize, Duty<'_>)> = Vec::new();
    for (k, (p, toks)) in read.iter().enumerate() {
        let ln = first + k;
        let raw = lines[first - 1 + k];
        match *p {
            "debug" => {
                if cut_tail(raw)
                    .map_err(|e| format!("line {ln}: {e}"))?
                    .is_some()
                {
                    return Err(format!(
                        "line {ln}: a metadata attachment on a `debug` line"
                    ));
                }
                let mut nr = toks.iter().map(|t| t.0.as_str()).filter(|s| numbered(s));
                if let Some(v) = nr.next() {
                    duties.push((ln, Duty::DebugVar(v)));
                }
                if let Some(d) = nr.next() {
                    duties.push((ln, Duty::DebugLoc(d)));
                }
            }
            "define" => {
                for w in toks.windows(2) {
                    let (kind, id) = (w[0].0.as_str(), w[1].0.as_str());
                    if matches!(kind, "!dbg" | "!guid") && numbered(id) {
                        duties.push((ln, Duty::Define(kind, id)));
                    }
                }
            }
            "label" | "end" | "blank" => {}
            _ => {
                if *p == "scope"
                    && let Some(id) = toks.iter().map(|t| t.0.as_str()).find(|s| numbered(s))
                {
                    duties.push((ln, Duty::ScopeCall(id)));
                }
                if let Some(tail) = cut_tail(raw).map_err(|e| format!("line {ln}: {e}"))? {
                    let Some(atts) = read_attachments(tail, &INST_ORDER) else {
                        return Err(format!(
                            "line {ln}: disallowed metadata attachment `{tail}`"
                        ));
                    };
                    let cond_br = *p == "br" && toks.iter().any(|t| t.0 == "i1");
                    let load_ptr = *p == "load" && toks.get(3).is_some_and(|t| t.0 == "ptr");
                    for (kind, id) in atts {
                        duties.push((ln, Duty::Body(p, cond_br, load_ptr, kind, id)));
                    }
                }
            }
        }
    }
    for &gk in global_lines {
        let ln = gk + 1;
        if let Some(tail) = cut_tail(lines[gk]).map_err(|e| format!("line {ln}: {e}"))? {
            let Some(atts) = read_attachments(tail, &GLOB_ORDER) else {
                return Err(format!(
                    "line {ln}: disallowed global metadata attachment `{tail}`"
                ));
            };
            for (kind, id) in atts {
                duties.push((ln, Duty::Global(kind, id)));
            }
        }
    }
    let mut ok_locs = BTreeSet::new();
    for (ln, duty) in duties {
        discharge(ln, duty, &index, &tainted, &mut ok_locs)?;
    }
    let mut frontier: Vec<(usize, &str)> = Vec::new();
    for k in 0..read.len() {
        if let Ok(ts) = lex_tokens(code(lines[first - 1 + k]), true) {
            frontier.extend(
                ts.into_iter()
                    .filter(|&(c, t)| c == b'!' && numbered(t))
                    .map(|(_, t)| (first + k, t)),
            );
        }
    }
    for &gk in global_lines {
        if let Ok(ts) = lex_tokens(code(lines[gk]), true) {
            frontier.extend(
                ts.into_iter()
                    .filter(|&(c, t)| c == b'!' && numbered(t))
                    .map(|(_, t)| (gk + 1, t)),
            );
        }
    }
    let mut seen = BTreeSet::new();
    while !frontier.is_empty() {
        let mut next_wave = Vec::new();
        for (origin, id) in frontier {
            if !seen.insert(id) {
                continue;
            }
            if tainted.contains(id) {
                return Err(format!("line {origin}: invalid metadata node `{id}`"));
            }
            let Some(def) = index.get(id) else {
                return Err(format!(
                    "line {origin}: the metadata `{id}` has no definition in the module"
                ));
            };
            check_node(id, def, &index, &mut ok_locs).map_err(|m| format!("line {origin}: {m}"))?;
            for &(c, txt) in def {
                if c == b'!' && numbered(txt) && !seen.contains(txt) {
                    next_wave.push((origin, txt));
                }
            }
        }
        frontier = next_wave;
    }
    Ok(())
}
