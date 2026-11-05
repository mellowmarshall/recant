//! Guarded panics (#212). rustc guards a division whose divisor it cannot
//! prove nonzero with a branch to a block that calls a `noreturn` panic
//! function (`core::panicking::panic_const::panic_const_div_by_zero`) and
//! ends with `unreachable`. The lifted program has no panic: it reads such
//! a branch as a precondition, the panic path is never taken, and states
//! it by name ([`Panic`], `Function::panics`, `Lifted::panics`), the same
//! way a division states its divisor nonzero. It never hides it: recant-smt
//! reads the branch apart from this crate and asserts the precondition
//! (`pre_*panic_*`), and a run that would panic is outside every claim.
//!
//! Only this form is read: a block that ends with a call (no result) of a
//! function the module declares `noreturn`, then `unreachable`. A branch
//! to it is refused when both of its targets panic, and so is a jump to it
//! that no condition guards, or a phi that names it.

use crate::error::Error;
use crate::llvm::{Block, Operand, Term};

/// A guarded panic: the branch at the end of `block` goes to a panic block
/// when `cond` is `on`. The precondition: it never is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panic {
    /// The block whose branch it guards.
    pub block: String,
    /// The branch condition.
    pub cond: Operand,
    /// The value of `cond` that panics.
    pub on: bool,
    /// The `noreturn` function the panic block calls.
    pub callee: String,
}

/// The functions `ir` declares `noreturn` (in the `declare` line, or in
/// its attribute group `#n`).
pub(crate) fn noreturn(ir: &str) -> Vec<String> {
    let groups: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("attributes #") && l.contains(" noreturn"))
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    ir.lines()
        .filter(|l| l.starts_with("declare "))
        .filter(|l| {
            let tail = l.rsplit(')').next().unwrap_or_default();
            tail.split_whitespace()
                .any(|t| t == "noreturn" || groups.contains(&t))
        })
        .filter_map(|l| {
            let at = l.find('@')? + 1;
            let end = at + l[at..].find('(')?;
            Some(l[at..end].trim_matches('"').to_string())
        })
        .collect()
}

/// Remove the panic blocks (`label`, the callee) from `blocks`: each
/// branch to one becomes a jump to its other target, and its guard a
/// [`Panic`].
pub(crate) fn guard(
    blocks: &mut [Block],
    panics: &[(String, String)],
    refuse: &dyn Fn(usize, String) -> Error,
) -> Result<Vec<Panic>, Error> {
    let callee = |l: &str| panics.iter().find(|(p, _)| p == l).map(|(_, c)| c.clone());
    let mut out = Vec::new();
    for b in blocks.iter_mut() {
        if let Some(p) = b
            .phis
            .iter()
            .find(|p| p.incoming.iter().any(|(_, l)| callee(l).is_some()))
        {
            return Err(refuse(p.line, "a phi of a panic block".to_string()));
        }
        let (next, panic) = match &b.term {
            Term::CondBr(c, t, f) => match (callee(t), callee(f)) {
                (Some(_), Some(_)) => {
                    return Err(refuse(
                        b.term_line,
                        "a branch whose both targets panic".to_string(),
                    ));
                }
                (Some(x), None) => (f.clone(), (c.clone(), true, x)),
                (None, Some(x)) => (t.clone(), (c.clone(), false, x)),
                (None, None) => continue,
            },
            Term::Br(l) => match callee(l) {
                Some(x) => return Err(refuse(b.term_line, format!("an unguarded call to `@{x}`"))),
                None => continue,
            },
            Term::Ret(_) | Term::Stop => continue,
        };
        let (cond, on, callee) = panic;
        out.push(Panic {
            block: b.label.clone(),
            cond,
            on,
            callee,
        });
        b.term = Term::Br(next);
    }
    Ok(out)
}
