//! The lifter-rule lemmas (#178): each real instance of a rule of
//! recant-lift's table (`recant_lift::rules::RULES`) is proved once, as a
//! QF_BV identity of its R-MIR word ([`crate::rmir_word`], read from the
//! R-MIR operators' definitions) against the independent LLVM reading of
//! the instruction ([`crate::llvm_bv`]).
//!
//! **The instance.** The rule, the instruction as this crate's reader
//! reads it (opcode, flags, widths, constants, `range` attributes) with
//! its local operands renamed `a0, a1, …`, and the rule's expression built
//! on the operands `x0, x1, …` (a constant stays a literal). Deduplicated
//! by query text over the programs and cached.
//!
//! **The claim.** For every local operand `i` of width `w_i`: bits `b_i`,
//! a poison flag `p_i` and a word `x_i` below `2^w_i` that is the zero
//! extension of `b_i` unless `p_i` (a poison value's word is any word).
//! Under the rule's preconditions, each one LLVM undefined behaviour
//! stated by name, the rule's word on the `x_i` is below `2^w` and, unless
//! the reading's result is poison, the zero extension of its bits. So by
//! induction every value's word is its bits when it is not poison.
//! `freeze` is the one exception: of a poison operand LLVM lets it pick
//! any word, and the lemma takes the lifted word (`x_0` is `b_0`'s
//! extension, poison or not). For a division the word is the result
//! after the steps, each `s ^= e` on scratch words that start 0.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg as LArg, Ins, Kind};
use crate::rmir_word::Words;
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, zext};
use recant_ast::ast::{Expr, ExprKind, ShiftOp, Stmt, UpdateOp};
use recant_lift::ops::{self, Arg};
use recant_lift::rules::{Form, Pre, Rule, rule};
use recant_mir::ir::{Expr as MExpr, ShiftOp as MShift, Value};
use std::collections::HashMap;

/// The placeholder of operand `i` in a template.
pub fn operand(i: usize) -> String {
    format!("x{i}")
}

/// The placeholder of scratch ancilla `i` of a division template (and of
/// a shift's words, `crate::lift_shift`).
pub fn scratch(i: usize) -> String {
    format!("s{i}")
}

/// What an instruction's rule computes, over the placeholders.
#[derive(Clone, Debug, PartialEq)]
pub enum Template {
    /// One expression.
    Expr(Expr),
    /// A restoring division: its steps and the expression of its result.
    Divide(Vec<Stmt>, Expr),
    /// A shift by a value in its step form (`crate::lift_shift`, chosen by
    /// the structural check outside loops): its steps, the result in
    /// placeholder `s1`.
    Shift(Vec<Stmt>),
    /// A run-time load: `v ^= m[base + x0]` (MXOR), `base` the array's
    /// first data word (`crate::lift_load`).
    Load(u32),
}

/// An instruction matched to its rule.
#[derive(Clone, Debug)]
pub struct Matched {
    /// The rule.
    pub rule: &'static Rule,
    /// The value operands with their widths (`llvm.abs`'s flag left out).
    pub args: Vec<(LArg, u32)>,
    /// The template.
    pub template: Template,
}

/// The rule name of `i` by this crate's reading, its value operands
/// with their widths, and the operands' width.
/// A rule name, the value operands with their widths, the operands' width.
type Shape = (String, Vec<(LArg, u32)>, u32);

fn shape(i: &Ins) -> Result<Shape, String> {
    let w = i.width;
    Ok(match &i.kind {
        Kind::Bin { op, a, b, .. } => (op.clone(), vec![(a.clone(), w), (b.clone(), w)], w),
        Kind::Icmp {
            pred, w: aw, a, b, ..
        } => (
            format!("icmp.{pred}"),
            vec![(a.clone(), *aw), (b.clone(), *aw)],
            *aw,
        ),
        Kind::Select(c, a, b) => (
            "select".into(),
            vec![(c.clone(), 1), (a.clone(), w), (b.clone(), w)],
            w,
        ),
        Kind::Cast { op, from, a, .. } => (op.clone(), vec![(a.clone(), *from)], *from),
        Kind::Freeze(a) => ("freeze".into(), vec![(a.clone(), w)], w),
        Kind::Intrinsic(name, args) => {
            let n = if matches!(name.as_str(), "abs" | "ctlz") {
                1
            } else {
                args.len()
            };
            let arg_w = if matches!(name.as_str(), "sadd.overflow" | "ssub.overflow") {
                32
            } else {
                w
            };
            let vs = args
                .iter()
                .take(n)
                .map(|(a, _)| (a.clone(), arg_w))
                .collect();
            (name.clone(), vs, arg_w)
        }
        Kind::Call(..) => ("call".into(), Vec::new(), w),
        Kind::Assume(_) => return Err("llvm.assume has no rule".into()),
        Kind::NoPanic { .. } => return Err("a guarded panic has no rule".into()),
        Kind::Load { idx, from, .. } => ("load".into(), vec![(idx.clone(), *from)], *from),
        Kind::Store { .. } => {
            return Err(
                "a store at a run-time index has no rule of the table (its template is `crate::lift_store`'s)".into(),
            );
        }
    })
}

/// The preconditions LLVM states for `name` as undefined behaviour (the
/// reading's, `crate::llvm_bv`): what a rule's `pre` must be.
fn ub(name: &str) -> &'static [Pre] {
    match name {
        "udiv" | "urem" => &[Pre::DivisorNonzero],
        _ => &[],
    }
}

/// Match `i` to its rule in `table` and build the rule's template.
pub fn matched_in(
    table: &dyn Fn(&str) -> Option<&'static Rule>,
    i: &Ins,
) -> Result<Matched, String> {
    let (name, args, aw) = shape(i)?;
    let r = table(&name).ok_or_else(|| format!("`{name}`: no rule in the table"))?;
    if r.pre != ub(&name) {
        return Err(format!(
            "`{name}`: the rule's preconditions {:?} are not LLVM's {:?}",
            r.pre,
            ub(&name)
        ));
    }
    let xs = placeholders(&args);
    let template = match r.form {
        Form::Expr(f) => Template::Expr(f(i.width, aw, &xs)),
        Form::Shift(op) => Template::Expr(ops::shifted(op, i.width, &xs[0], &xs[1])),
        Form::Funnel(f) => Template::Expr(ops::funnel(f, i.width, &xs[0], &xs[1], &xs[2])),
        Form::Ctlz => Template::Expr(ops::ctlz(&xs[0])),
        Form::Divide(d) => {
            let (steps, result) = crate::lift_div::chain(d, (i.width, i.width), &xs[0], &xs[1]);
            Template::Divide(steps, result)
        }
        Form::Load => match &i.kind {
            Kind::Load { base, .. } => Template::Load(*base),
            _ => return Err(format!("`{name}`: a load rule for no run-time load")),
        },
        Form::Store => {
            return Err(format!(
                "`{name}`: a store's template is `crate::lift_store`'s"
            ));
        }
        Form::Call => {
            return Err(format!(
                "`{name}`: a call's template is its site's (`crate::lift_call`)"
            ));
        }
    };
    Ok(Matched {
        rule: r,
        args,
        template,
    })
}

/// The template operands of `args`: a local operand's placeholder, or its
/// constant.
pub fn placeholders(args: &[(LArg, u32)]) -> Vec<Arg> {
    args.iter()
        .enumerate()
        .map(|(k, (a, _))| match a {
            LArg::Local(_) => Arg {
                e: ops::var(&operand(k)),
                k: None,
            },
            LArg::Int(v) => Arg {
                e: ops::lit(*v as u32),
                k: Some(*v as u32),
            },
            LArg::Poison | LArg::Undef => Arg {
                e: ops::lit(0),
                k: Some(0),
            },
        })
        .collect()
}

/// The value of placeholder `n`: operand `x<k>`, a division's scratch
/// `s<k>`, or the quotient `c0` a `urem` by a constant's end lemma takes
/// from its quotient lemma (`crate::lift_div`).
pub(crate) fn placeholder(n: &str) -> Result<Value, String> {
    let (p, k) = n.split_at(1);
    let k: u32 = k.parse().map_err(|_| format!("`{n}` is no placeholder"))?;
    match p {
        "x" => Ok(Value(k)),
        "s" => Ok(Value(1 << 16 | k)),
        "c" => Ok(Value(2 << 16 | k)),
        _ => Err(format!("`{n}` is no placeholder")),
    }
}

/// The 32-bit word of template expression `e`, each placeholder's word
/// in `env`.
pub(crate) fn word(e: &Expr, env: &HashMap<Value, String>) -> Result<String, String> {
    let flags = HashMap::new();
    let w = Words {
        proc: "lemma",
        env,
        flags: &flags,
    };
    w.expr(&mir(e, &placeholder)?).map_err(|e| e.to_string())
}

/// The lemmas of instruction `i` matched as `m`: [`lemma`] (a shift by a
/// value's word after its steps, `crate::lift_shift`), or a division's
/// step, floor and end lemmas (`crate::lift_div`).
pub fn lemmas(i: &Ins, m: &Matched) -> Result<Vec<Certificate>, String> {
    match m.template {
        Template::Expr(_) | Template::Shift(..) => Ok(vec![lemma(i, m)?]),
        Template::Divide(..) => crate::lift_div::lemmas(i, m),
        Template::Load(_) => Err("a load's lemmas are lift_load's".into()),
    }
}

/// [`matched_in`] the lifter's table.
pub fn matched(i: &Ins) -> Result<Matched, String> {
    matched_in(&rule, i)
}

/// `e` with each variable `to` maps replaced by its expression (a name
/// `to` lacks stays).
pub fn subst(e: &Expr, to: &dyn Fn(&str) -> Option<Expr>) -> Expr {
    match &e.kind {
        ExprKind::Lit(_) => e.clone(),
        ExprKind::Var(n) => to(&n.text).unwrap_or_else(|| e.clone()),
        ExprKind::Not(a) => ops::not(subst(a, to)),
        ExprKind::Bin(op, a, b) => ops::bin(*op, subst(a, to), subst(b, to)),
        ExprKind::Shift(op, a, k) => Expr {
            kind: ExprKind::Shift(*op, Box::new(subst(a, to)), *k),
            span: e.span,
        },
        ExprKind::Wide(lane, args) => Expr {
            kind: ExprKind::Wide(*lane, Box::new(args.each_ref().map(|a| subst(a, to)))),
            span: e.span,
        },
    }
}

/// An R-MIR expression of `e`, each variable by `val`.
fn mir(e: &Expr, val: &dyn Fn(&str) -> Result<Value, String>) -> Result<MExpr, String> {
    Ok(match &e.kind {
        ExprKind::Lit(v) => MExpr::Lit(*v),
        ExprKind::Var(n) => MExpr::Val(val(&n.text)?),
        ExprKind::Not(a) => MExpr::Not(Box::new(mir(a, val)?)),
        ExprKind::Shift(op, a, k) => {
            let op = match op {
                ShiftOp::Left => MShift::Left,
                ShiftOp::Right => MShift::Right,
            };
            MExpr::Shift(op, Box::new(mir(a, val)?), *k)
        }
        ExprKind::Bin(op, a, b) => MExpr::Bin(*op, Box::new(mir(a, val)?), Box::new(mir(b, val)?)),
        ExprKind::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let args = [mir(a0, val)?, mir(a1, val)?, mir(b0, val)?, mir(b1, val)?];
            MExpr::Wide(*lane, Box::new(args))
        }
    })
}

/// The lemma of instruction `i` matched as `m` (its rule's template, as
/// built by [`matched`]): the claim above.
pub fn lemma(i: &Ins, m: &Matched) -> Result<Certificate, String> {
    instance(i, m, None, false)
}

/// An in-place step of a loop (`recant_lift::inplace`): the update `x op=
/// e`, `x` the word of operand `u` and `e` of operand `e`.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    /// The update operator.
    pub op: UpdateOp,
    /// The operand the updated variable holds.
    pub u: usize,
    /// The operand the update adds (xors, subtracts, turns by).
    pub e: usize,
}

/// The lemma of instruction `i` matched as `m`, emitted in place as the
/// update `step`: the claim above, the rule's word being the update's
/// (R-MIR's `apply`, [`crate::rmir_word::update`]). Two operands that are
/// one LLVM value (`fshl(u, u, n)`) are one operand.
pub fn update_lemma(i: &Ins, m: &Matched, step: Step) -> Result<Certificate, String> {
    instance(i, m, Some(step), false)
}

/// [`update_lemma`] where the update runs only under the even guard of
/// the operand it updates (`lift_loop`'s guarded rotations): the premise
/// that its bits' lowest bit is 0.
pub fn guarded_lemma(i: &Ins, m: &Matched, step: Step) -> Result<Certificate, String> {
    instance(i, m, Some(step), true)
}

fn instance(i: &Ins, m: &Matched, step: Option<Step>, even: bool) -> Result<Certificate, String> {
    let mut s = Script::new();
    let how = step.map_or_else(String::new, |t| format!(" in place, {:?}", t.op));
    let how = if even {
        format!("{how} under the even guard")
    } else {
        how
    };
    s.comment(&format!(
        "recant-smt lift-rule lemma: {}{how}\nclaim: under the preconditions, the rule's R-MIR word on the zero-extended operand bits is the zero extension of the LLVM reading's bits",
        m.rule.name
    ));
    let mut renamed = i.clone();
    let mut env: HashMap<String, V> = HashMap::new();
    let mut words: HashMap<Value, String> = HashMap::new();
    let mut inputs = Vec::new();
    let mut bits_of = Vec::new();
    for (k, (a, w)) in m.args.iter().enumerate() {
        let bits = match a {
            LArg::Local(_) => {
                let b = s.declare(&format!("b{k}"), Sort::Bv(*w));
                let p = s.declare(&format!("p{k}"), Sort::Bool);
                let x = s.declare(&format!("x{k}"), Sort::Bv(32));
                // the operand's word: below 2^w, and its bits unless it
                // is poison (freeze of poison may pick any word: the
                // lemma takes the lifted one)
                let same = eq(&x, &zext(32 - w, &b));
                let held = match m.rule.name {
                    "freeze" => same,
                    _ => app("=>", &[&not(&p), &same]),
                };
                s.assert_named(&format!("operand_{k}"), &and(&[held, below(&x, *w)]));
                env.insert(format!("a{k}"), llvm_bv::value(&b, &p, *w));
                words.insert(Value(k as u32), x.clone());
                inputs.push(x);
                b
            }
            LArg::Int(v) => lit(*w, *v),
            LArg::Poison | LArg::Undef => lit(*w, 0),
        };
        bits_of.push(bits);
    }
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    let v = llvm_bv::inst(&mut s, &env, &renamed)?;
    let got = match (&m.template, step) {
        (_, Some(t)) => {
            // one LLVM value as two operands is one word
            for (j, (a, _)) in m.args.iter().enumerate() {
                let same = m.args[..j]
                    .iter()
                    .position(|(b, _)| matches!(a, LArg::Local(_)) && b == a);
                if let Some(k) = same {
                    for v in ["b", "p", "x"] {
                        s.assert_named(
                            &format!("same_{v}{j}"),
                            &eq(&format!("{v}{j}"), &format!("{v}{k}")),
                        );
                    }
                }
            }
            let at = |k: usize| match &m.args[k].0 {
                LArg::Local(_) => words[&Value(k as u32)].clone(),
                LArg::Int(v) => lit(32, *v),
                LArg::Poison | LArg::Undef => lit(32, 0),
            };
            crate::rmir_word::update(t.op, &at(t.u), &at(t.e))
        }
        (Template::Expr(e), None) => word(e, &words)?,
        (Template::Shift(steps), None) => {
            if matches!(m.rule.form, Form::Funnel(_))
                && i.width >= 32
                && m.args.first() == m.args.get(1)
                && matches!(m.args.first(), Some((LArg::Local(_), _)))
            {
                for v in ["b", "p", "x"] {
                    s.assert_named(
                        &format!("same_{v}1"),
                        &eq(&format!("{v}1"), &format!("{v}0")),
                    );
                }
            }
            crate::lift_shift::word(&mut s, steps, &words)?
        }
        (Template::Divide(..) | Template::Load(_), None) => {
            return Err(format!(
                "{}: a division's lemmas are lift_div's, a load's lift_load's",
                m.rule.name
            ));
        }
    };
    let pre: Vec<String> = m
        .rule
        .pre
        .iter()
        .map(|p| match p {
            Pre::DivisorNonzero => not(&eq(&bits_of[1], &lit(m.args[1].1, 0))),
        })
        .collect();
    for (n, p) in pre.iter().enumerate() {
        s.assert_named(&format!("pre_{n}"), p);
    }
    if let (true, Some(t)) = (even, step) {
        let b = &bits_of[t.u];
        let w = m.args[t.u].1;
        s.assert_named(
            "guard_even",
            &eq(&app("bvand", &[b, &lit(w, 1)]), &lit(w, 0)),
        );
    }
    let premises = s.clone();
    let exact = app(
        "=>",
        &[&not(&v.poison), &eq(&got, &zext(32 - i.width, &v.bits))],
    );
    s.assert_named("rule_differs", &not(&and(&[exact, below(&got, i.width)])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule {}{how}", m.rule.name),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The word `x` is below `2^w`.
pub(crate) fn below(x: &str, w: u32) -> String {
    match w {
        32.. => "true".into(),
        w => app("bvult", &[x, &lit(32, 1 << w)]),
    }
}

/// Rename the local operands of `k` `a0, a1, …` in order (the value
/// operands; `llvm.abs`'s flag is a constant in the real IR).
pub(crate) fn rename_operands(k: &mut Kind) {
    let mut n = 0;
    let mut f = |a: &mut LArg| {
        if let LArg::Local(x) = a {
            *x = format!("a{n}");
        }
        n += 1;
    };
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => {
            f(a);
            f(b);
        }
        Kind::Select(c, a, b) => {
            f(c);
            f(a);
            f(b);
        }
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => f(a),
        Kind::NoPanic { c, .. } | Kind::Load { idx: c, .. } => f(c),
        Kind::Store { idx, val, .. } => {
            f(idx);
            f(val);
        }
        Kind::Intrinsic(_, args) => args.iter_mut().for_each(|(a, _)| f(a)),
        Kind::Call(_, args) => args.iter_mut().for_each(|(_, a)| f(a)),
    }
}
