//! Metadata attachment, tuple node, and transitive `!N` definition checks
//! (`#582`, `#594`), written apart from `recant_lift::gate_meta`. Trusted code.

use crate::llvm_gate_define::numbered;
use crate::llvm_gate_meta_di::{
    MetaIndex, check_local_var, check_location, comma_parts, outer_di, sint_bits,
};
use crate::llvm_gate_text::code;
use crate::llvm_lex::Token;
use crate::llvm_lex_line::{Tok, tokens as lex_tokens};
use std::collections::BTreeSet;

const INST_ORDER: [&str; 6] = [
    "!dbg",
    "!prof",
    "!llvm.loop",
    "!alias.scope",
    "!noalias",
    "!noundef",
];
const GLOB_ORDER: [&str; 2] = ["!dbg", "!guid"];

/// Trailing `, !...` slice of `raw` (comment stripped), if any.
fn tail_slice(raw: &str) -> Option<&str> {
    let line = code(raw);
    let (mut depth, mut in_q) = (0i32, false);
    for (idx, b) in line.bytes().enumerate() {
        if b == b'"' {
            in_q = !in_q;
        } else if !in_q {
            match b {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' | b'>' => depth -= 1,
                b',' if depth == 0 && line[idx + 1..].trim_start().starts_with('!') => {
                    return Some(line[idx..].trim_end());
                }
                _ => {}
            }
        }
    }
    None
}

pub(crate) fn has_tail(raw: &str) -> bool {
    tail_slice(raw).is_some()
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

fn check_noundef(toks: &[Tok<'_>]) -> bool {
    matches!(toks, [(b'p', "!"), (b'p', "{"), (b'p', "}")])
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
    if inner.is_empty() {
        return !single;
    }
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

pub(crate) fn check(
    lines: &[&str],
    first: usize,
    read: &[(&str, Vec<Token>)],
    global_lines: &[usize],
) -> Result<(), String> {
    let mut index: MetaIndex<'_> = MetaIndex::new();
    for &l in lines {
        if l.starts_with('!')
            && let Some((lhs, rhs)) = code(l).split_once('=')
        {
            let id = lhs.trim_end();
            if numbered(id)
                && let Ok(toks) = lex_tokens(rhs.trim(), true)
            {
                index.insert(id, toks);
            }
        }
    }
    let fetch = |ln: usize, id: &str| -> Result<&[Tok<'_>], String> {
        index.get(id).map(Vec::as_slice).ok_or_else(|| {
            format!("line {ln}: the metadata `{id}` has no definition in the module")
        })
    };
    for (k, (p, toks)) in read.iter().enumerate() {
        let ln = first + k;
        let raw = lines[first - 1 + k];
        match *p {
            "debug" => {
                if has_tail(raw) {
                    return Err(format!(
                        "line {ln}: a metadata attachment on a `debug` line"
                    ));
                }
                let mut nr = toks.iter().map(|t| t.0.as_str()).filter(|s| numbered(s));
                if let Some(v) = nr.next() {
                    let def = index.get(v).ok_or_else(|| {
                        format!(
                            "line {ln}: the debug record metadata `{v}` has no definition in the module"
                        )
                    })?;
                    if !check_local_var(def, &index) {
                        return Err(format!(
                            "line {ln}: the debug record metadata `{v}` is not a `!DILocalVariable`"
                        ));
                    }
                }
                if let Some(d) = nr.next() {
                    if !index.contains_key(d) {
                        return Err(format!(
                            "line {ln}: the debug record metadata `{d}` has no definition in the module"
                        ));
                    }
                    if !check_location(d, &index) {
                        return Err(format!(
                            "line {ln}: the debug record metadata `{d}` is not a `!DILocation`"
                        ));
                    }
                }
            }
            "define" => {
                for w in toks.windows(2) {
                    let (kind, id) = (w[0].0.as_str(), w[1].0.as_str());
                    if matches!(kind, "!dbg" | "!guid") && numbered(id) {
                        let def = fetch(ln, id)?;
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
                }
            }
            "label" | "end" | "blank" => {}
            _ => {
                if *p == "scope"
                    && let Some(id) = toks.iter().map(|t| t.0.as_str()).find(|s| numbered(s))
                {
                    let def = fetch(ln, id)?;
                    if !check_scope_list(def, true, &index) {
                        return Err(format!("line {ln}: invalid scope list `{id}`"));
                    }
                }
                if let Some(tail) = tail_slice(raw) {
                    let Some(atts) = read_attachments(tail, &INST_ORDER) else {
                        return Err(format!(
                            "line {ln}: disallowed metadata attachment `{tail}`"
                        ));
                    };
                    for (kind, id) in atts {
                        let def = fetch(ln, id)?;
                        let ok = match kind {
                            "!dbg" => check_location(id, &index),
                            "!prof" => {
                                (*p == "select" || (*p == "br" && toks.iter().any(|t| t.0 == "i1")))
                                    && check_prof(def)
                            }
                            "!llvm.loop" => *p == "br" && check_loop(id, def),
                            "!alias.scope" | "!noalias" => {
                                matches!(
                                    *p,
                                    "load"
                                        | "store"
                                        | "memcpy"
                                        | "lifetime"
                                        | "panic"
                                        | "scope"
                                        | "assume"
                                ) && check_scope_list(def, false, &index)
                            }
                            "!noundef" => *p == "load" && check_noundef(def),
                            _ => false,
                        };
                        if !ok {
                            return Err(format!(
                                "line {ln}: invalid `{kind}` metadata `{id}` on `{p}`"
                            ));
                        }
                    }
                }
            }
        }
    }
    for &gk in global_lines {
        let ln = gk + 1;
        if let Some(tail) = tail_slice(lines[gk]) {
            let Some(atts) = read_attachments(tail, &GLOB_ORDER) else {
                return Err(format!(
                    "line {ln}: disallowed global metadata attachment `{tail}`"
                ));
            };
            for (kind, id) in atts {
                let def = fetch(ln, id)?;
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
        }
    }
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for k in 0..read.len() {
        let ln = first + k;
        if let Ok(ts) = lex_tokens(code(lines[first - 1 + k]), true) {
            for &(cls, txt) in &ts {
                if cls == b'!' && numbered(txt) {
                    stack.push((ln, txt));
                }
            }
        }
    }
    for &gk in global_lines {
        if let Ok(ts) = lex_tokens(code(lines[gk]), true) {
            for &(cls, txt) in &ts {
                if cls == b'!' && numbered(txt) {
                    stack.push((gk + 1, txt));
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    while let Some((origin, id)) = stack.pop() {
        if seen.insert(id) {
            let def = fetch(origin, id)?;
            let rest = match def.first() {
                Some(&(b'w', "distinct")) => &def[1..],
                _ => def,
            };
            match rest.first() {
                Some(&(b'!', "!DILocalVariable")) if !check_local_var(def, &index) => {
                    return Err(format!(
                        "line {origin}: invalid `!DILocalVariable` metadata `{id}`"
                    ));
                }
                Some(&(b'!', "!DILocation")) if !check_location(id, &index) => {
                    return Err(format!(
                        "line {origin}: invalid `!DILocation` metadata `{id}`"
                    ));
                }
                _ => {}
            }
            for &(cls, txt) in def {
                if cls == b'!' && numbered(txt) {
                    stack.push((origin, txt));
                }
            }
        }
    }
    Ok(())
}
