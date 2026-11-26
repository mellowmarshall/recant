//! Clean ancillas (slice 2): the store variables `main` provably returns
//! to their starting value, so an iteration need not `SEND` them when
//! they start at 0.
//!
//! `main` is traced as one register-level [`Step`] per instruction. If
//! its steps are a prefix `P`, a middle `M` and the exact inverse of `P`
//! in reverse order, and `P` neither reads nor writes a register `M`
//! writes, then `M` leaves `P`'s registers as `P` left them, so the
//! mirrored suffix undoes `P` exactly: every register `M` does not write
//! ends with its starting value. An update mirrors its inverse on the
//! same register and operand: `^=` itself, `+=` and `-=`, `rotl=` and
//! `rotr=` (slice 3). A call is [`Step::Opaque`]: it never
//! mirrors and, in the middle, writes every register (the proof fails
//! closed).

use crate::op::Reg;
use recant_mir::ir::{Expr, UpdateOp, Value};

/// One instruction of `main`, on registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// `d op= e`, every value of `e` named by its register
    /// (`Value(r.index())`).
    Update {
        /// The operator.
        op: UpdateOp,
        /// The register updated.
        d: Reg,
        /// The operand, on registers.
        e: Expr,
    },
    /// Exchange two registers.
    Swap {
        /// One register.
        a: Reg,
        /// The other.
        b: Reg,
    },
    /// A call or uncall.
    Opaque,
}

/// `e` with each value replaced by its register's index.
pub(super) fn on_regs(e: &Expr, reg: &impl Fn(Value) -> Reg) -> Expr {
    match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(Value(reg(*v).index() as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, Box::new(on_regs(a, reg)), Box::new(on_regs(b, reg))),
        Expr::Not(a) => Expr::Not(Box::new(on_regs(a, reg))),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(on_regs(a, reg)), *k),
    }
}

/// Is `b` the exact inverse of `a`?
fn mirrors(a: &Step, b: &Step) -> bool {
    use UpdateOp::{Add, Rotl, Rotr, Sub, Xor};
    match (a, b) {
        (
            Step::Update {
                op: oa,
                d: da,
                e: ea,
            },
            Step::Update {
                op: ob,
                d: db,
                e: eb,
            },
        ) => {
            let inverse = matches!(
                (oa, ob),
                (Xor, Xor) | (Add, Sub) | (Sub, Add) | (Rotl, Rotr) | (Rotr, Rotl)
            );
            inverse && da == db && ea == eb
        }
        (Step::Swap { a: a1, b: b1 }, Step::Swap { a: a2, b: b2 }) => {
            (a1, b1) == (a2, b2) || (a1, b1) == (b2, a2)
        }
        _ => false,
    }
}

/// The registers a step reads or writes (`None`: every register).
fn touched(s: &Step) -> Option<Vec<usize>> {
    match s {
        Step::Update { d, e, .. } => {
            let mut r = vec![d.index()];
            e.each_value(&mut |v| r.push(v.0 as usize));
            Some(r)
        }
        Step::Swap { a, b } => Some(vec![a.index(), b.index()]),
        Step::Opaque => None,
    }
}

/// The registers a step writes (`None`: every register).
fn written(s: &Step) -> Option<Vec<usize>> {
    match s {
        Step::Update { d, .. } => Some(vec![d.index()]),
        Step::Swap { a, b } => Some(vec![a.index(), b.index()]),
        Step::Opaque => None,
    }
}

/// The registers the middle writes, as a mask (every one for a call).
fn middle_writes(middle: &[Step]) -> Vec<bool> {
    let mut w = vec![false; crate::op::NREGS];
    for s in middle {
        match written(s) {
            Some(rs) => rs.into_iter().for_each(|r| w[r] = true),
            None => w.fill(true),
        }
    }
    w
}

/// Per store variable `i` (register `r(i + 1)`): is it proved to end with
/// its starting value?
pub(super) fn kept(steps: &[Step], vars: usize) -> Vec<bool> {
    let n = steps.len();
    let mirrored = (0..n / 2)
        .take_while(|&i| mirrors(&steps[i], &steps[n - 1 - i]))
        .count();
    let w = (0..=mirrored)
        .rev()
        .map(|k| (k, middle_writes(&steps[k..n - k])))
        .find(|(k, w)| {
            steps[..*k]
                .iter()
                .all(|s| touched(s).is_some_and(|rs| rs.iter().all(|&r| !w[r])))
        })
        .map_or_else(|| vec![true; crate::op::NREGS], |(_, w)| w);
    (0..vars)
        .map(|i| !w.get(i + 1).copied().unwrap_or(true))
        .collect()
}
