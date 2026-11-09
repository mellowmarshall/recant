//! The bit length of a one-word shift loop's start (#455): `gcd`'s copies
//! of `bb11` from the fourth on start from a difference of the words that
//! the copies before them leave, and each two copies take a bit off
//! those words. A one-word loop (`odd`) passes `tz(s) + 1` times from a
//! start `s` that is not 0, so at most `m` times when `s <u 2^m`.
//!
//! [`bits`] gives a bound `m` (the value is below `2^m`) and the value's
//! parity when it is known, from the value's definition only, by these
//! rules, each one a value of `gcd`:
//! - **the word of a one-word loop** (`%u.sroa.0.1`, `%v.sroa.0.1~k`),
//!   read where the loop has left: the loop leaves when the word is odd,
//!   and it shifts the start right by one on each pass, so the word is
//!   odd and at most the start. When the start is even, the loop shifts
//!   at least once, and the word loses a bit. A read of the phi outside
//!   the loop is of the pass that leaves, and so is a read of a value
//!   that the loop defines;
//! - **a phi with one incoming value** (`%v.sroa.0.1.ph~k`,
//!   `%u.sroa.0.2.ph~k`, in the lifter's unrolling): that value's;
//! - **`umin a, b`** (`%spec.select22~k`): the fewer bits, and odd when
//!   `a` and `b` are both odd (it is one of them);
//! - **`sub (umax a, b), (umin a, b)`** (`%14~k`): `|a - b|`, at most the
//!   greater, so the more bits, and even when `a` and `b` are both odd;
//! - anything else: its width, parity unknown.
//!
//! The rules read no path fact: a bound holds on every run that reaches
//! the value. They take no other shape (a phi of two values, `umax`
//! alone, a shift, a constant): no lifted loop's start needs one yet.
//! Near misses of `gcd`'s real IR, one instruction changed so a shape
//! does not hold, read the width (crates/recant-lift/tests/trips_odd.rs).
//! Z3 proves each count the rules give (recant-smt's `lift_trips`).

use super::odd::{def, exit, looped, words};
use crate::llvm::{Bin, Block, Function, Intrinsic, Op, Operand};
use std::collections::HashMap;

/// A bound of a value's bit length, and its parity if known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bits {
    /// The value is below `2^m`.
    pub(super) m: u32,
    /// `Some(true)`: odd; `Some(false)`: even.
    odd: Option<bool>,
}

/// The bits of `v`, of width `w`, in `f` (module doc).
pub(super) fn bits(f: &Function, v: &Operand, w: u32) -> Bits {
    of(f, v, w, &mut HashMap::new())
}

/// [`bits`], with `seen` the values already read (`None`: in progress, a
/// cycle reads the width).
fn of(f: &Function, v: &Operand, w: u32, seen: &mut HashMap<String, Option<Bits>>) -> Bits {
    let any = Bits { m: w, odd: None };
    let Operand::Local(x) = v else { return any };
    match seen.get(x) {
        Some(Some(b)) => return *b,
        Some(None) => return any,
        None => {}
    }
    seen.insert(x.clone(), None);
    let b = local(f, x, w, seen).unwrap_or(any);
    let b = Bits { m: b.m.min(w), ..b };
    seen.insert(x.clone(), Some(b));
    b
}

/// The rules of the module doc for the value `x`, if one reads it.
fn local(f: &Function, x: &str, w: u32, seen: &mut HashMap<String, Option<Bits>>) -> Option<Bits> {
    let phi = f
        .blocks
        .iter()
        .find_map(|b| Some((b, b.phis.iter().find(|p| p.name == x)?)));
    if let Some((blk, p)) = phi {
        if looped(blk) {
            let s = of(f, start(f, blk, x)?, w, seen);
            let shifted = u32::from(s.odd == Some(false));
            return Some(Bits {
                m: s.m.saturating_sub(shifted),
                odd: Some(true),
            });
        }
        let [(v, _)] = p.incoming.as_slice() else {
            return None;
        };
        return Some(of(f, v, w, seen));
    }
    let both_odd = |a: Bits, b: Bits| a.odd == Some(true) && b.odd == Some(true);
    match def(f, x)? {
        Op::Intrinsic(Intrinsic::Umin, ops) => {
            let [a, b] = ops.as_slice() else { return None };
            let (a, b) = (of(f, a, w, seen), of(f, b, w, seen));
            let odd = both_odd(a, b).then_some(true);
            Some(Bits {
                m: a.m.min(b.m),
                odd,
            })
        }
        Op::Bin(Bin::Sub, Operand::Local(hi), Operand::Local(lo)) => {
            let (a, b) = pair(f, hi, lo)?;
            let (a, b) = (of(f, a, w, seen), of(f, b, w, seen));
            let odd = both_odd(a, b).then_some(false);
            Some(Bits {
                m: a.m.max(b.m),
                odd,
            })
        }
        _ => None,
    }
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

/// The start of phi `x` of one-word loop `blk` (`odd`): the loop leaves
/// when `x` is odd, and the back edge gives `lshr x, 1`. `None` when `blk`
/// is no such loop.
fn start<'a>(f: &Function, blk: &'a Block, x: &str) -> Option<&'a Operand> {
    let (_, tested) = exit(f, blk).ok()?;
    let word = words(blk).into_iter().find(|w| w.phi == x)?;
    (tested == x).then_some(word.start)
}
