//! Metadata attachment, tuple node, and transitive `!N` definition checks
//! (`#582`, `#594`), written apart from `recant_smt::llvm_gate_meta`.

use crate::gate::Gated;
use crate::gate_define::number;
use crate::gate_index::ModuleIndex;
use crate::gate_meta_di::{Sc, di_local_var, di_location, di_outer, name_byte};
use crate::gate_meta_nodes::check_node;
use crate::gate_text::uncommented;
use crate::lex::Tok;
use std::collections::{HashMap, HashSet, VecDeque};

const BODY_KINDS: [&str; 9] = [
    "dbg",
    "prof",
    "llvm.loop",
    "alias.scope",
    "noalias",
    "range",
    "nonnull",
    "align",
    "noundef",
];
const GLOBAL_KINDS: [&str; 2] = ["dbg", "guid"];

/// Trailing `, !...` slice of `raw` (comment stripped), if any.
pub(crate) fn tail_of(raw: &str) -> Option<&str> {
    let line = uncommented(raw);
    let (mut depth, mut q) = (0i32, false);
    for (i, b) in line.bytes().enumerate() {
        if b == b'"' {
            q = !q;
        } else if !q {
            match b {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' | b'>' => depth -= 1,
                b',' if depth == 0 && line[i + 1..].trim_start().starts_with('!') => {
                    return Some(line[i..].trim_end());
                }
                _ => {}
            }
        }
    }
    None
}

pub(crate) fn has_tail(raw: &str) -> bool {
    tail_of(raw).is_some()
}

pub(crate) fn int_width(s: &str, bits: u32) -> bool {
    if let Some(d) = s.strip_prefix('-') {
        !d.is_empty()
            && !d.starts_with('0')
            && d.bytes().all(|b| b.is_ascii_digit())
            && d.parse::<u128>().is_ok_and(|v| v <= (1u128 << (bits - 1)))
    } else {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
            && (s == "0" || !s.starts_with('0'))
            && s.parse::<u128>()
                .is_ok_and(|v| bits == 128 || v < (1u128 << bits))
    }
}

pub(crate) fn typed_int(c: &mut Sc<'_>) -> bool {
    c.attempt(|c| {
        let bits = match c.word() {
            Some("i8") => 8,
            Some("i16") => 16,
            Some("i32") => 32,
            Some("i64") => 64,
            Some("i128") => 128,
            _ => return false,
        };
        c.num_tok().is_some_and(|n| int_width(n, bits))
    })
}

pub(crate) fn tuple_rhs(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    let _ = c.word_is("distinct");
    if !c.eat("!{") {
        return false;
    }
    if c.ch(b'}') {
        return c.done();
    }
    loop {
        let elem = c.meta_num().is_some()
            || c.meta_str().is_some()
            || c.word_is("null")
            || typed_int(&mut c);
        if !elem {
            return false;
        }
        if !c.ch(b',') {
            break;
        }
    }
    c.ch(b'}') && c.done()
}

fn guid_node(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    c.eat("!{") && c.word_is("i64") && c.sint_bits(64) && c.ch(b'}') && c.done()
}

fn range_node(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    if !c.eat("!{") {
        return false;
    }
    let mut ty: Option<&str> = None;
    let mut count = 0usize;
    loop {
        let Some(w) = c.word() else {
            return false;
        };
        let bits = match w {
            "i8" => 8,
            "i16" => 16,
            "i32" => 32,
            "i64" => 64,
            _ => return false,
        };
        if let Some(prev) = ty {
            if prev != w {
                return false;
            }
        } else {
            ty = Some(w);
        }
        if !c.sint_bits(bits) {
            return false;
        }
        count += 1;
        if !c.ch(b',') {
            break;
        }
    }
    count >= 2 && count.is_multiple_of(2) && c.ch(b'}') && c.done()
}

fn noundef_node(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    c.eat("!{") && c.ch(b'}') && c.done()
}

fn align_node(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    c.eat("!{")
        && c.word_is("i64")
        && c.num_tok().is_some_and(|n| {
            !n.starts_with('0')
                && n.bytes().all(|b| b.is_ascii_digit())
                && n.parse::<u64>().is_ok_and(u64::is_power_of_two)
        })
        && c.ch(b'}')
        && c.done()
}

fn prof_node(rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    if !(c.eat("!{") && c.meta_str() == Some("branch_weights")) {
        return false;
    }
    c.attempt(|c| c.ch(b',') && c.meta_str() == Some("expected"));
    c.ch(b',')
        && c.word_is("i32")
        && c.sint_bits(32)
        && c.ch(b',')
        && c.word_is("i32")
        && c.sint_bits(32)
        && c.ch(b'}')
        && c.done()
}

fn loop_node(self_id: &str, rhs: &str) -> bool {
    let mut c = Sc::new(rhs);
    if !(c.word_is("distinct") && c.eat("!{") && c.meta_num() == Some(self_id)) {
        return false;
    }
    while c.ch(b',') {
        if c.meta_num().is_none() {
            return false;
        }
    }
    c.ch(b'}') && c.done()
}

fn alias_domain(id: &str, metas: &HashMap<&str, &str>) -> bool {
    let Some(rhs) = metas.get(id) else {
        return false;
    };
    let mut c = Sc::new(rhs);
    if !(c.word_is("distinct") && c.eat("!{") && c.meta_num() == Some(id)) {
        return false;
    }
    if c.ch(b',') && c.meta_str().is_none() {
        return false;
    }
    c.ch(b'}') && c.done()
}

fn alias_scope(id: &str, metas: &HashMap<&str, &str>) -> bool {
    let Some(rhs) = metas.get(id) else {
        return false;
    };
    let mut c = Sc::new(rhs);
    if !(c.word_is("distinct") && c.eat("!{") && c.meta_num() == Some(id) && c.ch(b',')) {
        return false;
    }
    let Some(dom) = c.meta_num() else {
        return false;
    };
    if c.ch(b',') && c.meta_str().is_none() {
        return false;
    }
    c.ch(b'}') && c.done() && alias_domain(dom, metas)
}

fn scope_list(rhs: &str, single: bool, metas: &HashMap<&str, &str>) -> bool {
    let mut c = Sc::new(rhs);
    if !c.eat("!{") {
        return false;
    }
    let Some(first) = c.meta_num() else {
        return false;
    };
    let mut ids = vec![first];
    while c.ch(b',') {
        let Some(m) = c.meta_num() else {
            return false;
        };
        ids.push(m);
    }
    (!single || ids.len() == 1)
        && c.ch(b'}')
        && c.done()
        && ids.into_iter().all(|s| alias_scope(s, metas))
}

fn parse_tail<'a>(tail: &'a str, allowed: &[&str]) -> Option<Vec<(&'a str, &'a str)>> {
    let mut c = Sc::new(tail);
    let (mut out, mut prev) = (Vec::new(), None);
    while !c.done() {
        if !c.ch(b',') {
            return None;
        }
        let kind = c.bang_ident()?;
        let pos = allowed.iter().position(|k| *k == kind)?;
        if prev.is_some_and(|p| pos <= p) {
            return None;
        }
        prev = Some(pos);
        let id = c.meta_num()?;
        out.push((kind, id));
    }
    (!out.is_empty()).then_some(out)
}

fn refs_in_code(code: &str) -> Vec<&str> {
    let b = code.as_bytes();
    let (mut out, mut q, mut i) = (Vec::new(), false, 0usize);
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
            i += 1;
        } else if !q && b[i] == b'!' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            let after = b.get(i + 1 + n).copied();
            let d = &code[i + 1..i + 1 + n];
            if !after.is_some_and(|x| name_byte(x) || x == b'"') && number(d) {
                out.push(d);
            }
            i += 1 + n;
        } else {
            i += 1;
        }
    }
    out
}

pub(crate) fn check<'ir>(
    index: &ModuleIndex<'ir>,
    first: usize,
    body: &[&str],
    gated: &[Gated],
    global_lines: &[usize],
) -> Result<(), (usize, String)> {
    let lines = index.lines();
    let metas = index.metas();
    let mut ok_locs: HashSet<&'ir str> = HashSet::new();
    let lookup = |ln: usize, id: &str| -> Result<(&'ir str, &'ir str), (usize, String)> {
        metas
            .get_key_value(id)
            .map(|(&k, &v)| (k, v))
            .ok_or_else(|| {
                (
                    ln,
                    format!("the metadata `!{id}` has no definition in the module"),
                )
            })
    };
    for (k, (p, toks)) in gated.iter().enumerate() {
        let ln = first + k;
        let raw = body[k];
        match *p {
            "debug" => {
                if has_tail(raw) {
                    return Err((ln, "a metadata attachment on a `debug` line".to_string()));
                }
                let mut ms = toks.iter().filter_map(|t| match t {
                    Tok::Meta(n) if number(n) => Some(n.as_str()),
                    _ => None,
                });
                if let Some(v) = ms.next() {
                    let rhs = metas.get(v).ok_or_else(|| {
                        (
                            ln,
                            format!(
                                "the debug record metadata `!{v}` has no definition in the module"
                            ),
                        )
                    })?;
                    if !di_local_var(rhs, metas) {
                        return Err((
                            ln,
                            format!("the debug record metadata `!{v}` is not a `!DILocalVariable`"),
                        ));
                    }
                }
                if let Some(d) = ms.next() {
                    let Some((&dk, _)) = metas.get_key_value(d) else {
                        return Err((
                            ln,
                            format!(
                                "the debug record metadata `!{d}` has no definition in the module"
                            ),
                        ));
                    };
                    if !di_location(dk, metas, &mut ok_locs) {
                        return Err((
                            ln,
                            format!("the debug record metadata `!{d}` is not a `!DILocation`"),
                        ));
                    }
                }
            }
            "define" => {
                for pair in toks.windows(2) {
                    if let [Tok::Meta(kind), Tok::Meta(id)] = pair
                        && matches!(kind.as_str(), "dbg" | "guid")
                        && number(id)
                    {
                        let (_, rhs) = lookup(ln, id)?;
                        let ok = if kind == "dbg" {
                            di_outer(rhs, true, &["!DISubprogram"]).is_some()
                        } else {
                            guid_node(rhs)
                        };
                        if !ok {
                            return Err((
                                ln,
                                format!("invalid `!{kind}` metadata `!{id}` on `define`"),
                            ));
                        }
                    }
                }
            }
            "label" | "end" | "blank" => {}
            _ => {
                if *p == "scope"
                    && let Some(id) = toks.iter().find_map(|t| match t {
                        Tok::Meta(n) if number(n) => Some(n.as_str()),
                        _ => None,
                    })
                {
                    let (_, rhs) = lookup(ln, id)?;
                    if !scope_list(rhs, true, metas) {
                        return Err((ln, format!("invalid scope list `!{id}`")));
                    }
                }
                if let Some(tail) = tail_of(raw) {
                    let Some(items) = parse_tail(tail, &BODY_KINDS) else {
                        return Err((ln, format!("disallowed metadata attachment `{tail}`")));
                    };
                    for (kind, id) in items {
                        let (key, rhs) = lookup(ln, id)?;
                        let ok = match kind {
                            "dbg" => {
                                !matches!(*p, "switch_head" | "switch_case" | "switch_end")
                                    && di_location(key, metas, &mut ok_locs)
                            }
                            "prof" => {
                                (*p == "select"
                                    || (*p == "br"
                                        && toks
                                            .iter()
                                            .any(|t| matches!(t, Tok::Word(w) if w == "i1"))))
                                    && prof_node(rhs)
                            }
                            "llvm.loop" => *p == "br" && loop_node(key, rhs),
                            "alias.scope" | "noalias" => {
                                matches!(
                                    *p,
                                    "load"
                                        | "store"
                                        | "memcpy"
                                        | "memset"
                                        | "lifetime"
                                        | "panic"
                                        | "scope"
                                        | "assume"
                                ) && scope_list(rhs, false, metas)
                            }
                            "range" => *p == "load" && range_node(rhs),
                            "nonnull" => {
                                *p == "load"
                                    && matches!(toks.get(3), Some(Tok::Word(w)) if w == "ptr")
                                    && noundef_node(rhs)
                            }
                            "align" => {
                                *p == "load"
                                    && matches!(toks.get(3), Some(Tok::Word(w)) if w == "ptr")
                                    && align_node(rhs)
                            }
                            "noundef" => *p == "load" && noundef_node(rhs),
                            _ => false,
                        };
                        if !ok {
                            return Err((
                                ln,
                                format!("invalid `!{kind}` metadata `!{id}` on `{p}`"),
                            ));
                        }
                    }
                }
            }
        }
    }
    for &gk in global_lines {
        let ln = gk + 1;
        if let Some(tail) = tail_of(lines[gk]) {
            let Some(items) = parse_tail(tail, &GLOBAL_KINDS) else {
                return Err((
                    ln,
                    format!("disallowed global metadata attachment `{tail}`"),
                ));
            };
            for (kind, id) in items {
                let (_, rhs) = lookup(ln, id)?;
                let ok = if kind == "dbg" {
                    di_outer(rhs, false, &["!DIGlobalVariableExpression"]).is_some()
                } else {
                    guid_node(rhs)
                };
                if !ok {
                    return Err((ln, format!("invalid `!{kind}` metadata `!{id}` on global")));
                }
            }
        }
    }
    let mut queue: VecDeque<(usize, &str)> = VecDeque::new();
    for (k, raw) in body.iter().enumerate().take(gated.len()) {
        let ln = first + k;
        for id in refs_in_code(uncommented(raw)) {
            queue.push_back((ln, id));
        }
    }
    for &gk in global_lines {
        for id in refs_in_code(uncommented(lines[gk])) {
            queue.push_back((gk + 1, id));
        }
    }
    let mut visited: HashSet<&'ir str> = HashSet::new();
    while let Some((origin, id)) = queue.pop_front() {
        let (key, rhs) = lookup(origin, id)?;
        if visited.insert(key) {
            check_node(key, rhs, metas, &mut ok_locs).map_err(|msg| (origin, msg))?;
            for child in refs_in_code(rhs) {
                queue.push_back((origin, child));
            }
        }
    }
    Ok(())
}
