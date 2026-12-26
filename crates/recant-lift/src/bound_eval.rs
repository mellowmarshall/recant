//! Instruction-level value-range evaluators for [`crate::bound_facts`].

use crate::bound_facts::{BlockFacts, swap_pred};
use crate::llvm::{Bin, Div, Inst, Intrinsic, Op, Operand, Pred};
use std::collections::HashMap;

/// Refine `bf` using one instruction definition `inst`.
pub(crate) fn eval_inst(bf: &mut BlockFacts, inst: &Inst, insts: &HashMap<&str, &Inst>) -> bool {
    let (w, n) = (inst.width, inst.name.as_str());
    match &inst.op {
        Op::Bin(Bin::And, a, b) => match (bf.max_op(a), bf.max_op(b)) {
            (Some(x), Some(y)) => bf.set_max(n, x.min(y), w),
            (Some(x), None) | (None, Some(x)) => bf.set_max(n, x, w),
            _ => false,
        },
        Op::Bin(Bin::Lshr, a, Operand::Const(k)) if *k < w => {
            let mut ch = false;
            if let Some(ma) = bf.max_op(a) {
                ch |= bf.set_max(n, ma.checked_shr(*k).unwrap_or(0), w);
            } else if w - k <= 32 {
                ch |= bf.set_max(n, ((1u64 << (w - k)) - 1) as u32, w);
            }
            if *k >= 1 {
                ch |= bf.nonneg.insert(n.to_string());
            }
            ch
        }
        Op::Div(Div::Urem, a, Operand::Const(d)) if *d >= 1 => {
            let m = bf.max_op(a).map_or(d - 1, |ma| ma.min(d - 1));
            bf.set_max(n, m, w)
        }
        Op::Zext(a) => {
            let mut ch = false;
            let m = bf
                .max_op(a)
                .or_else(|| (inst.arg_width <= 16).then(|| (1u32 << inst.arg_width) - 1));
            if let Some(m) = m {
                ch |= bf.set_max(n, m, w);
            }
            if let Some(lo) = bf.min_op(a) {
                ch |= bf.set_min(n, lo);
            }
            if inst.arg_width < w {
                ch |= bf.nonneg.insert(n.to_string());
            }
            ch
        }
        Op::Sext(a) if bf.is_nonneg(a, inst.arg_width) => {
            let mut ch = bf.nonneg.insert(n.to_string());
            if let Some(m) = bf.max_op(a) {
                ch |= bf.set_max(n, m, w);
            }
            if let Some(lo) = bf.min_op(a) {
                ch |= bf.set_min(n, lo);
            }
            ch
        }
        Op::Trunc(a) => {
            if let Some(ma) = bf.max_op(a)
                && u64::from(ma) <= u64::from(crate::ops::mask(w))
            {
                bf.set_max(n, ma, w)
            } else if w <= 16 {
                bf.set_max(n, (1u32 << w) - 1, w)
            } else {
                false
            }
        }
        Op::Bin(Bin::Add, a, b) => {
            if let (Some(ma), Some(mb)) = (bf.max_op(a), bf.max_op(b))
                && u64::from(ma) + u64::from(mb) <= u64::from(crate::ops::mask(w))
            {
                bf.set_max(n, ma + mb, w)
            } else {
                false
            }
        }
        Op::Intrinsic(Intrinsic::Umin, args) if args.len() == 2 => {
            let mut ch = match (bf.max_op(&args[0]), bf.max_op(&args[1])) {
                (Some(x), Some(y)) => bf.set_max(n, x.min(y), w),
                (Some(x), None) | (None, Some(x)) => bf.set_max(n, x, w),
                _ => false,
            };
            if let (Some(la), Some(lb)) = (bf.min_op(&args[0]), bf.min_op(&args[1])) {
                ch |= bf.set_min(n, la.min(lb));
            }
            ch
        }
        Op::Intrinsic(Intrinsic::Smax, args) if args.len() == 2 => {
            let (ann, bnn) = (bf.is_nonneg(&args[0], w), bf.is_nonneg(&args[1], w));
            let mut ch = (ann || bnn) && bf.nonneg.insert(n.to_string());
            if ann && let Some(la) = bf.min_op(&args[0]) {
                ch |= bf.set_min(n, la);
            }
            if bnn && let Some(lb) = bf.min_op(&args[1]) {
                ch |= bf.set_min(n, lb);
            }
            if ann
                && bnn
                && let (Some(ma), Some(mb)) = (bf.max_op(&args[0]), bf.max_op(&args[1]))
            {
                ch |= bf.set_max(n, ma.max(mb), w);
            }
            ch
        }
        Op::Intrinsic(Intrinsic::Smin, args)
            if args.len() == 2 && bf.is_nonneg(&args[0], w) && bf.is_nonneg(&args[1], w) =>
        {
            let mut ch = bf.nonneg.insert(n.to_string());
            ch |= match (bf.max_op(&args[0]), bf.max_op(&args[1])) {
                (Some(x), Some(y)) => bf.set_max(n, x.min(y), w),
                (Some(x), None) | (None, Some(x)) => bf.set_max(n, x, w),
                _ => false,
            };
            if let (Some(la), Some(lb)) = (bf.min_op(&args[0]), bf.min_op(&args[1])) {
                ch |= bf.set_min(n, la.min(lb));
            }
            ch
        }
        Op::Select(Operand::Local(c), a, b) => eval_select(bf, n, w, c, a, b, insts),
        _ => false,
    }
}

fn eval_select(
    bf: &mut BlockFacts,
    n: &str,
    w: u32,
    c: &str,
    a: &Operand,
    b: &Operand,
    insts: &HashMap<&str, &Inst>,
) -> bool {
    let mut ch = bf.is_nonneg(a, w) && bf.is_nonneg(b, w) && bf.nonneg.insert(n.to_string());
    if let (Some(ma), Some(mb)) = (bf.max_op(a), bf.max_op(b)) {
        ch |= bf.set_max(n, ma.max(mb), w);
    } else if let Some(ci) = insts.get(c)
        && let Op::Icmp(pred, lhs, rhs) = &ci.op
        && ci.arg_width == w
    {
        let check = |p: Pred, x: &Operand, k_op: &Operand| -> Option<u32> {
            let Operand::Const(ku) = *k_op else {
                return None;
            };
            let xnn = bf.is_nonneg(x, w);
            match p {
                Pred::Ult if a == x && ku >= 1 => Some((ku - 1).max(bf.max_op(b)?)),
                Pred::Ule if a == x => Some(ku.max(bf.max_op(b)?)),
                Pred::Ugt if b == x => Some(ku.max(bf.max_op(a)?)),
                Pred::Uge if b == x && ku >= 1 => Some((ku - 1).max(bf.max_op(a)?)),
                Pred::Slt if xnn && a == x && ku >= 1 => Some((ku - 1).max(bf.max_op(b)?)),
                Pred::Sle if xnn && a == x => Some(ku.max(bf.max_op(b)?)),
                Pred::Sgt if xnn && b == x => Some(ku.max(bf.max_op(a)?)),
                Pred::Sge if xnn && b == x && ku >= 1 => Some((ku - 1).max(bf.max_op(a)?)),
                _ => None,
            }
        };
        if let Some(m) = check(*pred, lhs, rhs).or_else(|| check(swap_pred(*pred), rhs, lhs)) {
            ch |= bf.set_max(n, m, w);
        }
    }
    ch
}
