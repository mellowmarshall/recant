//! A whole-run pass cap across a function's in-place loops (#470): Stein's
//! binary GCD (`gcd`), whose 35 loops have single-loop counts adding to
//! 588, runs at most 95 passes in all on one run.
//!
//! Let `len(x) = floor(log2(x)) + 1` in `1..=w` for a `w`-bit word `x != 0`.
//! Across `gcd`'s loops, `passes + len(a) + len(b)` steps by at most 1 per
//! outer iteration, no matter how many passes an inner shift loop takes:
//! - After the two-word loop (`bb6`, `k` passes shifting two non-zero
//!   `w`-bit words right by `k`, or 0 passes when bypassed), both words
//!   are non-zero and of bit-length at most `w - k`, so
//!   `passes + len(u0) + len(v0) <= k + 2*(w - k) <= 2*w` (64).
//! - After `bb8` (`p >= 1` passes shifting `u0` by `p - 1`), `len(u)`
//!   drops by `p - 1`, so `passes + len(u) + len(v0) <= 2*w + 1` (65),
//!   and likewise after `bb11~0` on `v0`, `<= 2*w + 2` (66).
//! - At copy `j >= 1` (`bb11~j`), `a_j = umin(a, b) >= 1` and `b_j` is
//!   `(umax(a, b) - umin(a, b)) >> (p_j - 1) >= 1` (`p_j >= 1` passes).
//!   Since `M - m < M < 2^len(M)`, `b_j < 2^(len(M) - (p_j - 1))`, so
//!   `len(a_j) + len(b_j) <= len(a) + len(b) - (p_j - 1)` and
//!   `passes + len(a_j) + len(b_j) <= 2*w + 2 + j`.
//!
//! With `K` active reduction copies (`j = 0..=K`, `K = 31` on 32-bit `gcd`)
//! followed by a 0-pass copy (`bb11~32`, `s <= 2`), every exit has
//! `len(a_j) + len(b_j) >= 2`, so `passes <= 2*w + K` (95). Each [`Step`]
//! unrolls one loop, and recant-smt's `lift_trips` proves each step from
//! the one before it, then the whole-run cap from the steps.

use super::bits::{one, step, word};
use super::odd::{looped, words};
use super::{Count, Form, Step, Trip, Whole};
use crate::llvm::{Block, Function, Operand, Term};
use std::collections::HashSet;

/// The whole-run pass cap of `f` over `trips`, when `f` has the module
/// doc's reduction form and `trips` bounds every in-place loop of `f`.
pub(super) fn state(f: &Function, trips: &[Trip]) -> Option<Whole> {
    if trips.is_empty() {
        return None;
    }
    let mut seen = HashSet::new();
    let mut counts = Vec::with_capacity(trips.len());
    for t in trips {
        if !seen.insert(t.block.as_str()) {
            return None;
        }
        counts.push((t.block.as_str(), t.counter, t.passes.as_ref().ok()?));
    }
    let all_loops: HashSet<&str> = f
        .blocks
        .iter()
        .filter(|b| looped(b))
        .map(|b| b.label.as_str())
        .collect();
    if all_loops != seen {
        return None;
    }
    let zero_blocks: HashSet<&str> = counts
        .iter()
        .filter(|(_, _, c)| c.n == 0)
        .map(|(b, _, _)| *b)
        .collect();
    // the 0-pass tail copy whose sum chain names all active copies 0..=K
    let sums = counts
        .iter()
        .filter(|(_, _, c)| c.n == 0)
        .filter_map(|(_, _, c)| match &c.form {
            Form::Odd { sums, .. } if sums.len() >= 2 => Some(sums),
            _ => None,
        })
        .min_by_key(|s| s.len())?;
    let last_k = sums.len() - 1;
    let trip_of = |label: &str| -> Option<&Count> {
        counts
            .iter()
            .find(|(b, _, _)| *b == label)
            .map(|(_, _, c)| *c)
    };

    let (blk_v0, v0_start) = word(f, &sums[0].b)?;
    let Operand::Local(v0_in) = v0_start else {
        return None;
    };
    let c_v0 = trip_of(&blk_v0.label).filter(|c| c.n >= 1)?;
    let w = words(blk_v0)
        .into_iter()
        .find(|x| x.phi == sums[0].b)?
        .width;
    if !(1..=32).contains(&w) || !w.is_power_of_two() {
        return None;
    }

    let a0 = Operand::Local(sums[0].a.clone());
    let u1 = one(f, &a0)?;
    let (blk_u, u0_start) = word(f, u1)?;
    if blk_u.label == blk_v0.label {
        return None;
    }
    let c_u = trip_of(&blk_u.label).filter(|c| c.n >= 1)?;
    let uw = words(blk_u).into_iter().find(|x| x.phi == u1)?.width;
    if uw != w {
        return None;
    }
    let at_u = exit_of(blk_u)?;
    if !defined(f, &sums[0].a, w) || !defined(f, v0_in, w) {
        return None;
    }

    let (u_lcssa, v_lcssa) = (one(f, u0_start)?, one(f, v0_start)?);
    let (join_label, blk_even, n_even) = even_prefix(f, &counts, u_lcssa, v_lcssa, w)?;

    let mut active = vec![
        blk_even.to_string(),
        blk_u.label.clone(),
        blk_v0.label.clone(),
    ];
    let to_usize = |n: u64| usize::try_from(n).ok();
    let mut steps = vec![
        Step {
            a: u_lcssa.to_string(),
            b: v_lcssa.to_string(),
            at: join_label.to_string(),
            width: w,
            c: 2 * w,
            unroll: (blk_even.to_string(), to_usize(n_even)?),
            from_prev: false,
        },
        Step {
            a: sums[0].a.clone(),
            b: v0_in.clone(),
            at: at_u.to_string(),
            width: w,
            c: 2 * w + 1,
            unroll: (blk_u.label.clone(), to_usize(c_u.n)?),
            from_prev: true,
        },
        Step {
            a: sums[0].a.clone(),
            b: sums[0].b.clone(),
            at: sums[0].at.clone(),
            width: w,
            c: 2 * w + 2,
            unroll: (blk_v0.label.clone(), to_usize(c_v0.n)?),
            from_prev: true,
        },
    ];

    for j in 1..=last_k {
        let cur = &sums[j];
        let prev = &sums[j - 1];
        let cur_a = Operand::Local(cur.a.clone());
        let (_, x, y) = step(f, &cur_a, &cur.b)?;
        let (pa, pb) = (
            Operand::Local(prev.a.clone()),
            Operand::Local(prev.b.clone()),
        );
        if !((*x == pa && *y == pb) || (*x == pb && *y == pa)) {
            return None;
        }
        let (blk_vj, _) = word(f, &cur.b)?;
        let c_vj = trip_of(&blk_vj.label).filter(|c| c.n >= 1)?;
        let vjw = words(blk_vj).into_iter().find(|x| x.phi == cur.b)?.width;
        if vjw != w || !defined(f, &cur.a, w) || !defined(f, &cur.b, w) {
            return None;
        }
        active.push(blk_vj.label.clone());
        steps.push(Step {
            a: cur.a.clone(),
            b: cur.b.clone(),
            at: cur.at.clone(),
            width: w,
            c: 2 * w + 2 + u32::try_from(j).ok()?,
            unroll: (blk_vj.label.clone(), to_usize(c_vj.n)?),
            from_prev: true,
        });
    }

    let active_set: HashSet<&str> = active.iter().map(String::as_str).collect();
    if active_set.len() != active.len()
        || active_set.iter().any(|b| zero_blocks.contains(b))
        || active_set.len() + zero_blocks.len() != trips.len()
    {
        return None;
    }

    let entry = &f.blocks.first()?.label;
    if !segment_ok(f, entry, join_label, blk_even, &zero_blocks)
        || !segment_ok(f, join_label, at_u, &blk_u.label, &zero_blocks)
        || !segment_ok(f, at_u, &sums[0].at, &blk_v0.label, &zero_blocks)
    {
        return None;
    }
    for j in 1..=last_k {
        if !segment_ok(
            f,
            &sums[j - 1].at,
            &sums[j].at,
            &steps[2 + j].unroll.0,
            &zero_blocks,
        ) {
            return None;
        }
    }
    if !tail_ok(f, &sums[last_k].at, &zero_blocks) {
        return None;
    }

    Some(Whole {
        n: u64::from(2 * w + u32::try_from(last_k).ok()?),
        blocks: trips.iter().map(|t| t.block.clone()).collect(),
        counters: trips.iter().map(|t| t.counter).collect(),
        steps,
    })
}

/// Join block `join` where `(u_lcssa, v_lcssa)` merge the raw starts and
/// the shifted words of a two-word `OddOr` loop: `(join, loop_label, n)`.
fn even_prefix<'a>(
    f: &'a Function,
    counts: &[(&'a str, usize, &'a Count)],
    u_lcssa: &str,
    v_lcssa: &str,
    w: u32,
) -> Option<(&'a str, &'a str, u64)> {
    let join = f
        .blocks
        .iter()
        .filter(|b| !looped(b))
        .find(|b| b.phis.iter().any(|p| p.name == u_lcssa))?;
    let up = join
        .phis
        .iter()
        .find(|p| p.name == u_lcssa && p.width == w)?;
    let vp = join
        .phis
        .iter()
        .find(|p| p.name == v_lcssa && p.width == w)?;
    let [(u0, f0), (u1, f1)] = up.incoming.as_slice() else {
        return None;
    };
    let v_from = |lbl: &str| vp.incoming.iter().find(|(_, l)| l == lbl).map(|(v, _)| v);
    if vp.incoming.len() != 2 {
        return None;
    }
    let (v0, v1) = (v_from(f0)?, v_from(f1)?);
    for &(lbl, _, c) in counts {
        let Form::OddOr { .. } = &c.form else {
            continue;
        };
        if c.n == 0 {
            continue;
        }
        let blk = f.blocks.iter().find(|b| b.label == lbl)?;
        let ws = words(blk);
        let [w0, w1] = ws.as_slice() else { continue };
        if w0.width != w || w1.width != w {
            continue;
        }
        for ((ur, vr), (us, vs)) in [((u0, v0), (u1, v1)), ((u1, v1), (u0, v0))] {
            let un = one(f, us);
            let vn = one(f, vs);
            let fwd =
                ur == w0.start && vr == w1.start && un == Some(w0.next) && vn == Some(w1.next);
            let rev =
                ur == w1.start && vr == w0.start && un == Some(w1.next) && vn == Some(w0.next);
            if fwd || rev {
                return Some((&join.label, lbl, c.n));
            }
        }
    }
    None
}

/// The exit block of self-loop `blk`.
fn exit_of(blk: &Block) -> Option<&str> {
    match &blk.term {
        Term::CondBr(_, t, e) if t == &blk.label && e != &blk.label => Some(e),
        Term::CondBr(_, t, e) if e == &blk.label && t != &blk.label => Some(t),
        _ => None,
    }
}

/// Whether `name` is defined in `f` with width `w`.
fn defined(f: &Function, name: &str, w: u32) -> bool {
    f.params.iter().any(|(n, pw)| n == name && *pw == w)
        || f.blocks.iter().any(|b| {
            b.phis.iter().any(|p| p.name == name && p.width == w)
                || b.insts.iter().any(|i| i.name == name && i.width == w)
        })
}

/// The branch targets of `b`.
fn succ(b: &Block) -> Vec<&str> {
    match &b.term {
        Term::Br(t) => vec![t],
        Term::CondBr(_, t, e) => vec![t, e],
        Term::Ret(_) | Term::Stop => vec![],
    }
}

/// From `from` stopping at `stop_at` (ignoring `zero_blocks`), the only
/// in-place loop reached is `allowed`, and no path from `allowed` returns
/// without passing `stop_at`.
fn segment_ok(
    f: &Function,
    from: &str,
    stop_at: &str,
    allowed: &str,
    zero_blocks: &HashSet<&str>,
) -> bool {
    let walk = |start: &str| -> Option<Vec<&Block>> {
        let mut seen = HashSet::new();
        let mut stack = vec![start];
        let mut out = Vec::new();
        while let Some(lbl) = stack.pop() {
            if zero_blocks.contains(lbl) || !seen.insert(lbl) {
                continue;
            }
            let b = f.blocks.iter().find(|b| b.label == lbl)?;
            out.push(b);
            if lbl != stop_at {
                stack.extend(succ(b));
            }
        }
        Some(out)
    };
    let Some(reached) = walk(from) else {
        return false;
    };
    if reached
        .iter()
        .any(|b| b.label != stop_at && looped(b) && b.label != allowed)
    {
        return false;
    }
    let Some(from_loop) = walk(allowed) else {
        return false;
    };
    !from_loop
        .iter()
        .any(|b| b.label != stop_at && matches!(b.term, Term::Ret(_)))
}

/// From `from` (ignoring `zero_blocks`), no in-place loop is reached.
fn tail_ok(f: &Function, from: &str, zero_blocks: &HashSet<&str>) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![from];
    while let Some(lbl) = stack.pop() {
        if zero_blocks.contains(lbl) || !seen.insert(lbl) {
            continue;
        }
        let Some(b) = f.blocks.iter().find(|b| b.label == lbl) else {
            return false;
        };
        if looped(b) {
            return false;
        }
        stack.extend(succ(b));
    }
    true
}
