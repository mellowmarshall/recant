//! Rule 7 of the loop bounds (`crate::bound`): input-bounded count-up and
//! count-down loops (#483).

use crate::bound::MAX_TRIPS;
use crate::bound_facts::{
    BlockFacts, Ranges, ValueFacts, dec_step, invert_pred, sign_bit, swap_pred,
};
use crate::llvm::{Bin, Function, Op, Operand, Pred, Term};
use crate::unroll::Loop;
use std::collections::HashMap;

/// Rule 7: input-bounded count-up or count-down loop trip bound (`<= MAX_TRIPS`).
pub(crate) fn counted(f: &Function, lp: &Loop, ranges: &Ranges) -> Option<usize> {
    let vf = ValueFacts::new(f, ranges);
    count_up_latch(f, lp, &vf)
        .or_else(|| count_up_header(f, lp, &vf))
        .or_else(|| count_down(f, lp, &vf))
}

fn is_loop_def(f: &Function, lp: &Loop, op: &Operand) -> bool {
    matches!(op, Operand::Local(n) if lp.blocks.iter().any(|&b| {
        f.blocks[b].phis.iter().any(|q| &q.name == n)
            || f.blocks[b].insts.iter().any(|q| &q.name == n)
    }))
}

fn step_up(op: &Op, phi: &str, width: u32) -> Option<u32> {
    match op {
        Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(s))
        | Op::Bin(Bin::Add, Operand::Const(s), Operand::Local(x))
            if x == phi && *s >= 1 && u64::from(*s) < sign_bit(width) =>
        {
            Some(*s)
        }
        _ => None,
    }
}

fn count_up_latch(f: &Function, lp: &Loop, vf: &ValueFacts<'_>) -> Option<usize> {
    let &[l] = lp.latches.as_slice() else {
        return None;
    };
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let inside = |lbl: &str| idx.get(lbl).is_some_and(|b| lp.blocks.contains(b));
    let head_lbl = f.blocks[lp.header].label.as_str();
    let latch_lbl = f.blocks[l].label.as_str();
    let bf = vf.at_block(lp.header);
    let Term::CondBr(Operand::Local(cmp), t, e) = &f.blocks[l].term else {
        return None;
    };
    let ci = vf.def(cmp)?;
    let Op::Icmp(pred, ca, cb) = &ci.op else {
        return None;
    };
    let stay_taken = (t == head_lbl && !inside(e))
        .then_some(true)
        .or_else(|| (e == head_lbl && !inside(t)).then_some(false))?;
    let stay = if stay_taken {
        *pred
    } else {
        invert_pred(*pred)
    };
    f.blocks[lp.header].phis.iter().find_map(|p| {
        if p.width != ci.arg_width || p.width > 32 {
            return None;
        }
        let mut init = None;
        for (op, from) in &p.incoming {
            if !inside(from) {
                let Operand::Const(k) = *op else { return None };
                if init.is_some_and(|v| v != k) {
                    return None;
                }
                init = Some(k);
            }
        }
        let init = init?;
        let (Operand::Local(next), _) = p.incoming.iter().find(|(_, fr)| fr == latch_lbl)? else {
            return None;
        };
        let step = step_up(&vf.def(next)?.op, &p.name, p.width)?;
        let (eff, lim) = if matches!(ca, Operand::Local(n) if n == next) {
            (stay, cb)
        } else if matches!(cb, Operand::Local(n) if n == next) {
            (swap_pred(stay), ca)
        } else {
            return None;
        };
        if is_loop_def(f, lp, lim) {
            return None;
        }
        let max_lim = bf.max_op(lim)?;
        let lim_nn = bf.is_nonneg(lim, ci.arg_width);
        let init_nn = u64::from(init) < sign_bit(ci.arg_width);
        let span = max_lim.checked_sub(init)?;
        let mask = u64::from(crate::ops::mask(p.width));
        let no_uover = u64::from(max_lim) + u64::from(step) <= mask;
        let no_sover = u64::from(max_lim) + u64::from(step) < sign_bit(p.width);
        let ne_ok = step == 1
            && u64::from(max_lim) <= mask
            && init
                .checked_add(1)
                .is_some_and(|req| bf.min_op(lim).is_some_and(|lo| lo >= req));
        let n = match eff {
            Pred::Ne if ne_ok => span.max(1),
            Pred::Ult if no_uover => span.div_ceil(step).max(1),
            Pred::Ule if no_uover => (span.checked_add(1)?).div_ceil(step),
            Pred::Slt if lim_nn && init_nn && no_sover => span.div_ceil(step).max(1),
            Pred::Sle if lim_nn && init_nn && no_sover => (span.checked_add(1)?).div_ceil(step),
            _ => return None,
        } as usize;
        (1..=MAX_TRIPS).contains(&n).then_some(n)
    })
}

fn count_up_header(f: &Function, lp: &Loop, vf: &ValueFacts<'_>) -> Option<usize> {
    if lp.latches.is_empty() {
        return None;
    }
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let inside = |lbl: &str| idx.get(lbl).is_some_and(|b| lp.blocks.contains(b));
    let bf = vf.at_block(lp.header);
    let Term::CondBr(Operand::Local(cmp), t, e) = &f.blocks[lp.header].term else {
        return None;
    };
    let ci = vf.def(cmp)?;
    let Op::Icmp(pred, ca, cb) = &ci.op else {
        return None;
    };
    let stay_taken = (inside(t) && !inside(e))
        .then_some(true)
        .or_else(|| (inside(e) && !inside(t)).then_some(false))?;
    let stay = if stay_taken {
        *pred
    } else {
        invert_pred(*pred)
    };
    f.blocks[lp.header].phis.iter().find_map(|p| {
        if p.width != ci.arg_width || p.width > 32 {
            return None;
        }
        let mut init = None;
        for (op, from) in &p.incoming {
            if !inside(from) {
                let Operand::Const(k) = *op else { return None };
                if init.is_some_and(|v| v != k) {
                    return None;
                }
                init = Some(k);
            }
        }
        let init = init?;
        let mut min_step: Option<u32> = None;
        let mut max_step = 0u32;
        for &l in &lp.latches {
            let lbl = f.blocks[l].label.as_str();
            let (Operand::Local(next), _) = p.incoming.iter().find(|(_, fr)| fr == lbl)? else {
                return None;
            };
            let s = step_up(&vf.def(next)?.op, &p.name, p.width)?;
            min_step = Some(min_step.map_or(s, |m| m.min(s)));
            max_step = max_step.max(s);
        }
        let step = min_step?;
        let (eff, lim) = if matches!(ca, Operand::Local(n) if n == &p.name) {
            (stay, cb)
        } else if matches!(cb, Operand::Local(n) if n == &p.name) {
            (swap_pred(stay), ca)
        } else {
            return None;
        };
        if is_loop_def(f, lp, lim) {
            return None;
        }
        let max_lim = bf.max_op(lim)?;
        let lim_nn = bf.is_nonneg(lim, ci.arg_width);
        let init_nn = u64::from(init) < sign_bit(ci.arg_width);
        let span = max_lim.checked_sub(init)?;
        let mask = u64::from(crate::ops::mask(p.width));
        let no_uover = u64::from(max_lim) + u64::from(max_step) <= mask;
        let no_sover = u64::from(max_lim) + u64::from(max_step) < sign_bit(p.width);
        let ne_ok = step == 1
            && max_step == 1
            && u64::from(max_lim) <= mask
            && bf.min_op(lim).is_some_and(|lo| lo >= init);
        let back = match eff {
            Pred::Ne if ne_ok => span,
            Pred::Ult if no_uover => span.div_ceil(step),
            Pred::Ule if no_uover => (span.checked_add(1)?).div_ceil(step),
            Pred::Slt if lim_nn && init_nn && no_sover => span.div_ceil(step),
            Pred::Sle if lim_nn && init_nn && no_sover => (span.checked_add(1)?).div_ceil(step),
            _ => return None,
        };
        let n = (back as usize).checked_add(1)?;
        (1..=MAX_TRIPS).contains(&n).then_some(n)
    })
}

fn count_down(f: &Function, lp: &Loop, vf: &ValueFacts<'_>) -> Option<usize> {
    if lp.latches.is_empty() {
        return None;
    }
    let idx: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let inside = |lbl: &str| idx.get(lbl).is_some_and(|b| lp.blocks.contains(b));
    let head_bf = vf.at_block(lp.header);
    let latch_bfs: Vec<BlockFacts> = lp.latches.iter().map(|&l| vf.at_block(l)).collect();
    f.blocks[lp.header].phis.iter().find_map(|p| {
        if p.width > 32 {
            return None;
        }
        let mut min_step: Option<u32> = None;
        let mut lower = u32::MAX;
        for (&l, bf) in lp.latches.iter().zip(&latch_bfs) {
            let lbl = f.blocks[l].label.as_str();
            let (Operand::Local(next), _) = p.incoming.iter().find(|(_, fr)| fr == lbl)? else {
                return None;
            };
            let s = dec_step(&vf.def(next)?.op, &p.name, p.width)?;
            let lo = bf.min_u.get(&p.name).copied()?;
            if lo < s {
                return None;
            }
            min_step = Some(min_step.map_or(s, |m| m.min(s)));
            lower = lower.min(lo);
        }
        let step = min_step?;
        let entry_max = p
            .incoming
            .iter()
            .filter(|(_, fr)| !inside(fr))
            .try_fold(0u32, |acc, (op, _)| Some(acc.max(head_bf.max_op(op)?)));
        let latch_max = latch_bfs.iter().try_fold(0u32, |acc, bf| {
            Some(acc.max(bf.max_u.get(&p.name).copied()?))
        });
        let upper = match (entry_max, latch_max) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            _ => return None,
        };
        let back_edges = if upper < lower {
            0
        } else {
            (upper - lower) / step + 1
        };
        let trips = (back_edges as usize).checked_add(1)?;
        (1..=MAX_TRIPS).contains(&trips).then_some(trips)
    })
}
