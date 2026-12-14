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
//! (`(b r)^{n-1} b` inverts to `(b^{-1} r^{-1})^{n-1} b^{-1}`). A call or
//! uncall (slice 8) is one [`Step::Call`]: it carries the cells it reads or
//! writes (`touched`) and the cells it writes (`writes`), transitively, and
//! mirrors a call of the same procedure in the opposite direction.
//!
//! A step names a cell, not a register (slice 5): on one PE cell `n` is
//! register `r(n)` (store variable `n - 1`, or `r0` for 0); on a cluster
//! of PEs cell `n` is the home of store variable `n - 1`. The proof is
//! the same on both, so a clean ancilla stays in its PE either way.

use recant_mir::ir::{Dir, Expr, MemOp, UpdateOp, Value};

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
    /// A call or uncall of `proc` in `dir`, with its transitive touched and
    /// written cells.
    Call {
        /// Callee procedure index.
        proc: usize,
        /// Forward (`call`) or backward (`uncall`).
        dir: Dir,
        /// Cells read or written transitively.
        touched: Vec<usize>,
        /// Cells written transitively.
        writes: Vec<usize>,
    },
    /// A bounded runtime-indexed memory access `d <=> m[addr]` or `d ^= m[addr]`
    /// with statically proved `addr in lo..=hi` and memory cell base `base`.
    MemDyn {
        /// `EXCH` or `MXOR`.
        op: MemOp,
        /// The cell updated.
        d: usize,
        /// The address expression, on cells.
        addr: Expr,
        /// Lower bound of `addr`.
        lo: u32,
        /// Upper bound of `addr`.
        hi: u32,
        /// Cell index of `m[0]` (`vars + 1`).
        base: usize,
    },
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
        Expr::Wide(lane, args) => {
            Expr::Wide(*lane, Box::new(args.each_ref().map(|a| on_regs(a, reg))))
        }
    }
}

/// Is `b` the exact inverse of `a`?
///
/// When `strip_noop` is `true` (`msize > 0`), nested `if` and loop step lists
/// ignore algebraic identity updates (`d op= 0`); when `false` (`msize == 0`),
/// exact step-for-step mirroring is required.
fn mirrors(a: &Step, b: &Step, strip_noop: bool) -> bool {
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
        ) => ca == cb && reversed(ta, tb, strip_noop) && reversed(fa, fb, strip_noop),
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
        ) => na == nb && reversed(ba, bb, strip_noop) && (*na == 1 || reversed(ra, rb, strip_noop)),
        (
            Step::Call {
                proc: pa, dir: da, ..
            },
            Step::Call {
                proc: pb, dir: db, ..
            },
        ) => pa == pb && da != db,
        (Step::MemDyn { .. }, Step::MemDyn { .. }) => a == b,
        _ => false,
    }
}

/// Is `s` an algebraic identity no-op (`d op= 0` for any update operator)?
fn is_identity(s: &Step) -> bool {
    matches!(
        s,
        Step::Update {
            e: Expr::Lit(0),
            ..
        }
    )
}

/// `steps` without its trailing algebraic identity updates of `cell`
/// (`cell op= 0`, slice 11): the `x ^= 0` that `delocal x = 0` lowers to
/// just before its zero assertion. Each is a no-op, so `cell` ends with
/// the same value with or without them; the identity updates of other
/// cells stay, so a `msize == 0` proof keeps its exact step sequence
/// (issue #886) for every cell but the one it proves.
pub(super) fn trim_identity(steps: &[Step], cell: usize) -> &[Step] {
    let own = |s: &Step| is_identity(s) && matches!(s, Step::Update { d, .. } if *d == cell);
    let keep = steps.iter().rposition(|s| !own(s)).map_or(0, |i| i + 1);
    &steps[..keep]
}

/// Does `b`, in reverse order, mirror `a` step by step?
///
/// When `strip_noop` is `true` (`msize > 0`), algebraic identity updates
/// (`d op= 0`) are ignored before comparing.
fn reversed(a: &[Step], b: &[Step], strip_noop: bool) -> bool {
    if !strip_noop {
        return a.len() == b.len()
            && a.iter()
                .zip(b.iter().rev())
                .all(|(x, y)| mirrors(x, y, false));
    }
    let a: Vec<&Step> = a.iter().filter(|s| !is_identity(s)).collect();
    let b: Vec<&Step> = b.iter().filter(|s| !is_identity(s)).collect();
    a.len() == b.len()
        && a.iter()
            .zip(b.iter().rev())
            .all(|(x, y)| mirrors(x, y, true))
}

/// The registers of `steps` that `each` gives, joined.
fn joined(steps: &[Step], each: fn(&Step) -> Vec<usize>) -> Vec<usize> {
    let mut r = Vec::new();
    for s in steps {
        r.extend(each(s));
    }
    r
}

/// The registers a step reads or writes.
fn touched(s: &Step) -> Vec<usize> {
    match s {
        Step::Update { d, e, .. } => {
            let mut r = vec![*d];
            e.each_value(&mut |v| r.push(v.0 as usize));
            r
        }
        Step::Swap { a, b } => vec![*a, *b],
        Step::If { c, t, f } => {
            let mut r = Vec::new();
            c.each_value(&mut |v| r.push(v.0 as usize));
            r.extend(joined(t, touched));
            r.extend(joined(f, touched));
            r
        }
        Step::Loop { n, body, ret } => {
            let mut r = joined(body, touched);
            if *n > 1 {
                r.extend(joined(ret, touched));
            }
            r
        }
        Step::Call { touched, .. } => touched.clone(),
        Step::MemDyn {
            d,
            addr,
            lo,
            hi,
            base,
            ..
        } => {
            let mut r = vec![*d];
            addr.each_value(&mut |v| r.push(v.0 as usize));
            r.extend((*lo..=*hi).map(|k| *base + k as usize));
            r
        }
    }
}

/// The registers a step writes.
fn written(s: &Step) -> Vec<usize> {
    match s {
        Step::Update { d, .. } => vec![*d],
        Step::Swap { a, b } => vec![*a, *b],
        Step::If { t, f, .. } => {
            let mut r = joined(t, written);
            r.extend(joined(f, written));
            r
        }
        Step::Loop { n, body, ret } => {
            let mut r = joined(body, written);
            if *n > 1 {
                r.extend(joined(ret, written));
            }
            r
        }
        Step::Call { writes, .. } => writes.clone(),
        Step::MemDyn {
            op,
            d,
            lo,
            hi,
            base,
            ..
        } => {
            let mut r = vec![*d];
            if *op == MemOp::Exch {
                r.extend((*lo..=*hi).map(|k| *base + k as usize));
            }
            r
        }
    }
}

/// The cells `steps` write, as a mask of at least `cells` entries.
fn writes_iter<'a>(steps: impl IntoIterator<Item = &'a Step>, cells: usize) -> Vec<bool> {
    let mut w = vec![false; cells];
    for s in steps {
        for r in written(s) {
            if r >= w.len() {
                w.resize(r + 1, false);
            }
            w[r] = true;
        }
    }
    w
}

/// Does `steps` open and close with the exact same runtime-indexed `EXCH` on
/// variable `v` (cell `v + 1`), with no middle step writing any cell read by
/// `addr` or any memory cell in `base + lo ..= base + hi`?
pub(super) fn rmw_zero(steps: &[Step], v: usize, total: usize) -> bool {
    let active: Vec<&Step> = steps.iter().filter(|s| !is_identity(s)).collect();
    let Some((first, rest)) = active.split_first() else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return false;
    };
    let Step::MemDyn {
        op: MemOp::Exch,
        d,
        addr,
        lo,
        hi,
        base,
    } = first
    else {
        return false;
    };
    if *d != v + 1 || last != first {
        return false;
    }
    let cells = (total + 1).max(crate::op::NREGS);
    let w = writes_iter(middle.iter().copied(), cells);
    let mut addr_written = false;
    addr.each_value(&mut |c| addr_written |= w.get(c.0 as usize).copied().unwrap_or(true));
    if addr_written {
        return false;
    }
    (*lo..=*hi).all(|k| !w.get(*base + k as usize).copied().unwrap_or(true))
}

/// The deduplicated cells `steps` read or write.
pub(super) fn touched_cells(steps: &[Step]) -> Vec<usize> {
    let mut r = joined(steps, touched);
    r.sort_unstable();
    r.dedup();
    r
}

/// The cells `steps` write, as a mask of at least `cells` entries.
pub(super) fn writes(middle: &[Step], cells: usize) -> Vec<bool> {
    writes_iter(middle, cells)
}

/// Per store variable `i` (cell `i + 1`): is it proved to end with its
/// starting value?
///
/// When `strip_noop` is `true` (`msize > 0`), algebraic identity updates
/// (`d op= 0`) are stripped before checking mirrored steps; when `false`
/// (`msize == 0`), exact step sequences are compared to preserve pre-Slice-9
/// clean-cell record widths.
pub(super) fn kept(steps: &[Step], vars: usize, strip_noop: bool) -> Vec<bool> {
    let cells = (vars + 1).max(crate::op::NREGS);
    let active: Vec<&Step> = if strip_noop {
        steps.iter().filter(|s| !is_identity(s)).collect()
    } else {
        steps.iter().collect()
    };
    let n = active.len();
    let mirrored = (0..n / 2)
        .take_while(|&i| mirrors(active[i], active[n - 1 - i], strip_noop))
        .count();
    let w = (0..=mirrored)
        .rev()
        .map(|k| (k, writes_iter(active[k..n - k].iter().copied(), cells)))
        .find(|(k, w)| {
            active[..*k]
                .iter()
                .all(|s| touched(s).iter().all(|&r| !w[r]))
        })
        .map_or_else(|| vec![true; cells], |(_, w)| w);
    (0..vars)
        .map(|i| !w.get(i + 1).copied().unwrap_or(true))
        .collect()
}
