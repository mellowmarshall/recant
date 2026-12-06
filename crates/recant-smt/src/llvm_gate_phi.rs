//! Basic-block terminators, debug-record placement (#581), and each `phi`'s
//! incoming entries against its block's predecessors (#578): after every line
//! of a function has passed the gate ([`crate::llvm_gate`]), the function
//! holds at least one basic block, every block closes with a terminator (`br`,
//! `ret`, `unreachable`), every `#dbg_*` record precedes an instruction in the
//! same block, each `phi` sits at the top of its block and matches its block's
//! incoming branch edges, no `phi` sits in the entry block and no branch
//! targets the entry block, and duplicate predecessor entries agree in value.
//! The lifter has the same rule, written apart (`recant_lift`'s `gate_phi`).
//! This module uses `std` alone.

use crate::llvm_lex::Token;
use std::collections::{BTreeSet, HashMap};

/// Why a `phi` whose entries do not match its block's edges is refused.
const PHI_EDGES: &str = "a block's phi entries are not its edges";
/// Why a `phi` with two entries for one block carrying different values is refused.
const PHI_CONFLICT: &str = "a block's phi has two entries for one block and other values";
/// Why a `phi` placed after another instruction in a block is refused.
const PHI_ORDER: &str = "a block's phi appears after another instruction";
/// Why a branch targeting the function's entry block is refused.
const ENTRY_EDGE: &str = "a block's entry is targeted by a branch";
/// Why a block that ends without a terminator (or is empty) is refused.
const NO_TERM: &str = "a block ends without a terminator";
/// Why a function body with zero basic blocks is refused.
const NO_BLOCKS: &str = "a function has no blocks";
/// Why a `#dbg_*` record with no instruction after it in its block is refused.
const DANGLING_DBG: &str = "a debug record has no instruction after it";
/// Why a `switch` case or close outside a `switch` is refused.
const SWITCH_OUTSIDE: &str = "a switch case or close outside a switch";
/// Why an unclosed or malformed multi-line `switch` is refused.
const SWITCH_BAD: &str = "an unclosed or malformed switch";
/// Why a `switch` case whose type differs from its `switch` is refused.
const SWITCH_TYPE: &str = "a switch case of another type than its switch";
/// Why a `switch` with a duplicate case constant is refused.
const SWITCH_DUP: &str = "a switch with a duplicate case value";

fn parse_switch_bits(ty: &str) -> Option<u32> {
    match ty {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        _ => None,
    }
}

/// Parse `[ val, %pred ]` groups from the tokens of a gated `phi` line.
fn parse_incoming(toks: &[Token]) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = toks;
    while let Some(open) = rest.iter().position(|(t, _)| t == "[") {
        let after = &rest[open + 1..];
        let Some(close) = after.iter().position(|(t, _)| t == "]") else {
            break;
        };
        let inside = &after[..close];
        if inside.len() == 3
            && inside[1].0 == ","
            && let Some(pred) = inside[2].0.strip_prefix('%')
        {
            out.push((inside[0].0.as_str(), pred));
        }
        rest = &after[close + 1..];
    }
    out
}

/// The rule of the module doc on the lines `read` the gate took of one
/// function (the first is line `first`).
pub(crate) fn check(first: usize, read: &[(&'static str, Vec<Token>)]) -> Result<(), String> {
    let mut entry: Option<String> = None;
    let mut current: Option<String> = None;
    let mut at_block_top = false;
    let mut dbg_waiting: Option<usize> = None;
    let mut entry_target_line: Option<usize> = None;
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();
    let mut open_switch: Option<(String, u32, BTreeSet<i128>)> = None;
    let mut phis: Vec<(usize, String, &[Token])> = Vec::new();

    for (k, (p, toks)) in read.iter().enumerate() {
        let line_no = first + k;
        if let Some((ref origin, bits, ref mut values)) = open_switch {
            match *p {
                "switch_case" => {
                    let Some(case_bits) = toks.first().and_then(|(s, _)| parse_switch_bits(s))
                    else {
                        return Err(format!("line {line_no}: {SWITCH_BAD}"));
                    };
                    if case_bits != bits {
                        return Err(format!(
                            "line {line_no}: {SWITCH_TYPE}: expected `i{bits}`, got `i{case_bits}`"
                        ));
                    }
                    let Some((raw_num, _)) = toks.get(1) else {
                        return Err(format!("line {line_no}: {SWITCH_BAD}"));
                    };
                    let Ok(num) = raw_num.parse::<i128>() else {
                        return Err(format!("line {line_no}: {SWITCH_BAD}"));
                    };
                    if !values.insert(num) {
                        return Err(format!("line {line_no}: {SWITCH_DUP}: `{raw_num}`"));
                    }
                    let Some(tgt) = toks.get(4).and_then(|(s, _)| s.strip_prefix('%')) else {
                        return Err(format!("line {line_no}: {SWITCH_BAD}"));
                    };
                    if entry.as_deref() == Some(tgt) && entry_target_line.is_none() {
                        entry_target_line = Some(line_no);
                    }
                    preds
                        .entry(tgt.to_string())
                        .or_default()
                        .push(origin.clone());
                    continue;
                }
                "switch_end" => {
                    open_switch = None;
                    current = None;
                    continue;
                }
                _ => return Err(format!("line {line_no}: {SWITCH_BAD}")),
            }
        }
        if matches!(*p, "switch_case" | "switch_end") {
            return Err(format!("line {line_no}: {SWITCH_OUTSIDE}"));
        }
        match *p {
            "blank" | "define" => continue,
            "end" => {
                if let Some(dline) = dbg_waiting {
                    return Err(format!("line {dline}: {DANGLING_DBG}"));
                }
                if current.is_some() {
                    return Err(format!("line {line_no}: {NO_TERM}"));
                }
                if entry.is_none() {
                    return Err(format!("line {line_no}: {NO_BLOCKS}"));
                }
                continue;
            }
            "label" => {
                if let Some(dline) = dbg_waiting {
                    return Err(format!("line {dline}: {DANGLING_DBG}"));
                }
                if current.is_some() {
                    return Err(format!("line {line_no}: {NO_TERM}"));
                }
                if let Some(lbl) = toks.first().and_then(|(s, _)| s.strip_suffix(':')) {
                    if entry.is_none() {
                        entry = Some(lbl.to_string());
                    }
                    current = Some(lbl.to_string());
                    at_block_top = true;
                }
                continue;
            }
            "debug" => {
                dbg_waiting.get_or_insert(line_no);
                continue;
            }
            _ => {}
        }
        dbg_waiting = None;
        if current.is_none() {
            let implicit = if entry.is_none() {
                "<entry>".to_string()
            } else {
                format!("<implicit@{k}>")
            };
            if entry.is_none() {
                entry = Some(implicit.clone());
            }
            current = Some(implicit);
            at_block_top = true;
        }
        if *p != "phi" {
            at_block_top = false;
        }
        match *p {
            "br" => {
                let origin = current.take().unwrap_or_default();
                let mut i = 0;
                while i + 1 < toks.len() {
                    if toks[i].0 == "label"
                        && let Some(tgt) = toks[i + 1].0.strip_prefix('%')
                    {
                        if entry.as_deref() == Some(tgt) && entry_target_line.is_none() {
                            entry_target_line = Some(line_no);
                        }
                        preds
                            .entry(tgt.to_string())
                            .or_default()
                            .push(origin.clone());
                    }
                    i += 1;
                }
            }
            "switch_head" => {
                let origin = current.clone().unwrap_or_default();
                let Some(bits) = toks.get(1).and_then(|(s, _)| parse_switch_bits(s)) else {
                    return Err(format!("line {line_no}: {SWITCH_BAD}"));
                };
                let Some(def) = toks.get(5).and_then(|(s, _)| s.strip_prefix('%')) else {
                    return Err(format!("line {line_no}: {SWITCH_BAD}"));
                };
                if entry.as_deref() == Some(def) && entry_target_line.is_none() {
                    entry_target_line = Some(line_no);
                }
                preds
                    .entry(def.to_string())
                    .or_default()
                    .push(origin.clone());
                open_switch = Some((origin, bits, BTreeSet::new()));
            }
            "ret" | "unreachable" => {
                current = None;
            }
            "phi" => {
                let block = current.clone().unwrap_or_default();
                if !at_block_top {
                    let phi_name = toks.first().map_or("", |(s, _)| s.as_str());
                    return Err(format!(
                        "line {line_no}: {PHI_ORDER}: `{phi_name}` in `%{block}`"
                    ));
                }
                phis.push((line_no, block, toks.as_slice()));
            }
            _ => {}
        }
    }

    if open_switch.is_some() {
        return Err(format!("line {first}: {SWITCH_BAD}"));
    }
    for (line, block, toks) in phis {
        let phi_name = toks.first().map_or("", |(s, _)| s.as_str());
        if entry.as_deref() == Some(block.as_str()) {
            return Err(format!(
                "line {line}: {PHI_EDGES}: `{phi_name}` sits in the entry block `%{block}`"
            ));
        }
        let incoming = parse_incoming(toks);
        let mut got: Vec<&str> = incoming.iter().map(|(_, p)| *p).collect();
        got.sort_unstable();
        let mut want: Vec<&str> = preds
            .get(&block)
            .map(|v| v.iter().map(String::as_str).collect())
            .unwrap_or_default();
        want.sort_unstable();
        if got != want {
            return Err(format!(
                "line {line}: {PHI_EDGES}: `{phi_name}` has {got:?}, block has edges {want:?}"
            ));
        }
        let mut seen: HashMap<&str, &str> = HashMap::new();
        for (val, pred) in incoming {
            if let Some(prev) = seen.insert(pred, val)
                && prev != val
            {
                return Err(format!(
                    "line {line}: {PHI_CONFLICT}: `{phi_name}` on `%{pred}`"
                ));
            }
        }
    }
    if let Some(line) = entry_target_line {
        let e = entry.as_deref().unwrap_or("");
        return Err(format!("line {line}: {ENTRY_EDGE}: `%{e}`"));
    }
    Ok(())
}
