//! The bound the lifter states on a loop it unrolls (`crate::unroll`):
//! the number of iterations it emits. The bound is the lifter's claim, not
//! a fact it proves: a run that needs more iterations stops with `SAssert`
//! (never a wrong word), and recant-smt's lift certificates prove that no
//! run that meets the preconditions needs more. Two rules give one, the
//! first that applies:
//!
//! 1. **A constant trip count.** The loop's control is a function of
//!    constants alone: its header's phis start at constants, and every
//!    branch of the loop reads only values computed from those. The loop is
//!    run on those values (each instruction's own expression,
//!    `crate::ops`, evaluated) until it exits, at most [`MAX_TRIPS`]
//!    iterations; the bound is the count.
//! 2. **A word shifted to zero.** A phi of the header that every back edge
//!    gives as itself shifted (`shl` or `lshr`) by a constant `k >= 1`:
//!    after `ceil(w / k)` iterations it is 0, so a loop that tests it for 0
//!    (before or after the shift) runs at most `ceil(w / k) + 1`
//!    iterations. Where several phis qualify, the least bound. The rule
//!    does not check that the loop tests the word: it is a guess, and a
//!    loop that runs longer (the fixture's `wrong_bound`) stops with
//!    `SAssert` there, and its lift certificate is refuted.
//!
//! Anything else has no bound the lifter can state, and the loop is
//! refused.

use crate::llvm::{Bin, Function, Op, Operand, Term};
use crate::ops::{self, Arg};
use crate::unroll::Loop;
use std::collections::HashMap;

/// The most iterations a constant trip count may have.
pub const MAX_TRIPS: usize = 64;

/// The bound on the iterations of loop `lp` of `f`, if a rule gives one.
pub(crate) fn bound(f: &Function, lp: &Loop) -> Option<usize> {
    trips(f, lp).or_else(|| shifted(f, lp))
}

/// Rule 1: the constant trip count.
fn trips(f: &Function, lp: &Loop) -> Option<usize> {
    let inside = |l: &str| {
        f.blocks
            .iter()
            .position(|b| b.label == l)
            .filter(|b| lp.blocks.contains(b))
    };
    let mut env: HashMap<&str, u32> = HashMap::new();
    let (mut cur, mut from): (usize, Option<&str>) = (lp.header, None);
    let mut count = 1;
    loop {
        let blk = &f.blocks[cur];
        let value = |env: &HashMap<&str, u32>, o: &Operand| match o {
            Operand::Const(k) => Some(*k),
            Operand::Undef => Some(0),
            Operand::Local(n) => env.get(n.as_str()).copied(),
        };
        // the phis take their incoming values at once
        let mut phis = Vec::new();
        for p in &blk.phis {
            let mut came = p.incoming.iter().filter(|(_, l)| match from {
                Some(fr) => l == fr,
                None => inside(l).is_none(),
            });
            let first = came.next().and_then(|(o, _)| value(&env, o));
            let agree = came.all(|(o, _)| value(&env, o) == first);
            phis.push((p.name.as_str(), first.filter(|_| agree)));
        }
        for (n, v) in phis {
            match v {
                Some(v) => drop(env.insert(n, v)),
                None => drop(env.remove(n)),
            }
        }
        for inst in &blk.insts {
            let args: Option<Vec<Arg>> = inst
                .op
                .operands()
                .into_iter()
                .map(|o| {
                    value(&env, o).map(|k| Arg {
                        e: ops::lit(k),
                        k: Some(k),
                    })
                })
                .collect();
            match args.and_then(|a| ops::eval(&ops::of(inst, &a)?)) {
                Some(v) => drop(env.insert(inst.name.as_str(), v)),
                None => drop(env.remove(inst.name.as_str())),
            }
        }
        let next = match &blk.term {
            Term::Br(l) => l,
            Term::CondBr(c, t, e) => match value(&env, c)? {
                0 => e,
                _ => t,
            },
            Term::Ret(_) | Term::Stop => return None,
        };
        let Some(n) = inside(next) else {
            return Some(count);
        };
        if n == lp.header {
            count += 1;
            if count > MAX_TRIPS {
                return None;
            }
        }
        (cur, from) = (n, Some(blk.label.as_str()));
    }
}

/// Rule 2: a header phi shifted to zero by every back edge.
fn shifted(f: &Function, lp: &Loop) -> Option<usize> {
    let def = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
    };
    let header = &f.blocks[lp.header];
    header
        .phis
        .iter()
        .filter_map(|p| {
            let mut ks = lp.latches.iter().map(|&l| {
                let (o, _) = p
                    .incoming
                    .iter()
                    .find(|(_, from)| *from == f.blocks[l].label)?;
                let Operand::Local(n) = o else { return None };
                match &def(n)?.op {
                    Op::Bin(Bin::Shl | Bin::Lshr, Operand::Local(x), Operand::Const(k))
                        if *x == p.name && *k >= 1 && *k < p.width =>
                    {
                        Some(*k)
                    }
                    _ => None,
                }
            });
            let k = ks.next()??;
            ks.all(|x| x == Some(k))
                .then(|| p.width.div_ceil(k) as usize + 1)
        })
        .min()
}
