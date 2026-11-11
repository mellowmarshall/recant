//! A bound of a one-word shift loop's start (#455, #463): `gcd`'s copies
//! of `bb11` from the second on start from the difference of two words,
//! and the sum of those two words at least halves from each copy to the
//! next. A one-word loop (`odd`) passes `tz(s) + 1` times from a start
//! `s` that is not 0, so at most `m` times when `s <u 2^m`.
//!
//! [`bits`] gives a bound `m` (the start is below `2^m`) from the
//! start's definition only. It reads a phi with one incoming value as
//! that value (`%v.sroa.0.1.ph~k`, in the lifter's unrolling), and then:
//! - **`sub (umax a, b), (umin a, b)`** (`%14~k`): `|a - b|`, at most the
//!   greater of `a` and `b`, so below `2^s` when `a + b < 2^s` (a fact
//!   of [`facts`]), and 0 (`m = 0`: below `2^0`, so no run enters the
//!   loop, #470) when `s <= 2` (`a + b < 4` with `a` and `b` odd gives
//!   `a = b = 1`);
//! - anything else: its width.
//!
//! [`facts`] gives `a + b < 2^s` (a sum with no wrap) where `b`'s loop
//! has left, with `a` and `b` odd ([`odd`]), and `b` the word of a
//! one-word loop. `s` is `w + 1` (two words of width `w`), or one less
//! than the fact before, by the step of `gcd`'s outer loop:
//! - **`a` is `umin x, y` and `b` the word of a one-word loop whose start
//!   is `sub (umax x, y), a`**, with the fact `x + y < 2^s'` (`x` and `y`
//!   odd): `x - y` is even, so the loop shifts its start at least once,
//!   and `b <= |x - y| / 2`. Then `a + b <= min + (max - min) / 2 =
//!   (x + y) / 2 < 2^(s' - 1)`.
//!
//! The count states the facts, from the first to the last (`Form::Odd`'s
//! `sums`), and recant-smt's `lift_trips` proves each one by its own
//! certificate, which assumes the fact before it. So no certificate
//! runs through more than one copy to see a sum halve.
//!
//! [`odd`] gives that a value is odd, by two rules, each one a value of
//! `gcd`: the word of a one-word loop (`%u.sroa.0.1`, `%v.sroa.0.1~k`),
//! read where the loop has left (the loop leaves when the word is odd;
//! a read of the phi outside the loop is of the pass that leaves), and
//! `umin a, b` with `a` and `b` both odd (`%spec.select22~k`: it is one
//! of them).
//!
//! The rules read no path fact: a bound holds on every run that reaches
//! the value. They take no other shape (a phi of two values, `umax`
//! alone, a shift, a constant): no lifted loop's start needs one yet.
//! Near misses of `gcd`'s real IR, one instruction changed so a shape
//! does not hold, read the width (crates/recant-lift/tests/trips_odd.rs).
//! Z3 proves each fact and each count (recant-smt's `lift_trips`).

use super::Sum;
use super::odd::{def, exit, looped, words};
use crate::llvm::{Bin, Block, Function, Intrinsic, Op, Operand, Term};

/// The start `v`, of width `w`, of a one-word loop of `f` is below
/// `2^m`: `m`, and the facts it rests on (module doc), none when `m` is
/// `w`.
pub(super) fn bits(f: &Function, v: &Operand, w: u32) -> (u32, Vec<Sum>) {
    let sub = one(f, v).and_then(|x| def(f, x));
    let Some(Op::Bin(Bin::Sub, Operand::Local(hi), Operand::Local(lo))) = sub else {
        return (w, Vec::new());
    };
    let chain = pair(f, hi, lo).and_then(|(a, b)| facts(f, a, b, w, &mut Vec::new()));
    match chain.as_ref().and_then(|c| c.last()).map(|l| l.s) {
        Some(s) if s <= 2 => (0, chain.unwrap_or_default()),
        Some(s) if s < w => (s, chain.unwrap_or_default()),
        _ => (w, Vec::new()),
    }
}

/// The facts of the module doc that end with `(a, b)`'s, the first one's
/// `s` being `w + 1`, with `on` the `umin`s whose step is in progress (a
/// cycle starts a new chain). `None` when `a` or `b` is not known to be
/// odd, or `b` is no one-word loop's word.
fn facts(f: &Function, a: &Operand, b: &Operand, w: u32, on: &mut Vec<String>) -> Option<Vec<Sum>> {
    let (Operand::Local(an), Operand::Local(bn)) = (a, b) else {
        return None;
    };
    let (blk, _) = word(f, bn)?;
    let Term::CondBr(_, t, e) = &blk.term else {
        return None;
    };
    let at = if *t == blk.label { e } else { t };
    if !(odd(f, a, &mut Vec::new()) && odd(f, b, &mut Vec::new())) {
        return None;
    }
    let before = match step(f, a, bn) {
        Some((lo, x, y)) if !on.iter().any(|u| u == lo) => {
            on.push(lo.to_string());
            let c = facts(f, x, y, w, on);
            on.pop();
            c
        }
        _ => None,
    };
    let mut chain = before.unwrap_or_default();
    let s = chain.last().map_or(w + 1, |p| p.s.saturating_sub(1));
    chain.push(Sum {
        a: an.clone(),
        b: bn.clone(),
        at: at.clone(),
        s,
    });
    Some(chain)
}

/// The step of the module doc: `a` is `umin x, y` and `b` the word of a
/// one-word loop whose start is `sub (umax x, y), a`: the `umin` and
/// `(x, y)`.
pub(super) fn step<'a>(
    f: &'a Function,
    a: &'a Operand,
    b: &str,
) -> Option<(&'a str, &'a Operand, &'a Operand)> {
    let (_, start) = word(f, b)?;
    let Op::Bin(Bin::Sub, Operand::Local(hi), Operand::Local(lo)) = def(f, one(f, start)?)? else {
        return None;
    };
    let (x, y) = pair(f, hi, lo)?;
    // `a` is the `umin` the start subtracts
    (one(f, a)? == lo.as_str()).then_some((lo.as_str(), x, y))
}

/// `v` is odd on every run that reaches it (module doc), with `on` the
/// values in progress (a cycle reads "not known").
fn odd(f: &Function, v: &Operand, on: &mut Vec<String>) -> bool {
    let Some(x) = one(f, v) else { return false };
    if word(f, x).is_some() {
        return true;
    }
    let Some(Op::Intrinsic(Intrinsic::Umin, ops)) = def(f, x) else {
        return false;
    };
    let [a, b] = ops.as_slice() else { return false };
    if on.iter().any(|u| u == x) {
        return false;
    }
    on.push(x.to_string());
    let both = odd(f, a, on) && odd(f, b, on);
    on.pop();
    both
}

/// The value `v` names, read through phis with one incoming value (of a
/// block that is no in-place loop), if it is a value.
pub(super) fn one<'a>(f: &'a Function, v: &'a Operand) -> Option<&'a str> {
    let mut x = v;
    for _ in 0..=f.blocks.len() {
        let Operand::Local(n) = x else { return None };
        let phi = f
            .blocks
            .iter()
            .filter(|b| !looped(b))
            .find_map(|b| b.phis.iter().find(|p| p.name == *n));
        match phi.map(|p| p.incoming.as_slice()) {
            Some([(v, _)]) => x = v,
            _ => return Some(n),
        }
    }
    None
}

/// `hi = umax a, b` and `lo = umin a, b` of the same `a` and `b`, in
/// either order: `(a, b)`.
fn pair<'a>(f: &'a Function, hi: &str, lo: &str) -> Option<(&'a Operand, &'a Operand)> {
    let (Op::Intrinsic(Intrinsic::Umax, h), Op::Intrinsic(Intrinsic::Umin, l)) =
        (def(f, hi)?, def(f, lo)?)
    else {
        return None;
    };
    let ([a, b], [c, d]) = (h.as_slice(), l.as_slice()) else {
        return None;
    };
    ((a, b) == (c, d) || (a, b) == (d, c)).then_some((a, b))
}

/// The loop block and the start of `x` when `x` is the word of a one-word
/// loop (`odd`): a phi of an in-place loop block that leaves when `x` is
/// odd, whose back edge gives `lshr x, 1`.
pub(super) fn word<'a>(f: &'a Function, x: &str) -> Option<(&'a Block, &'a Operand)> {
    let blk = f
        .blocks
        .iter()
        .find(|b| looped(b) && b.phis.iter().any(|p| p.name == x))?;
    let (_, tested) = exit(f, blk).ok()?;
    let word = words(blk).into_iter().find(|w| w.phi == x)?;
    (tested == x).then_some((blk, word.start))
}
