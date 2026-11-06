//! The `rule` certificate (issue #152): a rewrite rule of `recant-opt`'s
//! e-graph (`recant_opt::rules`, in the language of
//! `recant_opt::pattern`) is a true identity of 32-bit words under its
//! side conditions.
//!
//! Every variable and every parameter of the rule is a free 32-bit word.
//! The premises are the conditions: a constant condition is not 0, and
//! `disjoint(?x, ?y)` is `x & y = 0`. The claim is that the two sides have
//! the same word. [`rule`] with `drop` leaves one condition out (a near
//! miss): the claim must then be refuted, or the condition is not needed.
//!
//! The operators are `crate::rmir_word`'s, the words of every R-MIR
//! certificate. Two forms are the rule language's own: a shift by a
//! constant expression is `bvshl` or `bvlshr` (an amount of 32 or more
//! gives 0, as R-MIR's shifts), and `ctz(k)` is the index of `k`'s lowest
//! set bit (32 for 0).

use crate::cert::{Certificate, Claim, two_checks};
use crate::rmir::EncodeError;
use crate::rmir_word::Words;
use crate::smtlib::{Script, Sort, app, eq, extract, ite, lit, not};
use recant_mir::ir::{Expr, ShiftOp, Value};
use recant_opt::pattern::{Cond, Pat, Rule};
use std::collections::HashMap;

/// The word of `p`, with the words `vars` and `params`.
fn term(p: &Pat, vars: &[String], params: &[String]) -> Result<String, EncodeError> {
    let at = |a: &Pat| term(a, vars, params);
    let one = |x: &Expr, words: &[String]| {
        let env: HashMap<Value, String> = words
            .iter()
            .enumerate()
            .map(|(i, w)| (Value(i as u32), w.clone()))
            .collect();
        let flags = HashMap::new();
        Words {
            proc: "rule",
            env: &env,
            flags: &flags,
        }
        .expr(x)
    };
    let v = |i: u32| Box::new(Expr::Val(Value(i)));
    Ok(match p {
        Pat::Var(i) => vars[*i].clone(),
        Pat::Param(i) => params[*i].clone(),
        Pat::Lit(k) => lit(32, u64::from(*k)),
        Pat::Bin(op, a, b) => one(&Expr::Bin(*op, v(0), v(1)), &[at(a)?, at(b)?])?,
        Pat::Not(a) => one(&Expr::Not(v(0)), &[at(a)?])?,
        Pat::Shift(op, a, k) => {
            let f = match op {
                ShiftOp::Left => "bvshl",
                ShiftOp::Right => "bvlshr",
            };
            app(f, &[&at(a)?, &at(k)?])
        }
        Pat::Ctz(a) => {
            let k = at(a)?;
            (0..32).rev().fold(lit(32, 32), |rest, i| {
                ite(
                    &eq(&extract(i, i, &k), "#b1"),
                    &lit(32, u64::from(i)),
                    &rest,
                )
            })
        }
    })
}

/// The certificate of rule `r`, with condition `drop` left out when it is
/// given (a near miss, which must be refuted).
pub fn rule(r: &Rule, drop: Option<usize>) -> Result<Certificate, EncodeError> {
    let name = match drop {
        None => r.name.to_string(),
        Some(k) => format!("{} without condition {k}", r.name),
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt rule certificate: {name}\nclaim: under the conditions, both sides have the same word\nthe first check-sat (the conditions can hold) must be sat, the second unsat"
    ));
    let vars: Vec<String> = r
        .vars
        .iter()
        .map(|n| s.declare(&format!("x_{n}"), Sort::Bv(32)))
        .collect();
    let params: Vec<String> = r
        .params
        .iter()
        .map(|n| s.declare(&format!("k_{n}"), Sort::Bv(32)))
        .collect();
    for (k, c) in r.conds.iter().enumerate() {
        if Some(k) == drop {
            continue;
        }
        let holds = match c {
            Cond::Holds(p) => not(&eq(&term(p, &vars, &params)?, &lit(32, 0))),
            Cond::Disjoint(i, j) => eq(&app("bvand", &[&vars[*i], &vars[*j]]), &lit(32, 0)),
        };
        s.assert_named(&format!("condition{k}"), &holds);
    }
    let claim = eq(
        &term(&r.lhs, &vars, &params)?,
        &term(&r.rhs, &vars, &params)?,
    );
    let premises = s.clone();
    s.assert_named("rule_fails", &not(&claim));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Rule,
        name,
        query: two_checks(&premises, &s),
        inputs: vars.into_iter().chain(params).collect(),
        refine: None,
    })
}
