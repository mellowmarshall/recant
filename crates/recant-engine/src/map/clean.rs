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
//! `rotr=` (slice 3). An `if` (slice 4) is one [`Step::If`]: it reads
//! its condition and touches what its arms touch, and it mirrors an `if`
//! on the same condition whose arms each mirror its own in reverse order
//! (the walk maps an `if` only when no arm writes a register its
//! condition reads, so the mirrored `if` takes the same arm and undoes
//! it). A counted loop (slice 7) is one [`Step::Loop`]: it touches and
//! writes what its body touches and writes (plus its return part when
//! `n > 1`), and mirrors a loop with the same trip count `n` whose body
//! and (when `n > 1`) return part each mirror in reverse order
//! (`(b r)^{n-1} b` inverts to `(b^{-1} r^{-1})^{n-1} b^{-1}`). A call is
//! [`Step::Opaque`]: it never mirrors and, in the middle, writes every
//! register (the proof fails closed).
//!
//! A step names a cell, not a register (slice 5): on one PE cell `n` is
//! register `r(n)` (store variable `n - 1`, or `r0` for 0); on a cluster
//! of PEs cell `n` is the home of store variable `n - 1`. The proof is
//! the same on both, so a clean ancilla stays in its PE either way.

use recant_mir::ir::{Expr, UpdateOp, Value};

/// One instruction of `main`, on cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// `d op= e`, every value of `e` named by its cell (`Value(cell)`).
    Update {
        /// The operator.
        op: UpdateOp,
        /// The cell updated.
        d: usize,
        /// The operand, on cells.
        e: Expr,
    },
    /// Exchange two cells.
    Swap {
        /// One cell.
        a: usize,
        /// The other.
        b: usize,
    },
    /// A structured `if` whose join assertion is its condition.
    If {
        /// The condition, on cells.
        c: Expr,
        /// The true arm's steps.
        t: Vec<Step>,
        /// The false arm's steps.
        f: Vec<Step>,
    },
    /// A counted fixed-bound loop: `n` iterations of `body`, with `ret`
    /// running `n - 1` times between them.
    Loop {
        /// Trip count (`>= 1`).
        n: u32,
        /// The body's steps.
        body: Vec<Step>,
        /// The return part's steps (empty for body-stepped loops).
        ret: Vec<Step>,
    },
    /// A call or uncall.
    Opaque,
}

/// `e` with each value replaced by its cell (a register's index on one
/// PE).
pub(super) fn on_regs(e: &Expr, reg: &impl Fn(Value) -> usize) -> Expr {
    match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(Value(reg(*v) as u32)),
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
        (
            Step::If {
                c: ca,
                t: ta,
                f: fa,
            },
            Step::If {
                c: cb,
                t: tb,
                f: fb,
            },
        ) => ca == cb && reversed(ta, tb) && reversed(fa, fb),
        (
            Step::Loop {
                n: na,
                body: ba,
                ret: ra,
            },
            Step::Loop {
                n: nb,
                body: bb,
                ret: rb,
            },
        ) => na == nb && reversed(ba, bb) && (*na == 1 || reversed(ra, rb)),
        _ => false,
    }
}

/// Does `b`, in reverse order, mirror `a` step by step?
fn reversed(a: &[Step], b: &[Step]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter().rev()).all(|(x, y)| mirrors(x, y))
}

/// The registers of `steps` that `each` gives, joined (`None`: every
/// register).
fn joined(steps: &[Step], each: fn(&Step) -> Option<Vec<usize>>) -> Option<Vec<usize>> {
    let mut r = Vec::new();
    for s in steps {
        r.extend(each(s)?);
    }
    Some(r)
}

/// The registers a step reads or writes (`None`: every register).
fn touched(s: &Step) -> Option<Vec<usize>> {
    match s {
        Step::Update { d, e, .. } => {
            let mut r = vec![*d];
            e.each_value(&mut |v| r.push(v.0 as usize));
            Some(r)
        }
        Step::Swap { a, b } => Some(vec![*a, *b]),
        Step::If { c, t, f } => {
            let mut r = Vec::new();
            c.each_value(&mut |v| r.push(v.0 as usize));
            r.extend(joined(t, touched)?);
            r.extend(joined(f, touched)?);
            Some(r)
        }
        Step::Loop { n, body, ret } => {
            let mut r = joined(body, touched)?;
            if *n > 1 {
                r.extend(joined(ret, touched)?);
            }
            Some(r)
        }
        Step::Opaque => None,
    }
}

/// The registers a step writes (`None`: every register).
fn written(s: &Step) -> Option<Vec<usize>> {
    match s {
        Step::Update { d, .. } => Some(vec![*d]),
        Step::Swap { a, b } => Some(vec![*a, *b]),
        Step::If { t, f, .. } => {
            let mut r = joined(t, written)?;
            r.extend(joined(f, written)?);
            Some(r)
        }
        Step::Loop { n, body, ret } => {
            let mut r = joined(body, written)?;
            if *n > 1 {
                r.extend(joined(ret, written)?);
            }
            Some(r)
        }
        Step::Opaque => None,
    }
}

/// The cells `steps` write, as a mask of at least `cells` entries (every
/// one for a call).
pub(super) fn writes(middle: &[Step], cells: usize) -> Vec<bool> {
    let mut w = vec![false; cells];
    for s in middle {
        match written(s) {
            Some(rs) => rs.into_iter().for_each(|r| {
                if r >= w.len() {
                    w.resize(r + 1, false);
                }
                w[r] = true;
            }),
            None => w.fill(true),
        }
    }
    w
}

/// Per store variable `i` (cell `i + 1`): is it proved to end with its
/// starting value?
pub(super) fn kept(steps: &[Step], vars: usize) -> Vec<bool> {
    let cells = (vars + 1).max(crate::op::NREGS);
    let n = steps.len();
    let mirrored = (0..n / 2)
        .take_while(|&i| mirrors(&steps[i], &steps[n - 1 - i]))
        .count();
    let w = (0..=mirrored)
        .rev()
        .map(|k| (k, writes(&steps[k..n - k], cells)))
        .find(|(k, w)| {
            steps[..*k]
                .iter()
                .all(|s| touched(s).is_some_and(|rs| rs.iter().all(|&r| !w[r])))
        })
        .map_or_else(|| vec![true; cells], |(_, w)| w);
    (0..vars)
        .map(|i| !w.get(i + 1).copied().unwrap_or(true))
        .collect()
}
