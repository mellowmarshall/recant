//! The trip rule's third form (#452): **a remainder loop**, the loop that
//! LLVM's unroller leaves after a loop it unrolls by 8 (`ops_loops`'
//! `bb6.epil` and `bb14.epil`). A counter from 0 by 1 (`super::Counter`),
//! whose next value the branch compares (`icmp eq`, the loop leaves when
//! it is true) with a value `r` that the loop does not change, `r = and x,
//! 7`. Pass `p` (from 1) ends with the counter's next value `p`, so the
//! loop leaves at pass `r`. `r` is in [0, 7]: when it is not 0, the loop
//! leaves within 7 passes. From `r = 0` it never leaves (the counter meets
//! 0 again only after 2^w passes).
//!
//! **That `r` is not 0** ([`nonzero`]) comes from the path's facts, in one
//! of two ways. Each one is a real loop's:
//! 1. the path took the false arm of `icmp eq r, 0` (the copy after the
//!    main loop: `%lcmp.mod60.not`, `%lcmp.mod.not`);
//! 2. the path took the false arm of `icmp eq x, 0`, and `x` is below 8,
//!    so `and x, 7` is `x`. `x` is below `K` when the path took the true
//!    arm of `icmp ult x, K`, and `lshr y, s` (a constant `s`) is below
//!    `((K - 1) >> s) + 1` when `y` is below `K` (one shift, [`below`]).
//!    This is the copy that skips the main loop: `bb6.epil` with
//!    `%_0.i.i.i41.not` false (`n ≠ 0`) and `%2` true (`n <u 8`);
//!    `bb14.epil` with `%_15 = lshr n, 1`, `%_0.i.i.i1938.not` false and
//!    `%3` true (`n <u 16`).
//!
//! **A header's facts hold on every path into it.** The lifter emits the
//! remainder loop once on each arm, so each copy has its own header. Where
//! two arms join, the path keeps only the facts from before the branch
//! (`crate::relation::Path::join`).
//!
//! The rule takes no other shape: a counter that starts at another
//! constant or steps by another, a mask other than 7, a bound that the
//! loop changes, or a fact of another compare. No lifted loop has one yet.
//!
//! **The bounds at the boundary (#455).** The bound `K` of way 2 is
//! stated (`Form::Remainder::below`), and a test checks it against runs
//! of the real copies: every run into the copy has `x` below `K`, and
//! some run has `x = K - 1` (crates/recant-lift/tests/trips_rem.rs). So a
//! bound one too small (the `lshr` bound without its `+ 1`) fails on a
//! run. The check `K <= 8` has no real loop at its boundary: LLVM's guard
//! before a loop unrolled by 8 is `n <u 8` (`n <u 16` before `n >> 1`),
//! so `K` is 8 on every lifted copy. A near miss of `ops_loops`' real IR,
//! its guard `icmp ult %n, 9`, has `K = 9`, and a test checks that its
//! copy states no count (`x = 8` gives `r = 0`, so the loop does not
//! leave within 7 passes). The opt-in Z3 certificate (recant-smt's
//! `lift_trips`) refutes such a count on any locked program too.

use super::odd::{def, is_zero, with};
use super::{Counter, Form};
use crate::llvm::{Bin, Block, Function, Op, Operand, Pred};

/// The mask of the one form: the remainder of a loop unrolled by 8.
const MASK: u32 = 7;

/// The count and the form of loop block `blk` of `f`, whose exit compares
/// the next value of counter `k` with `r`, under the header's `facts`;
/// or each part that is not the form.
pub(super) fn count(
    f: &Function,
    blk: &Block,
    facts: &[(String, bool)],
    k: &Counter,
    r: &str,
) -> Result<(u64, Form), String> {
    let mut no = Vec::new();
    if (k.start, k.step) != (0, 1) {
        no.push(format!("`%{}` is no counter from 0 by 1", k.phi));
    }
    let inside = blk.phis.iter().any(|p| p.name == r) || blk.insts.iter().any(|i| i.name == r);
    if inside {
        no.push(format!("the loop changes `%{r}`"));
    }
    let x = with(def(f, r), Bin::And, MASK);
    if x.is_none() {
        no.push(format!("`%{r}` is no `and` of a word with {MASK}"));
    }
    let Some(x) = x.filter(|_| no.is_empty()) else {
        return Err(no.join(", "));
    };
    let Some((why, below)) = nonzero(f, facts, r, x) else {
        return Err(format!("`%{r}` is not known to be not 0"));
    };
    let form = Form::Remainder {
        phi: k.phi.to_string(),
        bound: r.to_string(),
        nonzero: why,
        below,
    };
    Ok((u64::from(MASK), form))
}

/// The fact that the path took the false arm of `icmp eq v, 0`.
fn not_zero<'a>(f: &Function, facts: &'a [(String, bool)], v: &str) -> Option<&'a str> {
    facts
        .iter()
        .find(|(c, taken)| !taken && is_zero(def(f, c)) == Some(v))
        .map(|(c, _)| c.as_str())
}

/// Why `r = and x, 7` is not 0 on a path with `facts` (module doc), if
/// the facts give it, and the bound of `x` the reason reads (way 2).
fn nonzero(
    f: &Function,
    facts: &[(String, bool)],
    r: &str,
    x: &str,
) -> Option<(String, Option<u64>)> {
    if let Some(c) = not_zero(f, facts, r) {
        return Some((format!("`%{r}` (`%{c}` is false)"), None));
    }
    let c = not_zero(f, facts, x)?;
    let (k, why) = below(f, facts, x)?;
    (k <= u64::from(MASK) + 1).then(|| {
        let why = format!("`%{r}` is `%{x}`, not 0 (`%{c}` is false) and below {k} ({why})");
        (why, Some(k))
    })
}

/// A bound `K` with `v <u K` on a path with `facts`, and why: a fact
/// `icmp ult v, K`, or `v = lshr y, s` with such a fact of `y`.
fn below(f: &Function, facts: &[(String, bool)], v: &str) -> Option<(u64, String)> {
    let ult = |v: &str| {
        facts.iter().find_map(|(c, taken)| match def(f, c) {
            Some(Op::Icmp(Pred::Ult, Operand::Local(a), Operand::Const(k))) if *taken && a == v => {
                Some((u64::from(*k), format!("`%{c}` is true")))
            }
            _ => None,
        })
    };
    if let Some(b) = ult(v) {
        return Some(b);
    }
    let Some(Op::Bin(Bin::Lshr, Operand::Local(y), Operand::Const(s))) = def(f, v) else {
        return None;
    };
    let (k, why) = ult(y).filter(|_| *s < 32)?;
    let k2 = ((k.checked_sub(1)?) >> s) + 1;
    Some((
        k2,
        format!("`%{v}` is `%{y} >> {s}`, and `%{y}` is below {k}: {why}"),
    ))
}
