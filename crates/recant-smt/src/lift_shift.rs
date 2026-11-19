//! A shift by a value (#367): its template, the word its steps give, and
//! its structural match. Trusted code, with the rest of the lift check.
//!
//! - **Two forms.** The rule's template is one expression
//!   (`recant_lift::ops::shifted`: by a value, the sum over every amount),
//!   which a loop lifted in place takes, as before #367. Outside such
//!   loops the structural check takes the step form ([`chosen`]) when the
//!   statement is not that expression's.
//! - **The template** ([`template`]): the rule table's steps
//!   (`recant_lift::rules::shift_steps`) on the operand placeholders and
//!   two word placeholders, `s0` (`m`, its own ancilla) and `s1` (`t`, the
//!   value's): `m ^= 1; m rotl= n`, then `shl` adds `t ^= a * m`
//!   (masked), `lshr` and `ashr` step `t` from `a & (0 - m)`.
//! - **The lemma** is the lift-rule lemma of the instruction
//!   (`crate::lift_rules::lemma`, its claim: under no poison, the zero
//!   extension of the LLVM reading's bits, and below `2^w`), the rule's
//!   word being [`word`], `t` after the steps: both words start 0 and each
//!   step is R-MIR's update ([`crate::rmir_word`]: a rotation turns by the
//!   low five bits of its operand). One query per instance; Z3 bit-blasts
//!   the rotations and LLVM's shift by a value alike.
//! - **The match** ([`St::shifted`]): the statements are exactly the
//!   steps, `t` the value's fresh ancilla and `m` a fresh ancilla of no
//!   value, read by no operand and written on no path before. `m` is then
//!   written: nothing writes it again (a later write from 0, a division's
//!   scratch, is refused), so it keeps `2^n` until `inv(C)` gives it back
//!   0 (`crate::lift_struct`).

use crate::lift_rules::{Matched, Template, placeholder, placeholders, scratch, word as expr_word};
use crate::lift_struct_path::{Path, St};
use crate::llvm_ir::Arg as LArg;
use crate::rmir_word::update;
use crate::smtlib::{Script, Sort, lit};
use recant_lift::llvm::{Bin, Intrinsic};
use recant_lift::ops::{self, Arg};
use recant_lift::rules::{Form, funnel_steps, shift_steps};
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, Stmt, StmtKind};
use std::collections::HashMap;

/// The steps of the shift `op` of `a` by the value `n` at width `w`, on
/// the placeholders `s0` (`m`) and `s1` (`t`, the result).
pub fn template(op: Bin, w: u32, a: &Arg, n: &Arg) -> Vec<Stmt> {
    shift_steps(op, w, a, n, &scratch(0), &scratch(1))
}

/// The steps of the funnel shift `f` of `a` and `b` by the value `n` at
/// width `w`, on the placeholders `s0` (`m`) and `s1` (`t`, the result).
pub fn funnel_template(f: Intrinsic, w: u32, a: &Arg, b: &Arg, n: &Arg) -> Vec<Stmt> {
    funnel_steps(f, w, a, b, n, &scratch(0), &scratch(1))
}

/// `m` with its step form as its template ([`template`] or
/// [`funnel_template`]) when its rule is a shift or funnel shift and its
/// amount is a value, and `next` is not `expr`, the statement of its one
/// expression: else `m` as it is. The lifter emits the sum only in loops
/// lifted in place (which `lift_loop` checks), so outside them the sum is a
/// defensive case: either form is checked with its own lemma
/// (`the_sum_in_straight_code_is_its_rule_instance`).
pub(crate) fn chosen(mut m: Matched, w: u32, next: Option<&Stmt>, expr: &Stmt) -> Matched {
    if next == Some(expr) {
        return m;
    }
    let xs = placeholders(&m.args);
    match m.rule.form {
        Form::Shift(op) if matches!(m.args.get(1), Some((LArg::Local(_), _))) => {
            m.template = Template::Shift(template(op, w, &xs[0], &xs[1]));
        }
        Form::Funnel(f) if matches!(m.args.get(2), Some((LArg::Local(_), _))) => {
            m.template = Template::Shift(funnel_template(f, w, &xs[0], &xs[1], &xs[2]));
        }
        _ => {}
    }
    m
}

/// The 32-bit word of `t` (`s1`) after `steps`, both words 0 before, the
/// operands' words in `env`; each step's word is defined in `s`.
pub(crate) fn word(
    s: &mut Script,
    steps: &[Stmt],
    env: &HashMap<Value, String>,
) -> Result<String, String> {
    let mut env = env.clone();
    for st in steps {
        let StmtKind::Update { op, x, e } = &st.kind else {
            return Err("a shift step is not an update".into());
        };
        let v = placeholder(&x.text)?;
        if v.0 >> 16 != 1 {
            return Err(format!("a shift step writes `{}`", x.text));
        }
        let before = env.get(&v).cloned().unwrap_or_else(|| lit(32, 0));
        let k = expr_word(e, &env)?;
        let after = s.define("w", Sort::Bv(32), &update(*op, &before, &k));
        env.insert(v, after);
    }
    expr_word(&ops::var(&scratch(1)), &env)
}

impl St<'_> {
    /// The shift `%name` matched as `m` (its template `steps`) against
    /// `stmts` from `at`, into its fresh ancilla `t`, the operands' reads in
    /// `map`.
    pub(crate) fn shifted(
        &mut self,
        p: &mut Path,
        (name, m): (&str, &Matched),
        steps: &[Stmt],
        (t, mut map): (&str, HashMap<String, Expr>),
        (stmts, at): (&[Stmt], &mut usize),
    ) -> Result<(), String> {
        let Some(StmtKind::Update { x, .. }) = stmts.get(*at).map(|s| &s.kind) else {
            return Err(format!("`%{name}`: no step of its shift"));
        };
        let w = &x.text;
        // an ancilla of no value, read by no operand, written on no path
        // before (so 0 here), and never written again
        let bad = !self.ancillas.contains(w)
            || p.written.contains(w)
            || self.scratch.contains(w)
            || self.value_vars.contains(w)
            || map.values().any(|v| ops::reads(v, w));
        if bad {
            return Err(format!(
                "`%{name}`: `{w}` is not a fresh ancilla of no value"
            ));
        }
        map.insert(scratch(0), ops::var(w));
        map.insert(scratch(1), ops::var(t));
        let to = |x: &str| map.get(x).cloned();
        let want: Vec<Stmt> = steps
            .iter()
            .map(|s| crate::lift_struct_match::renamed(s, &to))
            .collect::<Result<_, _>>()?;
        if stmts.get(*at..*at + want.len()) != Some(&want[..]) {
            return Err(format!(
                "`%{name}`: not its rule {}'s instance",
                m.rule.name
            ));
        }
        *at += want.len();
        p.written.insert(w.clone());
        Ok(())
    }
}
