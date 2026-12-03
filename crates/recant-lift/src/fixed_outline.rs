//! Alpha-equivalent outlining of inlined pure scalar functions for
//! `crate::fixed` (#1179): discovers pure scalar multi-block `define`s in
//! the module and rewrites each alpha-equivalent single-entry, single-exit
//! sub-CFG matched by `crate::fixed_outline_match` into a scalar call
//! (`crate::scall`). recant-smt outlines apart (`llvm_fixed_outline`);
//! both write the same text byte for byte.

use crate::fixed::Blk;
use crate::fixed_val::width;
use crate::parse::{group, parts};

pub(crate) struct Callee {
    pub(crate) sym: String,
    pub(crate) param: String,
    pub(crate) param_w: u32,
    pub(crate) ret_w: u32,
    pub(crate) blocks: Vec<(String, Vec<String>)>,
    pub(crate) exit_idx: usize,
    pub(crate) ret_local: String,
}

/// Replace every alpha-equivalent inlined copy of a pure scalar multi-block
/// `define` in `ir` (other than `head`'s own function) with a scalar call.
pub(crate) fn outline(ir: &str, head: &str, mut bs: Vec<Blk>) -> Vec<Blk> {
    let caller = head
        .find('@')
        .and_then(|a| head[a + 1..].split_once('(').map(|(s, _)| s))
        .unwrap_or("");
    let cands = candidates(ir, caller);
    if cands.is_empty() {
        return bs;
    }
    while let Some(next) = outline_one(&bs, &cands) {
        bs = next;
    }
    bs
}

fn outline_one(bs: &[Blk], cands: &[Callee]) -> Option<Vec<Blk>> {
    for eb in 0..bs.len() {
        for c in cands {
            if let Some(next) = crate::fixed_outline_match::match_at(bs, eb, c) {
                return Some(next);
            }
        }
    }
    None
}

fn scalar_w(t: &str) -> Option<u32> {
    width(t).filter(|w| matches!(w, 1 | 8 | 16 | 32))
}

fn parse_head(line: &str) -> Option<(String, u32, u32, String)> {
    let at = line.find('@')?;
    let open = at + line[at..].find('(')?;
    let sym = line[at + 1..open].to_string();
    let ret_w = scalar_w(line[..at].split_whitespace().last()?)?;
    let (ps, _) = group(line, open)?;
    let ps = parts(ps);
    if ps.len() != 1 {
        return None;
    }
    let ws: Vec<&str> = ps[0].split_whitespace().collect();
    let param_w = scalar_w(ws.first()?)?;
    let param = ws.last()?.strip_prefix('%')?.to_string();
    Some((sym, ret_w, param_w, param))
}

fn pure_scalar_line(t: &str) -> bool {
    if t.contains('"') {
        return false;
    }
    let Some((_, rhs)) = t.split_once(" = ") else {
        return t.starts_with("br ") || t.starts_with("ret ");
    };
    let op = rhs.split_whitespace().next().unwrap_or("");
    match op {
        "phi" | "add" | "sub" | "mul" | "shl" | "lshr" | "ashr" | "and" | "or" | "xor" | "zext"
        | "sext" | "trunc" | "icmp" | "select" => !rhs.split_whitespace().any(|w| w == "ptr"),
        "call" | "tail" => {
            rhs.contains("@llvm.")
                && !rhs.contains("@llvm.memset")
                && !rhs.contains("@llvm.memcpy")
                && !rhs.contains("@llvm.lifetime")
                && !rhs.split_whitespace().any(|w| w == "ptr")
        }
        _ => false,
    }
}

fn candidates(ir: &str, skip: &str) -> Vec<Callee> {
    let lines: Vec<&str> = ir.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let head = lines[i];
        i += 1;
        if !head.starts_with("define ") {
            continue;
        }
        let Some((sym, ret_w, param_w, param)) = parse_head(head) else {
            continue;
        };
        if sym == skip {
            continue;
        }
        let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
        let mut ok = true;
        while i < lines.len() {
            let raw = lines[i];
            i += 1;
            let Ok(t) = crate::line::text(raw) else {
                ok = false;
                break;
            };
            if t == "}" {
                break;
            }
            if t.trim().is_empty() || t.trim().starts_with("#dbg_") {
                continue;
            }
            if let Some(l) = t.strip_suffix(':').filter(|_| !t.starts_with(' ')) {
                blocks.push((l.to_string(), Vec::new()));
            } else if let Some(b) = blocks.last_mut() {
                let s = t.trim().to_string();
                if !pure_scalar_line(&s) {
                    ok = false;
                }
                b.1.push(s);
            } else {
                ok = false;
            }
        }
        if !ok || blocks.len() < 2 || blocks.iter().any(|b| b.1.is_empty()) {
            continue;
        }
        if blocks[0].1.iter().any(|l| l.contains(" = phi ")) {
            continue;
        }
        let rets: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.1.last().is_some_and(|t| t.starts_with("ret ")))
            .map(|(idx, _)| idx)
            .collect();
        let [exit_idx] = rets.as_slice() else {
            continue;
        };
        let exit_idx = *exit_idx;
        if exit_idx == 0 {
            continue;
        }
        let ret_line = blocks[exit_idx].1.last().map(String::as_str).unwrap_or("");
        let ret_ws: Vec<&str> = ret_line.split_whitespace().collect();
        let ["ret", ty, rv] = ret_ws.as_slice() else {
            continue;
        };
        let Some(ret_local) = rv.strip_prefix('%').map(str::to_string) else {
            continue;
        };
        if scalar_w(ty) != Some(ret_w) {
            continue;
        }
        if blocks
            .iter()
            .enumerate()
            .any(|(j, b)| j != exit_idx && !b.1.last().is_some_and(|t| t.starts_with("br ")))
        {
            continue;
        }
        out.push(Callee {
            sym,
            param,
            param_w,
            ret_w,
            blocks,
            exit_idx,
            ret_local,
        });
    }
    out
}
