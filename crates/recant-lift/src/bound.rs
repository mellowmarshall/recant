//! The bound the lifter states on a loop it unrolls (`crate::unroll`):
//! the number of iterations it emits. The bound is the lifter's claim, not
//! a fact it proves: a run that needs more iterations stops with `SAssert`
//! (never a wrong word), and recant-smt's lift certificates prove that no
//! run that meets the preconditions needs more. Six rules give one, the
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
//! 3. **A word an inner loop shifts to zero.** A loop with a loop inside
//!    it (`crate::unroll`: the outer loop is unrolled first), where a phi
//!    of the inner loop's header that rule 2 bounds by `n` takes, from the
//!    outer loop, a phi of the outer loop's header: every outer iteration
//!    shifts that word, so the guess is `n` outer iterations as well. It
//!    is a guess as rule 2 is (Stein's binary GCD, the suite's `gcd`, runs
//!    at most 32 outer iterations on 32-bit words); the lift certificate's
//!    bound lemma decides it.
//!
//! 4. **A Newton step for the integer square root.** A phi `g` of the
//!    header (of width `w`) that every back edge gives as
//!    `(x / g + g) >> 1` (`udiv`, `add` in either order, `lshr` by 1),
//!    with `x` a value from outside the loop. From a first guess within
//!    a factor 2 of the root (1 correct bit), each step doubles the
//!    correct bits, so the root's `w / 2` bits take `log2(w / 2)` steps,
//!    and one more iteration sees no decrease: the guess is
//!    `log2(w / 2) + 1` iterations (5 for 32 bits, the suite's
//!    `isqrt_newton`, counted by machine on every input in #240). The
//!    rule reads neither the first guess nor the loop's exit test: it is
//!    a guess as rules 2 and 3 are, and the bound lemma decides it. It
//!    also proposes the error level at each header entry ([`Steps`],
//!    #241), which the checker proves one step at a time.
//!
//! 5. **A Euclid step.** Two phis `u`, `v` of the header that every back
//!    edge gives as `v` and `u % v` (`urem`): Euclid's algorithm, whose
//!    remainder steps on `w`-bit words are at most `n - 1` for `F(n)` the
//!    largest Fibonacci number below `2^w` (Lamé; 46 for 32 bits, at the
//!    pair `(F(46), F(47))`). Each iteration takes one remainder, so the
//!    guess is `n - 1` iterations. It is a guess, and the bound lemma
//!    decides it. It also proposes the Fibonacci level at each header
//!    entry counted from the last ([`Steps::Euclid`], #243), which the
//!    checker proves one step at a time, backward.
//!
//! 6. **A counter up to a slice length.** A header phi `p` whose entry
//!    edges from outside the loop give a constant `init`, with one latch
//!    whose back edge gives `next = add p, step` (`step >= 1`) and whose
//!    branch leaves the loop when `next == lim`, `lim` a value from
//!    outside the loop bounded by `M >= init + step` under [`Function::slices`]:
//!    the guess is `(M - init) / step` iterations (`crc32::checksum`,
//!    `crc32::checksum_table`, #471), and the bound lemma decides it.
//!
//! Anything else has no bound the lifter can state, and the loop is
//! refused.

use crate::llvm::{Bin, Div, Function, Op, Operand, Pred, Term};
use crate::ops::{self, Arg};
use crate::unroll::Loop;
use std::collections::HashMap;

/// The most iterations a constant trip count may have.
pub const MAX_TRIPS: usize = 64;

/// The per-iteration facts a rule proposes for its bound (#241), checked
/// by recant-smt's `lift_steps` one step at a time: untrusted, as the
/// count is (a wrong proposal is not proved, and the whole bound lemma
/// decides the count then).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Steps {
    /// Rule 4: header phi `g` steps toward the integer square root `r` of
    /// `x`. Its level at the `k`-th header entry: `Some(c)` for `r <= g`
    /// and `2^c * (g - r - 1) <= r`, `None` for `g = r`. From the first
    /// guess's level 2, each step gives `2c + 1` (the error squares, the
    /// module doc's rule 4), until `c >= w / 2` bounds the error by 1;
    /// one more step reaches `g = r`, and the loop leaves there.
    Newton {
        /// The header phi.
        g: String,
        /// The value whose root it is.
        x: String,
        /// The level at each header entry, one per iteration.
        levels: Vec<Option<u32>>,
    },
    /// Rule 5: header phis `u`, `v` that each back edge gives as `v` and
    /// `u % v`. The level `(b, a)` is `v >= b`, and `u >= a` where
    /// `u > v`; the `j`-th level holds at the `j`-th header entry counted
    /// from the last: `(F(j + 1), F(j + 2))`, `F` the Fibonacci numbers
    /// (`F(1) = F(2) = 1`). A step that takes the back edge from `(u, v)`
    /// to `(v, u % v)` raises the level by one Fibonacci step (`u >= v +
    /// u % v`), and the first level holds at every entry (`v != 0`).
    Euclid {
        /// The header phi of the dividend.
        u: String,
        /// The header phi of the divisor.
        v: String,
        /// The level `(b, a)` of the `j`-th entry from the last, `j` = 1
        /// to one per iteration.
        levels: Vec<(u128, u128)>,
    },
}

/// The bound on the iterations of loop `lp` of `f`, if a rule gives one,
/// with the steps it proposes.
pub(crate) fn bound(f: &Function, lp: &Loop) -> Option<(usize, Option<Steps>)> {
    trips(f, lp)
        .or_else(|| shifted(f, lp).map(|(_, n)| n).min())
        .or_else(|| inner(f, lp))
        .map(|n| (n, None))
        .or_else(|| newton(f, lp).map(|s| (levels(&s), Some(s))))
        .or_else(|| euclid(f, lp).map(|s| (levels(&s), Some(s))))
        .or_else(|| counted(f, lp).map(|n| (n, None)))
}

/// The iterations the steps `s` give: one per level.
fn levels(s: &Steps) -> usize {
    match s {
        Steps::Newton { levels, .. } => levels.len(),
        Steps::Euclid { levels, .. } => levels.len(),
    }
}

/// The Newton levels of a `w`-bit word ([`Steps::Newton`]).
fn newton_levels(w: u32) -> Vec<Option<u32>> {
    let mut c = 2;
    let mut out = vec![Some(c)];
    while c < w / 2 {
        c = 2 * c + 1;
        out.push(Some(c));
    }
    out.push(None);
    out
}

/// Rule 5: a header phi pair each back edge gives as a Euclid step, with
/// its levels.
fn euclid(f: &Function, lp: &Loop) -> Option<Steps> {
    let header = &f.blocks[lp.header];
    let from = |p: &crate::llvm::Phi, l: usize| {
        p.incoming
            .iter()
            .find(|(_, from)| *from == f.blocks[l].label)
            .map(|(o, _)| o.clone())
    };
    let rem = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
            .map(|i| i.op.clone())
    };
    let step = |u: &crate::llvm::Phi, v: &crate::llvm::Phi| {
        let (pu, pv) = (
            Operand::Local(u.name.clone()),
            Operand::Local(v.name.clone()),
        );
        u.width == v.width
            && !lp.latches.is_empty()
            && lp.latches.iter().all(|&l| {
                from(u, l) == Some(pv.clone())
                    && matches!(from(v, l), Some(Operand::Local(r))
                        if rem(&r) == Some(Op::Div(Div::Urem, pu.clone(), pv.clone())))
            })
    };
    let (u, v) = header.phis.iter().find_map(|u| {
        header
            .phis
            .iter()
            .find(|v| v.name != u.name && step(u, v))
            .map(|v| (u, v))
    })?;
    let n = lame(v.width)?;
    Some(Steps::Euclid {
        u: u.name.clone(),
        v: v.name.clone(),
        levels: fib_levels(n),
    })
}

/// Lamé's bound on Euclid's remainder steps on `w`-bit words: `n - 1` for
/// `F(n)` the largest Fibonacci number below `2^w`; `None` (no bound, so
/// the loop's refusal) for a word too wide to count in.
fn lame(w: u32) -> Option<usize> {
    let top = 1u128.checked_shl(w).filter(|_| w < 127)?;
    let (mut a, mut b, mut n) = (0u128, 1u128, 1usize);
    while a + b < top {
        (a, b, n) = (b, a + b, n + 1);
    }
    Some(n - 1)
}

/// The Euclid levels of `n` header entries ([`Steps::Euclid`]): the
/// `j`-th is `(F(j + 1), F(j + 2))`.
fn fib_levels(n: usize) -> Vec<(u128, u128)> {
    let (mut b, mut a) = (1u128, 2u128);
    let mut out = Vec::new();
    for _ in 0..n {
        out.push((b, a));
        (b, a) = (a, a + b);
    }
    out
}

/// Rule 4: a header phi each back edge gives as a Newton step for its
/// square root, with its levels.
fn newton(f: &Function, lp: &Loop) -> Option<Steps> {
    let def = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
    };
    let local = |o: &Operand| match o {
        Operand::Local(n) => Some(n.clone()),
        _ => None,
    };
    // a phi of the loop: not the same in every iteration
    let phi = |n: &str| {
        lp.blocks
            .iter()
            .any(|&b| f.blocks[b].phis.iter().any(|p| p.name == n))
    };
    let header = &f.blocks[lp.header];
    header
        .phis
        .iter()
        .filter(|p| p.width >= 4 && p.width.is_power_of_two() && !lp.latches.is_empty())
        .find_map(|p| {
            let g = Operand::Local(p.name.clone());
            let mut root = None;
            let all = lp.latches.iter().all(|&l| {
                let step = p
                    .incoming
                    .iter()
                    .find(|(_, from)| *from == f.blocks[l].label)
                    .and_then(|(o, _)| def(&local(o)?));
                let Some(Op::Bin(Bin::Lshr, Operand::Local(sum), Operand::Const(1))) =
                    step.map(|i| &i.op)
                else {
                    return false;
                };
                let Some(Op::Bin(Bin::Add, a, b)) = def(sum).map(|i| &i.op) else {
                    return false;
                };
                let quotient = |q: &Operand| {
                    local(q).and_then(|q| def(&q)).is_some_and(|i| match &i.op {
                        Op::Div(Div::Udiv, Operand::Local(x), d) => {
                            *d == g && def(x).is_none() && !phi(x)
                        }
                        _ => false,
                    })
                };
                let q = match (a, b) {
                    (q, s) | (s, q) if *s == g && quotient(q) => q,
                    _ => return false,
                };
                let x = local(q).and_then(|q| def(&q)).and_then(|i| match &i.op {
                    Op::Div(Div::Udiv, Operand::Local(x), _) => Some(x.clone()),
                    _ => None,
                });
                // every back edge divides the same value
                x.is_some() && root.get_or_insert(x.clone()) == &x
            });
            let x = root.flatten()?;
            all.then(|| Steps::Newton {
                g: p.name.clone(),
                x,
                levels: newton_levels(p.width),
            })
        })
}

/// Rule 3: an inner loop's rule-2 word, carried by the outer loop `lp`.
fn inner(f: &Function, lp: &Loop) -> Option<usize> {
    let head = &f.blocks[lp.header];
    let carried =
        |o: &Operand| matches!(o, Operand::Local(n) if head.phis.iter().any(|p| p.name == *n));
    crate::unroll::loops(f)
        .ok()?
        .into_iter()
        .filter(|l| l.header != lp.header && lp.blocks.contains(&l.header))
        .flat_map(|l| {
            let blk = &f.blocks[l.header];
            shifted(f, &l)
                .filter(|(p, _)| {
                    blk.phis[*p].incoming.iter().any(|(o, from)| {
                        let outside = f
                            .blocks
                            .iter()
                            .position(|b| b.label == *from)
                            .is_some_and(|b| !l.blocks.contains(&b));
                        outside && carried(o)
                    })
                })
                .map(|(_, n)| n)
                .collect::<Vec<_>>()
        })
        .min()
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

/// Rule 2: each header phi (by index) shifted to zero by every back
/// edge, with its bound.
fn shifted<'a>(f: &'a Function, lp: &'a Loop) -> impl Iterator<Item = (usize, usize)> + 'a {
    let def = |n: &str| {
        lp.blocks
            .iter()
            .flat_map(|&b| &f.blocks[b].insts)
            .find(|i| i.name == n)
    };
    let header = &f.blocks[lp.header];
    header.phis.iter().enumerate().filter_map(move |(i, p)| {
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
            .then(|| (i, p.width.div_ceil(k) as usize + 1))
    })
}

/// Rule 6: a header phi stepped by a positive constant up to a slice-bounded limit.
fn counted(f: &Function, lp: &Loop) -> Option<usize> {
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
    let leaves_eq = match pred {
        Pred::Eq => !inside(t) && e == head_lbl,
        Pred::Ne => t == head_lbl && !inside(e),
        _ => false,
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
            (n, lim) | (lim, n) if *n == next_op => lim,
            _ => return None,
        };
        if matches!(lim, Operand::Local(n) if lp.blocks.iter().any(|&b| {
            f.blocks[b].phis.iter().any(|q| &q.name == n)
                || f.blocks[b].insts.iter().any(|q| &q.name == n)
        })) {
            return None;
        }
        let max_lim = outside.max(f, lim, 0)?;
        (max_lim >= min_init).then(|| (((max_lim - min_init) / step) as usize).max(1))
    })
}

struct Outside<'a> {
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
                    _ => None,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// 46 steps for 32 bits (`(F(46), F(47))`), 92 for 64 bits, none past
    /// the counter's width.
    #[test]
    fn lames_bound_by_width() {
        assert_eq!(super::lame(32), Some(46));
        assert_eq!(super::lame(64), Some(92));
        assert_eq!(super::lame(127), None);
        assert_eq!(super::lame(200), None);
    }

    /// The Euclid levels: `(F(j + 1), F(j + 2))` at the `j`-th entry from
    /// the last, to `(F(47), F(48))` for 32 bits' 46 entries.
    #[test]
    fn euclid_levels_are_fibonacci() {
        let l = super::fib_levels(46);
        assert_eq!(l[..3], [(1, 2), (2, 3), (3, 5)]);
        assert_eq!(l[45], (2_971_215_073, 4_807_526_976));
        assert!(l.windows(2).all(|p| p[1] == (p[0].1, p[0].0 + p[0].1)));
    }

    /// The Newton levels: 5 entries for 32 bits (#240's count), each one
    /// more step for twice the width.
    #[test]
    fn newton_levels_by_width() {
        use super::newton_levels as l;
        assert_eq!(l(32), [Some(2), Some(5), Some(11), Some(23), None]);
        assert_eq!(l(8).len(), 3);
        assert_eq!(l(16).len(), 4);
        assert_eq!(l(64).len(), 6);
    }
}
