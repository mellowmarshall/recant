//! Each `phi`'s incoming entries against its block's predecessors (#578):
//! after every line of a function has passed the gate
//! ([`crate::llvm_gate`]), each `phi` sits at the top of its block and has
//! one entry for each incoming branch edge of its block and none for another
//! block, no `phi` sits in the entry block and no branch targets the entry
//! block, and two entries for the same predecessor hold the same value. The
//! lifter has the same rule, written apart (`recant_lift`'s `gate_phi`). This
//! module uses `std` alone.

use crate::llvm_lex::Token;
use std::collections::HashMap;

/// Why a `phi` whose entries do not match its block's edges is refused.
const PHI_EDGES: &str = "a block's phi entries are not its edges";
/// Why a `phi` with two entries for one block carrying different values is refused.
const PHI_CONFLICT: &str = "a block's phi has two entries for one block and other values";
/// Why a `phi` placed after another instruction in a block is refused.
const PHI_ORDER: &str = "a block's phi appears after another instruction";
/// Why a branch targeting the function's entry block is refused.
const ENTRY_EDGE: &str = "a block's entry is targeted by a branch";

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
    let mut entry_target_line: Option<usize> = None;
    let mut preds: HashMap<String, Vec<String>> = HashMap::new();
    let mut phis: Vec<(usize, String, &[Token])> = Vec::new();

    for (k, (p, toks)) in read.iter().enumerate() {
        match *p {
            "blank" | "end" | "debug" | "define" => continue,
            "label" => {
                if let Some(lbl) = toks.first().and_then(|(s, _)| s.strip_suffix(':')) {
                    if entry.is_none() {
                        entry = Some(lbl.to_string());
                    }
                    current = Some(lbl.to_string());
                    at_block_top = true;
                }
                continue;
            }
            _ => {}
        }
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
                            entry_target_line = Some(first + k);
                        }
                        preds
                            .entry(tgt.to_string())
                            .or_default()
                            .push(origin.clone());
                    }
                    i += 1;
                }
            }
            "ret" | "unreachable" => {
                current = None;
            }
            "phi" => {
                let block = current.clone().unwrap_or_default();
                if !at_block_top {
                    let phi_name = toks.first().map_or("", |(s, _)| s.as_str());
                    let line = first + k;
                    return Err(format!(
                        "line {line}: {PHI_ORDER}: `{phi_name}` in `%{block}`"
                    ));
                }
                phis.push((first + k, block, toks.as_slice()));
            }
            _ => {}
        }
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
