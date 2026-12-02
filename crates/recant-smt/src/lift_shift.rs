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
use recant_lift::rules::{Form, ctlz_steps, funnel_rotate_steps, funnel_steps, shift_steps};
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

/// The steps of a 32-bit funnel shift with identical data operands on `s1` (`t`).
pub fn funnel_rotate_template(f: Intrinsic, a: &Arg, n: &Arg) -> Vec<Stmt> {
    funnel_rotate_steps(f, a, n, &scratch(1))
}

/// The steps of `llvm.ctlz.i32(a, false)` on placeholders `s0, s2, s3, s4`
/// (the four stage ancillas) and `s1` (`t`, the result).
pub fn ctlz_template(a: &Arg) -> Vec<Stmt> {
    let s = [scratch(0), scratch(2), scratch(3), scratch(4)];
    ctlz_steps(a, [&s[0], &s[1], &s[2], &s[3]], &scratch(1))
}

/// `m` with its step form as its template ([`template`], [`funnel_template`],
/// or [`ctlz_template`]) when its rule has a step form for a non-constant
/// operand, and `next` is not `expr`, the statement of its one expression:
/// else `m` as it is. The lifter emits the one-expression form only in loops
/// lifted in place (which `lift_loop` checks) or for constant operands;
/// outside them either form is checked with its own lemma.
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
            let steps = match w >= 32 && m.args.first() == m.args.get(1) {
                true => funnel_rotate_template(f, &xs[0], &xs[2]),
                false => funnel_template(f, w, &xs[0], &xs[1], &xs[2]),
            };
            m.template = Template::Shift(steps);
        }
        Form::Ctlz if matches!(m.args.first(), Some((LArg::Local(_), _))) => {
            m.template = Template::Shift(ctlz_template(&xs[0]));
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
        let Some(got) = stmts.get(*at..*at + steps.len()) else {
            return Err(format!("`%{name}`: too few steps for rule {}", m.rule.name));
        };
        map.insert(scratch(1), ops::var(t));
        let mut aux = Vec::new();
        for (st, tm) in got.iter().zip(steps) {
            let (StmtKind::Update { x, .. }, StmtKind::Update { x: px, .. }) = (&st.kind, &tm.kind)
            else {
                return Err(format!(
                    "`%{name}`: a step of {} is not an update",
                    m.rule.name
                ));
            };
            let w = &x.text;
            if let Some(v) = map.get(&px.text) {
                if *v != ops::var(w) {
                    return Err(format!(
                        "`%{name}`: `{w}` does not match step target `{}`",
                        px.text
                    ));
                }
                continue;
            }
            // an ancilla of no value, read by no operand, written on no path
            // before (so 0 here), distinct from `t` and earlier aux ancillas,
            // and never written again before uncompute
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
            map.insert(px.text.clone(), ops::var(w));
            aux.push(w.clone());
        }
        let to = |x: &str| map.get(x).cloned();
        let want: Vec<Stmt> = steps
            .iter()
            .map(|s| crate::lift_struct_match::renamed(s, &to))
            .collect::<Result<_, _>>()?;
        if got != want.as_slice() {
            return Err(format!(
                "`%{name}`: not its rule {}'s instance",
                m.rule.name
            ));
        }
        *at += want.len();
        for w in aux {
            p.written.insert(w);
        }
        Ok(())
    }
}
