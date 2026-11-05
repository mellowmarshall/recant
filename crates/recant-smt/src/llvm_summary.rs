//! The in-place shift loops of an unrolled function, summarized for the
//! bound lemma ([`crate::lift_marks::bound`], #198). Trusted code, pinned
//! by the `lift_loops` tests.
//!
//! [`crate::llvm_walk`] reads a function with no cycle. An unrolled
//! function may keep self-loops the lifter lifts in place
//! ([`crate::lift_loop`]); the bound lemma reads each one of this shape
//! as its summary, and refuses any other (the cycle stays):
//!
//! - **The shape.** Block `L` jumps to itself; its one phi `x` (32 bits)
//!   takes `s = lshr i32 x, 1` (a value of `L`) by the back edge, and `L`
//!   goes on exactly when `x & 1 == 0` (the branch's condition is
//!   `icmp eq (and x, 1), 0` going on when true, or `icmp ne` going on
//!   when false).
//! - **The summary.** `L` with its phi renamed `x.in` (the entry edges'
//!   values only), then `x = lshr x.in, n` on a fresh parameter `n` with
//!   `range [0, 32)`, then `L`'s instructions, then `llvm.assume` of the
//!   exit condition, and a branch to the exit.
//!
//! **Why it is sound.** A run that leaves `L` after `m` iterations shifted
//! a zero bit out at each of the first `m - 1`, so it leaves with
//! `x = x.in >> (m - 1)`, `m - 1 < 32`, where the exit condition holds and
//! `L`'s instructions read that `x`: the summary's run with
//! `n = m - 1`, which meets the assume, and the run after `L` is the same.
//! A run that never leaves `L` never goes past an unrolling. The summary
//! drops only the earlier iterations' preconditions, so its runs include
//! every run of the function: when none of them goes past an unrolling,
//! no run of the function does.

use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Param, Range, Term};

/// `f` with every self-loop of the shape above summarized; any other
/// self-loop is left (a cycle, which the bound's encoding refuses).
pub fn summarized(f: &Func) -> Func {
    let mut g = f.clone();
    for b in 0..f.blocks.len() {
        let Some((x, on_true, exit)) = shape(f, b) else {
            continue;
        };
        let blk = &mut g.blocks[b];
        let label = blk.label.clone();
        let n = format!("summary.n.{label}");
        let input = format!("{x}.in");
        g.params.push(Param {
            name: n.clone(),
            width: 32,
            noundef: true,
            range: Some(Range { lo: 0, hi: 32 }),
        });
        let phi = &mut blk.phis[0];
        phi.name = input.clone();
        phi.incoming.retain(|(_, l)| *l != label);
        let shift = Ins {
            name: Some(x.clone()),
            width: 32,
            kind: Kind::Bin {
                op: "lshr".into(),
                flags: Vec::new(),
                a: Arg::Local(input),
                b: Arg::Local(n),
            },
        };
        blk.insts.insert(0, shift);
        let Term::CondBr(c, ..) = blk.term.clone() else {
            continue;
        };
        // the exit condition: `c` when the loop goes on when it is false
        let exits = if on_true {
            let e = format!("summary.exit.{label}");
            blk.insts.push(Ins {
                name: Some(e.clone()),
                width: 1,
                kind: Kind::Bin {
                    op: "xor".into(),
                    flags: Vec::new(),
                    a: c,
                    b: Arg::Int(1),
                },
            });
            Arg::Local(e)
        } else {
            c
        };
        blk.insts.push(Ins {
            name: None,
            width: 0,
            kind: Kind::Assume(exits),
        });
        blk.term = Term::Br(exit);
    }
    g
}

/// Block `b` of `f` as a shift loop of the shape above: its phi, whether
/// it goes on when the condition is true, and the exit's label.
fn shape(f: &Func, b: usize) -> Option<(String, bool, String)> {
    let blk = &f.blocks[b];
    let [phi] = blk.phis.as_slice() else {
        return None;
    };
    let Term::CondBr(Arg::Local(_), t, e) = &blk.term else {
        return None;
    };
    let (on_true, exit) = match (*t == blk.label, *e == blk.label) {
        (true, false) => (true, e.clone()),
        (false, true) => (false, t.clone()),
        _ => return None,
    };
    let def = |n: &str| blk.insts.iter().find(|i| i.name.as_deref() == Some(n));
    let x = &phi.name;
    let back = phi.incoming.iter().filter(|(_, l)| *l == blk.label);
    let [(Arg::Local(s), _)] = back.collect::<Vec<_>>()[..] else {
        return None;
    };
    let shifts = matches!(def(s), Some(Ins { width: 32, kind: Kind::Bin { op, a: Arg::Local(a), b: Arg::Int(1), .. }, .. })
        if op == "lshr" && a == x);
    let even = goes_on_while_even(blk, x) == Some(on_true);
    (phi.width == 32 && shifts && even).then(|| (x.clone(), on_true, exit))
}

/// Does block `blk` go on exactly while `u & 1 == 0`? Its branch's
/// condition is `icmp eq (and u, 1), 0` (`Some(true)`: it goes on when
/// the condition is true) or `icmp ne (and u, 1), 0` (`Some(false)`), on
/// 32 bits, both values of `blk`; else `None`. (The branch's arms are the
/// caller's to match.)
pub(crate) fn goes_on_while_even(blk: &Blk, u: &str) -> Option<bool> {
    let Term::CondBr(Arg::Local(c), ..) = &blk.term else {
        return None;
    };
    let def = |n: &str| blk.insts.iter().find(|i| i.name.as_deref() == Some(n));
    let one = |p: &Arg, q: &Arg| *p == Arg::Local(u.to_string()) && *q == Arg::Int(1);
    let Some(Kind::Icmp {
        pred,
        w: 32,
        a: Arg::Local(a),
        b: Arg::Int(0),
        ..
    }) = def(c).map(|i| &i.kind)
    else {
        return None;
    };
    let and = matches!(def(a), Some(Ins { width: 32, kind: Kind::Bin { op, a: p, b: q, .. }, .. })
        if op == "and" && (one(p, q) || one(q, p)));
    match pred.as_str() {
        "eq" if and => Some(true),
        "ne" if and => Some(false),
        _ => None,
    }
}
