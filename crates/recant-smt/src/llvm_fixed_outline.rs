//! Alpha-equivalent outlining of inlined pure scalar functions for
//! [`crate::llvm_fixed`] (#1179): trusted code, written apart from the
//! lifter's (`recant_lift::fixed_outline`). Discovers pure scalar
//! multi-block `define`s in the module and rewrites each alpha-equivalent
//! single-entry, single-exit sub-CFG matched by
//! `crate::llvm_fixed_outline_match` into a scalar call.

use crate::llvm_fixed_ins::int_type;
use crate::llvm_ir::{parens, split_top};
use std::collections::BTreeMap;

pub(crate) type Raw = (String, Vec<(usize, String)>);

pub(crate) struct ScalarDef {
    pub(crate) symbol: String,
    pub(crate) param_name: String,
    pub(crate) param_bits: u32,
    pub(crate) ret_bits: u32,
    pub(crate) blocks: Vec<(String, Vec<String>)>,
    pub(crate) label_map: BTreeMap<String, usize>,
    pub(crate) head_shape: (bool, String, bool),
    pub(crate) exit_block: usize,
    pub(crate) ret_local: String,
}

pub(crate) fn inst_shape(line: &str) -> (bool, &str) {
    match line.split_once(" = ") {
        Some((_, rhs)) => (true, rhs.split_whitespace().next().unwrap_or("")),
        None => (false, line.split_whitespace().next().unwrap_or("")),
    }
}

/// Outline every alpha-equivalent inlined copy of a pure scalar multi-block
/// `define` in `ir` (other than `head`'s own symbol).
pub(crate) fn outline(ir: &str, head: &str, mut raw: Vec<Raw>) -> Vec<Raw> {
    let own = head
        .find('@')
        .and_then(|i| head[i + 1..].find('(').map(|j| &head[i + 1..i + 1 + j]))
        .unwrap_or("");
    let defs = collect_defs(ir, own);
    if defs.is_empty() {
        return raw;
    }
    while try_once(&mut raw, &defs) {}
    raw
}

fn try_once(raw: &mut Vec<Raw>, defs: &[ScalarDef]) -> bool {
    let raw_index: BTreeMap<String, usize> = raw
        .iter()
        .enumerate()
        .map(|(i, (l, _))| (l.clone(), i))
        .collect();
    for entry in 0..raw.len() {
        for def in defs {
            if crate::llvm_fixed_outline_match::match_region(raw, &raw_index, entry, def) {
                return true;
            }
        }
    }
    false
}

fn narrow_bits(t: &str) -> Option<u32> {
    int_type(t).filter(|&b| b <= 32)
}

fn read_header(line: &str) -> Option<(String, u32, u32, String)> {
    let at = line.find('@')?;
    let open = at + line[at..].find('(')?;
    let symbol = line[at + 1..open].to_string();
    let ret_bits = narrow_bits(line[..at].split_whitespace().last()?)?;
    let inner = parens(line, open).ok()?;
    let ps = split_top(inner);
    if ps.len() != 1 {
        return None;
    }
    let words: Vec<&str> = ps[0].split_whitespace().collect();
    let param_bits = narrow_bits(words.first()?)?;
    let param_name = words.last()?.strip_prefix('%')?.to_string();
    Some((symbol, ret_bits, param_bits, param_name))
}

fn is_pure_scalar(line: &str) -> bool {
    if line.contains('"') {
        return false;
    }
    let Some((_, rhs)) = line.split_once(" = ") else {
        return line.starts_with("br ") || line.starts_with("ret ");
    };
    let head = rhs.split_whitespace().next().unwrap_or("");
    if rhs.split_whitespace().any(|w| w == "ptr") {
        return false;
    }
    match head {
        "phi" | "add" | "sub" | "mul" | "shl" | "lshr" | "ashr" | "and" | "or" | "xor" | "zext"
        | "sext" | "trunc" | "icmp" | "select" => true,
        "call" | "tail" => {
            rhs.contains("@llvm.")
                && !rhs.contains("@llvm.memset")
                && !rhs.contains("@llvm.memcpy")
                && !rhs.contains("@llvm.lifetime")
        }
        _ => false,
    }
}

fn collect_defs(ir: &str, own: &str) -> Vec<ScalarDef> {
    let mut defs = Vec::new();
    let mut iter = ir.lines();
    while let Some(line) = iter.next() {
        if !line.starts_with("define ") {
            continue;
        }
        let Some((symbol, ret_bits, param_bits, param_name)) = read_header(line) else {
            continue;
        };
        if symbol == own {
            continue;
        }
        let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
        let mut valid = true;
        for raw in iter.by_ref() {
            let Ok(text) = crate::llvm_tail::text(raw) else {
                valid = false;
                break;
            };
            if text == "}" {
                break;
            }
            if text.trim().is_empty() || text.trim().starts_with("#dbg_") {
                continue;
            }
            if let Some(lbl) = (!text.starts_with(' '))
                .then(|| text.strip_suffix(':'))
                .flatten()
            {
                blocks.push((lbl.to_string(), Vec::new()));
            } else if let Some((_, ls)) = blocks.last_mut() {
                let trimmed = text.trim().to_string();
                if !is_pure_scalar(&trimmed) {
                    valid = false;
                }
                ls.push(trimmed);
            } else {
                valid = false;
            }
        }
        if !valid || blocks.len() < 2 || blocks.iter().any(|(_, ls)| ls.is_empty()) {
            continue;
        }
        if blocks[0].1.iter().any(|l| l.contains(" = phi ")) {
            continue;
        }
        let mut exit_block = None;
        let mut bad_term = false;
        for (idx, (_, ls)) in blocks.iter().enumerate() {
            let last = ls.last().map(String::as_str).unwrap_or("");
            if last.starts_with("ret ") {
                if exit_block.is_some() || idx == 0 {
                    bad_term = true;
                    break;
                }
                exit_block = Some(idx);
            } else if !last.starts_with("br ") {
                bad_term = true;
                break;
            }
        }
        let (false, Some(exit_block)) = (bad_term, exit_block) else {
            continue;
        };
        let last_line = blocks[exit_block]
            .1
            .last()
            .map(String::as_str)
            .unwrap_or("");
        let last_ws: Vec<&str> = last_line.split_whitespace().collect();
        let ["ret", ty, rv] = last_ws.as_slice() else {
            continue;
        };
        let Some(ret_local) = rv.strip_prefix('%').map(str::to_string) else {
            continue;
        };
        if narrow_bits(ty) != Some(ret_bits) {
            continue;
        }
        let label_map: BTreeMap<String, usize> = blocks
            .iter()
            .enumerate()
            .map(|(i, (l, _))| (l.clone(), i))
            .collect();
        let (assigned, opcode) = inst_shape(&blocks[0].1[0]);
        let two_way = blocks[0].1.last().is_some_and(|t| t.starts_with("br i1 "));
        let head_shape = (assigned, opcode.to_string(), two_way);
        defs.push(ScalarDef {
            symbol,
            param_name,
            param_bits,
            ret_bits,
            blocks,
            label_map,
            head_shape,
            exit_block,
            ret_local,
        });
    }
    defs
}
