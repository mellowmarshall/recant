//! IR shape readers for [`crate::clang_bound`] (#910): `icmp`, opcodes,
//! `getelementptr` over one index, `@llvm.umin` clamps, pointer parameter
//! `dereferenceable` sizes, and the function body's blocks.

use crate::clang_fold::{Block, Line};
use crate::gate_text::uncommented;
use std::collections::HashMap;

/// An `icmp`: `(predicate, type, lhs, rhs)`.
pub(crate) fn icmp(rhs: &str) -> Option<(&str, &str, &str, &str)> {
    let rest = rhs.strip_prefix("icmp ")?;
    let rest = rest.strip_prefix("samesign ").unwrap_or(rest);
    let (pred, rest) = rest.split_once(' ')?;
    let (ty, rest) = rest.split_once(' ')?;
    let (a, b) = rest.split_once(", ")?;
    Some((pred, ty, a.trim(), b.trim()))
}

/// The opcode of instruction `ins` and the text after it.
pub(crate) fn opcode(ins: &str) -> Option<(&str, &str)> {
    let rhs = ins.split_once(" = ").map_or(ins, |(_, r)| r);
    let rhs = rhs.strip_prefix("tail ").unwrap_or(rhs);
    Some(rhs.split_once(' ').unwrap_or((rhs, "")))
}

/// The `dereferenceable` bytes of each pointer parameter of `define` line
/// `head`, by name (without `%`).
pub(crate) fn param_bytes(head: &str) -> HashMap<String, Option<u64>> {
    let mut out = HashMap::new();
    let Some(at) = head.find(" @") else {
        return out;
    };
    let after = &head[at + 1..];
    let Some(open) = after.find('(') else {
        return out;
    };
    let Some((params, _)) = crate::parse::group(after, open) else {
        return out;
    };
    for p in crate::parse::parts(params) {
        if !p.starts_with("ptr ") {
            continue;
        }
        let Some(name) = p
            .split_whitespace()
            .last()
            .and_then(|w| w.strip_prefix('%'))
        else {
            continue;
        };
        let bytes = p
            .split_once("dereferenceable(")
            .and_then(|(_, r)| r.split(')').next())
            .and_then(|d| d.parse::<u64>().ok());
        out.insert(name.to_string(), bytes);
    }
    out
}

/// `(base, element type, index)` of a `getelementptr` right-hand side over a
/// single index.
pub(crate) fn gep(rhs: &str) -> Option<(&str, &str, &str)> {
    let rest = rhs.strip_prefix("getelementptr ")?;
    let rest = rest.strip_prefix("inbounds ").unwrap_or(rest);
    let rest = rest.strip_prefix("nuw ").unwrap_or(rest);
    let [ty, base, idx] = crate::parse::parts(rest)[..] else {
        return None;
    };
    let base = base.strip_prefix("ptr %")?;
    let idx = idx.split_whitespace().last()?.strip_prefix('%')?;
    Some((base, ty, idx))
}

pub(crate) fn elem_bytes(ty: &str) -> Option<u64> {
    match ty {
        "i8" => Some(1),
        "i16" => Some(2),
        "i32" => Some(4),
        _ => None,
    }
}

/// `CAP` and `%n` of `%B = [tail] call iW @llvm.umin.iW(iW %n, iW CAP)` (either
/// operand order).
pub(crate) fn umin(ins: &str, ty: &str) -> Option<(u64, String)> {
    let rhs = ins.split_once(" = ")?.1;
    let rhs = rhs.strip_prefix("tail ").unwrap_or(rhs);
    let rest = rhs.strip_prefix(&format!("call {ty} @llvm.umin.{ty}("))?;
    let args = rest.strip_suffix(')')?;
    let [a, b] = crate::parse::parts(args)[..] else {
        return None;
    };
    let a = a.strip_prefix(ty)?.trim();
    let b = b.strip_prefix(ty)?.trim();
    let (n, cap) = match (a.strip_prefix('%'), b.strip_prefix('%')) {
        (Some(n), None) => (n, b),
        (None, Some(n)) => (n, a),
        _ => return None,
    };
    Some((cap.parse::<u64>().ok()?, n.to_string()))
}

pub(crate) fn parse_blocks(rows: &[(usize, String)]) -> Option<Vec<Block>> {
    let mut out: Vec<Block> = Vec::new();
    for (n, raw) in rows {
        let text = uncommented(raw).trim_end();
        if text.is_empty() {
            continue;
        }
        if !text.starts_with(' ') {
            out.push(Block {
                label: text.strip_suffix(':')?.to_string(),
                line: *n,
                body: Vec::new(),
            });
            continue;
        }
        out.last_mut()?.body.push(Line {
            n: *n,
            ins: text.trim().to_string(),
        });
    }
    (!out.is_empty()).then_some(out)
}
