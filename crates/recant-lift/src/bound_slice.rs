//! Rule 6 of the loop bounds (`crate::bound`): a counter up to a slice
//! length, and the bounds of values from outside a loop under the slices'
//! capacities ([`Outside`]). #1017 adds `poly1305::mac`'s two loops at its
//! message's capacity: its block loop leaves when `off + 16 < len` fails
//! (`icmp ult` of the counter's next value and the limit, the loop taken
//! while it holds: at most `ceil((M - init) / step)` iterations), and its
//! byte loop's limit is `umin(umax(rest, 1), 16)` (`llvm.umin` and
//! `llvm.umax`: a value `umin(a, b)` is at most either bound, `umax(a, b)`
//! at most the greater).

use crate::llvm::{Bin, Function, Intrinsic, Op, Operand, Pred, Term};
use crate::unroll::Loop;
use std::collections::HashMap;

/// Rule 6: a header phi stepped by a positive constant up to a slice-bounded limit.
pub(crate) fn counted(f: &Function, lp: &Loop) -> Option<usize> {
    if f.slices.is_empty() {
        return None;
    }
    let &[l] = lp.latches.as_slice() else {
        return None;
    };
    let idx_of = |lbl: &str| f.blocks.iter().position(|b| b.label == lbl);
    let inside = |lbl: &str| idx_of(lbl).is_some_and(|b| lp.blocks.contains(&b));
    let def_in = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
    };
    let outside = Outside::of(f, lp);
    let Term::CondBr(Operand::Local(cmp), t, e) = &f.blocks[l].term else {
        return None;
    };
    let head_lbl = f.blocks[lp.header].label.as_str();
    let Op::Icmp(pred, ca, cb) = &def_in(cmp)?.op else {
        return None;
    };
    // the loop leaves when `next == lim` (`Eq`, `Ne`), or stays while
    // `next < lim` (`Ult`, `Uge`: then `next` is the first operand)
    let (leaves_eq, below) = match pred {
        Pred::Eq => (!inside(t) && e == head_lbl, false),
        Pred::Ne => (t == head_lbl && !inside(e), false),
        Pred::Ult => (t == head_lbl && !inside(e), true),
        Pred::Uge => (!inside(t) && e == head_lbl, true),
        _ => (false, false),
    };
    if !leaves_eq {
        return None;
    }
    let latch_lbl = f.blocks[l].label.as_str();
    f.blocks[lp.header].phis.iter().find_map(|p| {
        let mut min_init: Option<u32> = None;
        for (op, from) in &p.incoming {
            if !inside(from) {
                let lo = outside.min(f, op, 0)?;
                min_init = Some(min_init.map_or(lo, |m| m.min(lo)));
            }
        }
        let min_init = min_init?;
        let (Operand::Local(next), _) = p.incoming.iter().find(|(_, fr)| fr == latch_lbl)? else {
            return None;
        };
        let step = match &def_in(next)?.op {
            Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(s))
            | Op::Bin(Bin::Add, Operand::Const(s), Operand::Local(x))
                if x == &p.name && *s >= 1 =>
            {
                *s
            }
            _ => return None,
        };
        let next_op = Operand::Local(next.clone());
        let lim = match (ca, cb) {
            (n, lim) if *n == next_op => lim,
            (lim, n) if *n == next_op && !below => lim,
            _ => return None,
        };
        if matches!(lim, Operand::Local(n) if lp.blocks.iter().any(|&b| {
            f.blocks[b].phis.iter().any(|q| &q.name == n)
                || f.blocks[b].insts.iter().any(|q| &q.name == n)
        })) {
            return None;
        }
        let max_lim = outside.max(f, lim, 0)?;
        let span = max_lim.checked_sub(min_init)?;
        let n = match below {
            true => span.div_ceil(step),
            false => span / step,
        };
        Some((n as usize).max(1))
    })
}

pub(crate) struct Outside<'a> {
    insts: HashMap<&'a str, &'a crate::llvm::Inst>,
    phis: HashMap<&'a str, &'a crate::llvm::Phi>,
}

impl<'a> Outside<'a> {
    fn of(f: &'a Function, lp: &Loop) -> Self {
        let out = f
            .blocks
            .iter()
            .enumerate()
            .filter(|(b, _)| !lp.blocks.contains(b));
        Self {
            insts: out
                .clone()
                .flat_map(|(_, b)| b.insts.iter().map(|i| (i.name.as_str(), i)))
                .collect(),
            phis: out
                .flat_map(|(_, b)| b.phis.iter().map(|p| (p.name.as_str(), p)))
                .collect(),
        }
    }

    fn min(&self, f: &Function, op: &Operand, depth: usize) -> Option<u32> {
        if depth > 16 {
            return None;
        }
        match op {
            Operand::Const(k) => Some(*k),
            Operand::Undef => None,
            Operand::Local(n) => {
                if f.slices.iter().any(|s| s.len == *n) {
                    return Some(0);
                }
                if let Some(p) = self.phis.get(n.as_str()) {
                    let mut lo = None;
                    for (inc, _) in &p.incoming {
                        let v = self.min(f, inc, depth + 1)?;
                        lo = Some(lo.map_or(v, |m: u32| m.min(v)));
                    }
                    return lo;
                }
                let inst = self.insts.get(n.as_str())?;
                match &inst.op {
                    Op::Bin(Bin::Add, a, b) => {
                        let hi =
                            self.max(f, a, depth + 1)?
                                .checked_add(self.max(f, b, depth + 1)?)?;
                        if inst.width <= 32 && hi > crate::ops::mask(inst.width) {
                            return None;
                        }
                        self.min(f, a, depth + 1)?
                            .checked_add(self.min(f, b, depth + 1)?)
                    }
                    Op::Bin(Bin::And, ..) => Some(0),
                    Op::Bin(Bin::Lshr, a, Operand::Const(k)) => {
                        Some(self.min(f, a, depth + 1)?.checked_shr(*k).unwrap_or(0))
                    }
                    Op::Zext(a) => self.min(f, a, depth + 1),
                    _ => None,
                }
            }
        }
    }

    fn max(&self, f: &Function, op: &Operand, depth: usize) -> Option<u32> {
        if depth > 16 {
            return None;
        }
        match op {
            Operand::Const(k) => Some(*k),
            Operand::Undef => None,
            Operand::Local(n) => {
                if let Some(s) = f.slices.iter().find(|s| s.len == *n) {
                    return Some(s.capacity);
                }
                if let Some(p) = self.phis.get(n.as_str()) {
                    let mut hi = None;
                    for (inc, _) in &p.incoming {
                        let v = self.max(f, inc, depth + 1)?;
                        hi = Some(hi.map_or(v, |m: u32| m.max(v)));
                    }
                    return hi;
                }
                match &self.insts.get(n.as_str())?.op {
                    Op::Bin(Bin::And, a, Operand::Const(m))
                    | Op::Bin(Bin::And, Operand::Const(m), a) => {
                        Some(crate::slice::max_and(self.max(f, a, depth + 1)?, *m))
                    }
                    Op::Bin(Bin::Lshr, a, Operand::Const(k)) => {
                        Some(self.max(f, a, depth + 1)?.checked_shr(*k).unwrap_or(0))
                    }
                    Op::Bin(Bin::Add, a, b) => {
                        self.max(f, a, depth + 1)?
                            .checked_add(self.max(f, b, depth + 1)?)
                    }
                    Op::Zext(a) => self.max(f, a, depth + 1),
                    Op::Intrinsic(Intrinsic::Umin, args) => {
                        let bounds = args.iter().map(|a| self.max(f, a, depth + 1));
                        bounds.flatten().min()
                    }
                    Op::Intrinsic(Intrinsic::Umax, args) => {
                        let bounds: Option<Vec<u32>> =
                            args.iter().map(|a| self.max(f, a, depth + 1)).collect();
                        bounds?.into_iter().max()
                    }
                    _ => None,
                }
            }
        }
    }
}
