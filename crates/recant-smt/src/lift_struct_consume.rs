//! The consuming contract in the structural lift check (#263,
//! `recant_lift::consume`): the program is `C` alone and maps the inputs
//! `x` to `f(x)` in place. Trusted code, with the rest of
//! [`crate::lift_struct`], which has walked `C` against the function
//! already (each statement its instruction's rule, each update in place
//! by its lemma, each read from the variable that holds the value now).
//!
//! **What is checked here.** Nothing follows `C`: no copy and no
//! uncompute half. The store is the inputs alone: no output variable and
//! no ancilla, so every emitted instruction of the function was an update in
//! place of an input's variable (pure instructions may also fold without an
//! ancilla; a write into a fresh ancilla has no ancilla to go to), and there
//! is no phi, branch condition, loop or division. Every parameter and every
//! result word is 32 bits and there are as many result words as inputs. The
//! output map is the lifter's [`Lifted::outputs`]: result word j's read at
//! the return is exactly the variable `outputs[j]`, and no two words name
//! the same variable.
//!
//! **Why the claim holds.** Each read at the return gets its word (the
//! walk's argument, `lift_struct`), so variable `outputs[j]` ends holding
//! result word j. The map is one-to-one onto the store, so no other
//! variable is left over (none must be 0). Each update is a bijection of
//! its variable for any fixed operand, so `C` is a bijection of the store
//! and `f` of its inputs; its R-MIR inverse (`uncall`, core's inverse
//! theorem) maps `f(x)` back to `x`.

use crate::lift_struct_path::RetRead;
use crate::llvm_ir::Func;
use recant_lift::Lifted;
use recant_lift::ops;
use recant_syntax::ast::Stmt;

/// Check the consuming contract of `l` (store variables `vars`) against
/// `f`: `rest` is the program after `C`, `ret` the result words' reads.
pub(crate) fn check(
    f: &Func,
    l: &Lifted,
    vars: &[&str],
    (rest, ret): (&[Stmt], &[RetRead]),
) -> Result<(), String> {
    let n = f.params.len();
    if !rest.is_empty() {
        return Err("a consuming program has statements after its compute half".into());
    }
    if vars.len() != n {
        return Err(format!(
            "a consuming program's store is {} variables, not its {n} inputs",
            vars.len()
        ));
    }
    let wide = f.params.iter().all(|p| p.width == 32) && f.rets.iter().all(|w| *w == 32);
    if !wide || f.rets.len() != n || ret.len() != n || l.outputs.len() != n {
        return Err(format!(
            "a consuming program maps {n} words to {} words of widths {:?}: not 32-bit words one to one",
            f.rets.len(),
            f.rets
        ));
    }
    let mut seen = vec![false; n];
    for (j, (r, o)) in ret.iter().zip(&l.outputs).enumerate() {
        let RetRead::Expr(r) = r else {
            return Err(format!(
                "result word {j} is a forwarded load under the consuming contract"
            ));
        };
        let x = vars.get(*o).ok_or(format!("output {j} is no variable"))?;
        if *r != ops::var(x) {
            return Err(format!("result word {j} is not read from `{x}`"));
        }
        if std::mem::replace(&mut seen[*o], true) {
            return Err(format!("`{x}` holds two result words"));
        }
    }
    Ok(())
}
