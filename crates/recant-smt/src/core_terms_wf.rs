//! The static check of core terms (spec/core/core.bend `wf`, with its
//! helpers `occurs` and `vars_in`), which `crate::core_terms::read` runs on
//! every body it reads, so no run of a read term stops with `SCheck` (core
//! law `no_check_stop`).

use crate::core_terms::{Exp, Stmt};

/// Does variable `x` occur in `e` (core.bend `occurs`)?
fn occurs(x: usize, e: &Exp) -> bool {
    match e {
        Exp::Lit(_) => false,
        Exp::Var(y) => x == *y,
        Exp::Bin(_, a, b) => occurs(x, a) || occurs(x, b),
        Exp::Not(a) | Exp::Shl(a, _) | Exp::Shr(a, _) => occurs(x, a),
    }
}

/// Does every variable `e` reads lie below `n` (core.bend `vars_in`)?
fn vars_in(n: usize, e: &Exp) -> bool {
    match e {
        Exp::Lit(_) => true,
        Exp::Var(y) => *y < n,
        Exp::Bin(_, a, b) => vars_in(n, a) && vars_in(n, b),
        Exp::Not(a) | Exp::Shl(a, _) | Exp::Shr(a, _) => vars_in(n, a),
    }
}

/// core.bend `wf(n, np, c)`.
pub(crate) fn wf(n: usize, np: usize, c: &Stmt) -> bool {
    match c {
        Stmt::Skip => true,
        Stmt::Upd(_, x, e) | Stmt::Exch(x, e) | Stmt::Mxor(x, e) => {
            !occurs(*x, e) && *x < n && vars_in(n, e)
        }
        Stmt::Park(_, x) | Stmt::Wake(_, x) | Stmt::Burn(x) | Stmt::Unburn(x) => *x < n,
        Stmt::Seq(a, b) => wf(n, np, a) && wf(n, np, b),
        Stmt::If { c, t, f, d, .. } => {
            vars_in(n, c) && vars_in(n, d) && wf(n, np, t) && wf(n, np, f)
        }
        Stmt::Call(p) | Stmt::Uncall(p) => *p < np,
        Stmt::Loop { a, b, r, c, .. } => {
            vars_in(n, a) && vars_in(n, c) && wf(n, np, b) && wf(n, np, r)
        }
    }
}
