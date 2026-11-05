//! The in-place loops of an unrolled function, summarized for the bound
//! lemma ([`crate::lift_marks::bound`], #198), and the even guards of the
//! shift loops ([`evens`], [`even_at_top`]) that [`crate::lift_loop`]
//! lifts as rotations. Trusted code, pinned by the `lift_loops` tests.
//!
//! [`crate::llvm_walk`] reads a function with no cycle. An unrolled
//! function may keep self-loops the lifter lifts in place; the bound
//! lemma reads each one as its summary: block `L` with no back edge, its
//! instructions, then `llvm.assume` that the branch leaves `L`, then a
//! branch to the exit. Its phis are read so:
//!
//! - **A shift loop**: `L`'s one phi `x` (32 bits) takes `lshr i32 x, 1`
//!   (a value of `L`) by the back edge, and `x` is even when `L` goes on
//!   ([`evens`]). The phi is renamed `x.in` (the entry edges' values
//!   only), and `x = lshr x.in, n` on a fresh parameter `n` with
//!   `range [0, 32)` comes first.
//! - **Any other self-loop**: each phi is `select p, w, poison` on fresh
//!   parameters `p` (`i1`) and `w`: any word, or poison.
//!
//! **Why it is sound.** A run that leaves `L` does so from some values of
//! its phis, where `L`'s instructions read them and the branch leaves:
//! the summary's run with those values (a free word or poison: any
//! value). For a shift loop, a run that leaves after `m` iterations
//! shifted a zero bit out at each of the first `m - 1` (each went on, so
//! `x` was even), so it leaves with `x = x.in >> (m - 1)`, `m - 1 < 32`:
//! `n = m - 1`. A run that never leaves `L` never goes past an unrolling.
//! The summary drops only the earlier iterations' preconditions, so its
//! runs include every run of the function: when none of them goes past an
//! unrolling, no run of the function does. A summary's new names (its
//! parameters, `x.in`, the exit condition) must be new to the function,
//! or the loop is left as it is.

use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Param, Range, Term};
use std::collections::HashSet;

/// `f` with every self-loop summarized (above). A self-loop whose
/// summary would take a name `f` already has is left (a cycle, which the
/// bound's encoding refuses).
pub fn summarized(f: &Func) -> Func {
    let taken: HashSet<&str> = f
        .params
        .iter()
        .map(|p| p.name.as_str())
        .chain(f.blocks.iter().flat_map(|b| {
            b.phis
                .iter()
                .map(|p| p.name.as_str())
                .chain(b.insts.iter().filter_map(|i| i.name.as_deref()))
        }))
        .collect();
    let mut g = f.clone();
    for b in 0..f.blocks.len() {
        let blk = &f.blocks[b];
        let Term::CondBr(c, t, e) = &blk.term else {
            continue;
        };
        let (on_true, exit) = match (*t == blk.label, *e == blk.label) {
            (true, false) => (true, e.clone()),
            (false, true) => (false, t.clone()),
            _ => continue,
        };
        let label = &blk.label;
        let leaves = format!("summary.exit.{label}");
        let (mut insts, mut phis, mut params) = (Vec::new(), blk.phis.clone(), Vec::new());
        if let Some(x) = shift(blk) {
            let (n, input) = (format!("summary.n.{label}"), format!("{x}.in"));
            params.push(param(&n, 32, Some(Range { lo: 0, hi: 32 })));
            phis[0].name = input.clone();
            phis[0].incoming.retain(|(_, l)| l != label);
            insts.push(bin("lshr", &x, 32, Arg::Local(input), Arg::Local(n)));
        } else {
            for p in phis.drain(..) {
                let w = format!("summary.w.{}", p.name);
                let q = format!("summary.p.{}", p.name);
                params.push(param(&w, p.width, None));
                params.push(param(&q, 1, None));
                insts.push(Ins {
                    name: Some(p.name.clone()),
                    width: p.width,
                    kind: Kind::Select(Arg::Local(q), Arg::Local(w), Arg::Poison),
                });
            }
        }
        // the summary's new names: its parameters, the renamed phi, the exit
        let renamed = phis
            .first()
            .map(|p| p.name.as_str())
            .filter(|n| !blk.phis.iter().any(|p| p.name == *n));
        let clash = params
            .iter()
            .map(|p| p.name.as_str())
            .chain([leaves.as_str()])
            .chain(renamed)
            .any(|n| taken.contains(n));
        if clash {
            continue;
        }
        g.params.extend(params);
        insts.extend(blk.insts.iter().cloned());
        // the branch leaves `L`: `c` when it goes on when `c` is false
        let leaves = if on_true {
            insts.push(bin("xor", &leaves, 1, c.clone(), Arg::Int(1)));
            Arg::Local(leaves)
        } else {
            c.clone()
        };
        insts.push(Ins {
            name: None,
            width: 0,
            kind: Kind::Assume(leaves),
        });
        g.blocks[b] = Blk {
            label: label.clone(),
            phis,
            insts,
            term: Term::Br(exit),
        };
    }
    g
}

/// A fresh `noundef` parameter.
fn param(name: &str, width: u32, range: Option<Range>) -> Param {
    Param {
        name: name.to_string(),
        width,
        noundef: true,
        range,
    }
}

/// `name = op a, b` on `width` bits, with no flags.
fn bin(op: &str, name: &str, width: u32, a: Arg, b: Arg) -> Ins {
    Ins {
        name: Some(name.to_string()),
        width,
        kind: Kind::Bin {
            op: op.to_string(),
            flags: Vec::new(),
            a,
            b,
        },
    }
}

/// Self-loop `blk` as a shift loop (above): its phi.
fn shift(blk: &Blk) -> Option<String> {
    let [phi] = blk.phis.as_slice() else {
        return None;
    };
    let x = &phi.name;
    let back: Vec<_> = phi
        .incoming
        .iter()
        .filter(|(_, l)| *l == blk.label)
        .collect();
    let [(Arg::Local(s), _)] = back[..] else {
        return None;
    };
    let def = blk.insts.iter().find(|i| i.name.as_deref() == Some(s));
    let shifts = matches!(def, Some(Ins { width: 32, kind: Kind::Bin { op, a: Arg::Local(a), b: Arg::Int(1), .. }, .. })
        if op == "lshr" && a == x);
    let even = evens(blk, &blk.label).contains(&Arg::Local(x.clone()));
    (phi.width == 32 && shifts && even).then(|| x.clone())
}

/// The values that are even when block `blk` branches to `to`: its
/// condition is `icmp eq (and w, 1), 0` (32 bits) and it goes to `to`
/// exactly when that is true (or `icmp ne`, when it is false), and `w`
/// is such a value, or `or x, y` of two; all values of `blk`. (Where the
/// low bit of `x | y` is 0, so are those of `x` and of `y`.)
pub(crate) fn evens(blk: &Blk, to: &str) -> Vec<Arg> {
    let Term::CondBr(Arg::Local(c), t, e) = &blk.term else {
        return Vec::new();
    };
    let def = |n: &str| blk.insts.iter().find(|i| i.name.as_deref() == Some(n));
    let Some(Kind::Icmp {
        pred,
        w: 32,
        a: Arg::Local(a),
        b: Arg::Int(0),
        ..
    }) = def(c).map(|i| &i.kind)
    else {
        return Vec::new();
    };
    let taken = matches!(
        (pred.as_str(), t == to, e == to),
        ("eq", true, false) | ("ne", false, true)
    );
    let w = match def(a) {
        Some(Ins {
            width: 32,
            kind:
                Kind::Bin {
                    op,
                    a: w,
                    b: Arg::Int(1),
                    ..
                }
                | Kind::Bin {
                    op,
                    a: Arg::Int(1),
                    b: w,
                    ..
                },
            ..
        }) if op == "and" => w,
        _ => return Vec::new(),
    };
    let Arg::Local(wn) = w else {
        return Vec::new();
    };
    match def(wn) {
        _ if !taken => Vec::new(),
        Some(Ins {
            width: 32,
            kind: Kind::Bin { op, a: x, b: y, .. },
            ..
        }) if op == "or" => vec![x.clone(), y.clone()],
        _ => vec![w.clone()],
    }
}

/// The phis of block `b` of `f` that are even at its top: each one's
/// value by every edge into `b` is even where that edge is taken
/// ([`evens`] of the edge's branch).
pub(crate) fn even_at_top(f: &Func, b: usize) -> Vec<String> {
    let blk = &f.blocks[b];
    blk.phis
        .iter()
        .filter(|p| {
            !p.incoming.is_empty()
                && p.incoming.iter().all(|(v, from)| {
                    f.blocks
                        .iter()
                        .find(|x| x.label == *from)
                        .is_some_and(|x| evens(x, &blk.label).contains(v))
                })
        })
        .map(|p| p.name.clone())
        .collect()
}
