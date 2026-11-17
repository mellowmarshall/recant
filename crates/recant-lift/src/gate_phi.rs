//! Each `phi`'s incoming entries against its block's predecessors (#578):
//! after every line of a function has passed the gate (`crate::gate`),
//! each `phi` sits at the top of its block and has one entry for each
//! incoming branch edge of its block and none for another block, no `phi`
//! sits in the entry block and no branch targets the entry block, and two
//! entries for the same predecessor (a conditional branch with both targets
//! to the block) carry the same value. recant-smt has the same rule, written
//! apart (`llvm_gate_phi`). This module uses `std` alone.

use crate::gate::Gated;
use crate::lex::Tok;
use std::collections::HashMap;

/// Why a `phi` whose entries do not match its block's incoming edges is refused.
pub(crate) const PHI_EDGES: &str = "a block's phi entries are not its edges";
/// Why a `phi` with two entries for one block carrying different values is refused.
pub(crate) const PHI_CONFLICT: &str =
    "a block's phi has two entries for one block and other values";
/// Why a `phi` placed after another instruction in a block is refused.
pub(crate) const PHI_ORDER: &str = "a block's phi appears after another instruction";
/// Why a branch targeting the function's entry block is refused.
pub(crate) const ENTRY_EDGE: &str = "a block's entry is targeted by a branch";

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

/// The rule of the module doc on the gated lines `gated` of one function
/// (the first is module line `first`, 1-based).
pub(crate) fn check(first: usize, gated: &[Gated]) -> Result<(), (usize, String)> {
    let mut entry: Option<String> = None;
    let mut cur: Option<String> = None;
    let mut in_phis = false;
    let mut entry_br: Option<usize> = None;
    let mut edges: HashMap<String, Vec<String>> = HashMap::new();
    type PhiRow<'a> = (usize, String, String, Vec<(Tok, &'a str)>);
    let mut phis: Vec<PhiRow<'_>> = Vec::new();

    for (k, (p, t)) in gated.iter().enumerate() {
        match *p {
            "blank" | "end" | "debug" | "define" => continue,
            "label" => {
                if let [Tok::Label(lbl)] = t.as_slice() {
                    if entry.is_none() {
                        entry = Some(lbl.clone());
                    }
                    cur = Some(lbl.clone());
                    in_phis = true;
                }
                continue;
            }
            _ => {}
        }
        if cur.is_none() {
            let implicit = if entry.is_none() {
                "<entry>".to_string()
            } else {
                format!("<implicit@{k}>")
            };
            if entry.is_none() {
                entry = Some(implicit.clone());
            }
            cur = Some(implicit);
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
                            entry_br = Some(first + k);
                        }
                        edges.entry(tgt.clone()).or_default().push(from.clone());
                    }
                }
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
                    return Err((first + k, format!("{PHI_ORDER}: `%{name}` in `%{block}`")));
                }
                phis.push((first + k, block, name, incoming(t)));
            }
            _ => {}
        }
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
