//! The two contracts of a lifted program (#263), and how the lifter
//! chooses between them. This is the one statement of the choice.
//!
//! - **Copy** ([`Contract::Copy`], every function by default): the program
//!   is `C; out_j ^= r_j (each result word j); inv(C)` (`crate::embed`)
//!   and maps `(x, 0, 0)` to `(x, f(x), 0)`: the inputs come back, so
//!   every forward update is undone once (u = 1 − 1/F). A function of one
//!   counted in-place loop may end with a closed-form erase in place of
//!   `inv(C)` (`crate::erase`, #762): the same contract, and the loop is
//!   not run again backward.
//! - **Consume** ([`Contract::Consume`]): the program is `C` alone and
//!   maps `x` to `f(x)` in place, the result words in the input variables
//!   the output map ([`crate::Lifted::outputs`]) names: no copy and no
//!   uncompute half (u = 0). Run backward (R-MIR `uncall`), it maps `f(x)`
//!   back to `x` (core's inverse theorem).
//!
//! **When the lifter consumes** (automatically; [`crate::lift_copy`]
//! keeps the copy contract on request): the walk of `C` made no ancilla at
//! all, so every instruction is an update in place of an input's variable
//! (`crate::straight`: each a bijection of its variable for any fixed
//! operand, never reading it), and there is no phi, branch condition,
//! loop or division; every parameter and every result word is 32 bits;
//! there are as many result words as parameters; and each result word is
//! read from an input variable, no two from the same one. Then the store
//! is exactly the inputs, `C` is a bijection of it (a sequence of
//! bijections), and the result words are a permutation of the store, so
//! `f` is a bijection of its inputs and the output map says which variable
//! holds which word. Any other function keeps the copy contract: one that
//! drops a bit (a truncation needs an ancilla), whose results are not as
//! many words as its inputs, or that returns one input twice. The
//! trusted side checks the same conditions again (recant-smt
//! `lift_struct`) and its certificates state the consuming claim.

use crate::walk::{RetVal, Walk};
use recant_syntax::ast::ExprKind;

/// What a lifted program claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    /// `(x, 0, 0) → (x, f(x), 0)`.
    Copy,
    /// `x → f(x)` in place.
    Consume,
}

/// The output map of the consuming contract for the walk `w` of a
/// function whose inputs are `inputs` and whose returned words read as
/// `ret`: the input index that holds each result word, or `None` when the
/// function keeps the copy contract (see the module doc).
pub(crate) fn outputs(w: &Walk, inputs: &[String], ret: &[RetVal]) -> Option<Vec<usize>> {
    let f = w.f;
    let wide = f.params.iter().all(|(_, w)| *w == 32) && f.rets.iter().all(|w| *w == 32);
    if !w.ancillas.is_empty() || !wide || ret.len() != inputs.len() {
        return None;
    }
    let mut map = Vec::new();
    for r in ret {
        let RetVal::Expr(e) = r else {
            return None;
        };
        let ExprKind::Var(v) = &e.kind else {
            return None;
        };
        let i = inputs.iter().position(|x| *x == v.text)?;
        if map.contains(&i) {
            return None;
        }
        map.push(i);
    }
    Some(map)
}
