//! The trip rule's fifth form (#483): **an input-bounded loop**, a counter
//! from 0 by 1 whose next value is compared (`icmp eq`, leaving when true)
//! with a loop-invariant value `bound` that has a static upper bound `cap`
//! (`llvm.umin`, non-negative `llvm.smin`, `and` mask, `lshr`, `urem`,
//! parameter `range`, or path guard) and is proven non-zero by the header's
//! path `facts`.

use super::odd::{def, is_zero, with};
use super::{Counter, Form, MAX_PASSES};
use crate::bound_eval::eval_inst;
use crate::bound_facts::{Ranges, ValueFacts, apply_cmp, invert_pred, swap_pred};
use crate::llvm::{Bin, Block, Function, Op};
use std::collections::HashMap;

/// Count and form for an in-place input-bounded loop; returns `None` when
/// `bound` is `and x, 7` (handled by `rem`) or has no static upper bound so
/// existing refusal diagnostics stay unchanged.
pub(super) fn count(
    f: &Function,
    blk: &Block,
    facts: &[(String, bool)],
    k: &Counter,
    bound: &str,
    ranges: &Ranges,
) -> Option<(u64, Form)> {
    if (k.start, k.step) != (0, 1) {
        return None;
    }
    let inside =
        blk.phis.iter().any(|p| p.name == bound) || blk.insts.iter().any(|i| i.name == bound);
    if inside {
        return None;
    }
    if with(def(f, bound), Bin::And, 7).is_some() {
        return None;
    }
    let blk_idx = f.blocks.iter().position(|b| b.label == blk.label)?;
    let vf = ValueFacts::new(f, ranges);
    let mut bf = vf.at_block(blk_idx);
    let insts: HashMap<&str, &crate::llvm::Inst> = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().map(|i| (i.name.as_str(), i)))
        .collect();
    for (c, taken) in facts {
        if let Some(ci) = insts.get(c.as_str())
            && let Op::Icmp(pred, lhs, rhs) = &ci.op
        {
            let eff = if *taken { *pred } else { invert_pred(*pred) };
            apply_cmp(&mut bf, eff, ci.arg_width, lhs, rhs);
            apply_cmp(&mut bf, swap_pred(eff), ci.arg_width, rhs, lhs);
        }
    }
    for _ in 0..4 {
        let mut ch = false;
        for (bi, b) in f.blocks.iter().enumerate() {
            if !vf.dom[blk_idx][bi] || bi == blk_idx {
                continue;
            }
            for inst in &b.insts {
                ch |= eval_inst(&mut bf, inst, &insts);
            }
        }
        if !ch {
            break;
        }
    }
    let cap = bf.max_u.get(bound).copied()?;
    if cap == 0 || u64::from(cap) > MAX_PASSES {
        return None;
    }
    let min_v = bf.min_u.get(bound).copied().unwrap_or(0);
    if min_v == 0 {
        return None;
    }
    let nonzero = nonzero_reason(f, facts, bound, ranges);
    let form = Form::InputBound {
        phi: k.phi.to_string(),
        bound: bound.to_string(),
        cap,
        nonzero,
    };
    Some((u64::from(cap), form))
}

fn nonzero_reason(f: &Function, facts: &[(String, bool)], bound: &str, ranges: &Ranges) -> String {
    if let Some((c, _)) = facts
        .iter()
        .find(|(c, taken)| !taken && is_zero(def(f, c)) == Some(bound))
    {
        return format!("`%{bound}` (`%{c}` is false)");
    }
    if let Some((c, taken)) = facts.first() {
        let arm = if *taken { "true" } else { "false" };
        return format!("`%{bound}` (guarded by `%{c}` = {arm})");
    }
    if let Some(&(lo, hi)) = ranges.get(bound) {
        return format!("`%{bound}` (range [{lo}, {hi}))");
    }
    format!("`%{bound}` (statically >= 1)")
}
