//! Block structure, `#dbg_*` placement (#581), and each `phi`'s incoming
//! entries against its block's predecessors (#578): after every line of a
//! function has passed the gate (`crate::gate`), the function has at least one
//! block, every block ends in a terminator (`br`, `ret`, `unreachable`), every
//! `#dbg_*` record is followed by an instruction in its block, each `phi` sits
//! at the top of its block and has one entry for each incoming branch edge of
//! its block and none for another block, no `phi` sits in the entry block and
//! no branch targets the entry block, and two entries for the same predecessor
//! carry the same value. recant-smt has the same rule, written apart
//! (`llvm_gate_phi`). This module uses `std` alone.

use crate::gate::Gated;
use crate::lex::Tok;
use std::collections::{BTreeSet, HashMap};

/// Why a `phi` whose entries do not match its block's incoming edges is refused.
pub(crate) const PHI_EDGES: &str = "a block's phi entries are not its edges";
/// Why a `phi` with two entries for one block carrying different values is refused.
pub(crate) const PHI_CONFLICT: &str =
    "a block's phi has two entries for one block and other values";
/// Why a `phi` placed after another instruction in a block is refused.
pub(crate) const PHI_ORDER: &str = "a block's phi appears after another instruction";
/// Why a branch targeting the function's entry block is refused.
pub(crate) const ENTRY_EDGE: &str = "a block's entry is targeted by a branch";
/// Why an empty or unterminated block is refused.
pub(crate) const NO_TERM: &str = "a block ends without a terminator";
/// Why a function with no blocks is refused.
pub(crate) const NO_BLOCKS: &str = "a function has no blocks";
/// Why a `#dbg_*` record with no following instruction in its block is refused.
pub(crate) const DANGLING_DBG: &str = "a debug record has no instruction after it";
/// Why a `switch_case` or `switch_end` outside a `switch` is refused.
pub(crate) const SWITCH_OUTSIDE: &str = "a switch case or close outside a switch";
/// Why an unclosed or malformed multi-line `switch` is refused.
pub(crate) const SWITCH_BAD: &str = "an unclosed or malformed switch";
/// Why a `switch` case whose width differs from its `switch` is refused.
pub(crate) const SWITCH_TYPE: &str = "a switch case of another type than its switch";
/// Why a `switch` with two cases for one constant is refused.
pub(crate) const SWITCH_DUP: &str = "a switch with a duplicate case value";

fn switch_width(tok: Option<&Tok>) -> Option<u32> {
    match tok {
        Some(Tok::Word(w)) => match w.as_str() {
            "i8" => Some(8),
            "i16" => Some(16),
            "i32" => Some(32),
            _ => None,
        },
        _ => None,
    }
}

/// The `(value, predecessor)` entries of a gated `phi` line.
fn incoming(t: &[Tok]) -> Vec<(Tok, &str)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 < t.len() {
        if t[i] == Tok::Punct('[')
            && t[i + 2] == Tok::Punct(',')
            && t[i + 4] == Tok::Punct(']')
            && let Tok::Local(pred) = &t[i + 3]
        {
            out.push((t[i + 1].clone(), pred.as_str()));
            i += 5;
            continue;
        }
        i += 1;
    }
    out
}

/// Open an unnamed block at line offset `k`, recording `entry` if first.
fn open_unnamed(entry: &mut Option<String>, k: usize) -> String {
    match entry {
        None => {
            let e = "<entry>".to_string();
            *entry = Some(e.clone());
            e
        }
        Some(_) => format!("<implicit@{k}>"),
    }
}

/// The rule of the module doc on the gated lines `gated` of one function
/// (the first is module line `first`, 1-based).
pub(crate) fn check(first: usize, gated: &[Gated]) -> Result<(), (usize, String)> {
    let mut entry: Option<String> = None;
    let mut cur: Option<String> = None;
    let mut in_phis = false;
    let mut pending_dbg: Option<usize> = None;
    let mut entry_br: Option<usize> = None;
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    let mut in_switch: Option<(String, u32, BTreeSet<i128>)> = None;
    type PhiRow<'a> = (usize, String, String, Vec<(Tok, &'a str)>);
    let mut phis: Vec<PhiRow<'_>> = Vec::new();

    for (k, (p, t)) in gated.iter().enumerate() {
        let line = first + k;
        if let Some((ref from, sw_w, ref mut seen)) = in_switch {
            match *p {
                "switch_case" => {
                    let Some(w) = switch_width(t.first()) else {
                        return Err((line, SWITCH_BAD.to_string()));
                    };
                    if w != sw_w {
                        return Err((
                            line,
                            format!("{SWITCH_TYPE}: expected `i{sw_w}`, got `i{w}`"),
                        ));
                    }
                    let Some(Tok::Int(raw_val)) = t.get(1) else {
                        return Err((line, SWITCH_BAD.to_string()));
                    };
                    let Ok(val) = raw_val.parse::<i128>() else {
                        return Err((line, SWITCH_BAD.to_string()));
                    };
                    if !seen.insert(val) {
                        return Err((line, format!("{SWITCH_DUP}: `{raw_val}`")));
                    }
                    let Some(Tok::Local(tgt)) = t.get(4) else {
                        return Err((line, SWITCH_BAD.to_string()));
                    };
                    if entry.as_deref() == Some(tgt.as_str()) && entry_br.is_none() {
                        entry_br = Some(line);
                    }
                    edges.entry(tgt.clone()).or_default().push(from.clone());
                    continue;
                }
                "switch_end" => {
                    in_switch = None;
                    cur = None;
                    continue;
                }
                _ => return Err((line, SWITCH_BAD.to_string())),
            }
        }
        if matches!(*p, "switch_case" | "switch_end") {
            return Err((line, SWITCH_OUTSIDE.to_string()));
        }
        match *p {
            "blank" | "define" => continue,
            "end" => {
                if let Some(dl) = pending_dbg {
                    return Err((dl, DANGLING_DBG.to_string()));
                }
                if cur.is_some() {
                    return Err((line, NO_TERM.to_string()));
                }
                if entry.is_none() {
                    return Err((line, NO_BLOCKS.to_string()));
                }
                continue;
            }
            "label" => {
                if let Some(dl) = pending_dbg {
                    return Err((dl, DANGLING_DBG.to_string()));
                }
                if cur.is_some() {
                    return Err((line, NO_TERM.to_string()));
                }
                if let [Tok::Label(lbl)] = t.as_slice() {
                    if entry.is_none() {
                        entry = Some(lbl.clone());
                    }
                    cur = Some(lbl.clone());
                    in_phis = true;
                }
                continue;
            }
            "debug" => {
                pending_dbg.get_or_insert(line);
                continue;
            }
            _ => {}
        }
        pending_dbg = None;
        if cur.is_none() {
            cur = Some(open_unnamed(&mut entry, k));
            in_phis = true;
        }
        if *p != "phi" {
            in_phis = false;
        }
        match *p {
            "br" => {
                let from = cur.take().unwrap_or_default();
                for w in t.windows(2) {
                    if let [Tok::Word(kw), Tok::Local(tgt)] = w
                        && kw == "label"
                    {
                        if entry.as_deref() == Some(tgt.as_str()) && entry_br.is_none() {
                            entry_br = Some(line);
                        }
                        edges.entry(tgt.clone()).or_default().push(from.clone());
                    }
                }
            }
            "switch_head" => {
                let from = cur.clone().unwrap_or_default();
                let Some(w) = switch_width(t.get(1)) else {
                    return Err((line, SWITCH_BAD.to_string()));
                };
                let Some(Tok::Local(def)) = t.get(5) else {
                    return Err((line, SWITCH_BAD.to_string()));
                };
                if entry.as_deref() == Some(def.as_str()) && entry_br.is_none() {
                    entry_br = Some(line);
                }
                edges.entry(def.clone()).or_default().push(from.clone());
                in_switch = Some((from, w, BTreeSet::new()));
            }
            "ret" | "unreachable" => {
                cur = None;
            }
            "phi" => {
                let block = cur.clone().unwrap_or_default();
                let name = match t.first() {
                    Some(Tok::Local(n)) => n.clone(),
                    _ => String::new(),
                };
                if !in_phis {
                    return Err((line, format!("{PHI_ORDER}: `%{name}` in `%{block}`")));
                }
                phis.push((line, block, name, incoming(t)));
            }
            _ => {}
        }
    }

    if in_switch.is_some() {
        return Err((first, SWITCH_BAD.to_string()));
    }
    for (line, block, name, entries) in phis {
        if entry.as_deref() == Some(block.as_str()) {
            return Err((
                line,
                format!("{PHI_EDGES}: `%{name}` sits in the entry block `%{block}`"),
            ));
        }
        let mut got: Vec<&str> = entries.iter().map(|(_, pred)| *pred).collect();
        got.sort_unstable();
        let mut want: Vec<&str> = edges
            .get(&block)
            .map(|v| v.iter().map(String::as_str).collect())
            .unwrap_or_default();
        want.sort_unstable();
        if got != want {
            return Err((
                line,
                format!("{PHI_EDGES}: `%{name}` has {got:?}, block has edges {want:?}"),
            ));
        }
        for (a, (va, pa)) in entries.iter().enumerate() {
            if entries[a + 1..].iter().any(|(vb, pb)| pb == pa && vb != va) {
                return Err((line, format!("{PHI_CONFLICT}: `%{name}` on `%{pa}`")));
            }
        }
    }
    if let Some(line) = entry_br {
        let e = entry.as_deref().unwrap_or("");
        return Err((line, format!("{ENTRY_EDGE}: `%{e}`")));
    }
    Ok(())
}
