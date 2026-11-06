//! The restoring division's chain and its lemmas (#158). Trusted code,
//! pinned by the `lift_div` tests. Z3 decides no lemma that links a
//! 32-bit run-time `bvudiv`/`bvurem` to anything else (crate README, The
//! solver), so a division is never one lemma. The proof is given, Bend
//! style, and checked:
//!
//! - **The chain** ([`chain`]): this checker's own composition of the rule
//!   table's step templates (`recant_lift::rules::div_step`, `div_carry`,
//!   `div_end`), top down: step `i` (from `w - 1` to 0) writes scratch
//!   `s_i` from 0 and reads `s_{i+1}` (0 above the top). The structural
//!   check (`crate::lift_struct`) refuses a lifted division that is not
//!   this chain on its scratch ancillas, so the index and the operands of
//!   each step chain by construction.
//! - **The reading** is Euclid's (`crate::llvm_bv::euclid`): `q`, `r` with
//!   `zext(a) = q*b + r` and `r < b`.
//! - **Floor** at `i`, for a 64-bit `P`: `P <= zext(a >> i)` and
//!   `zext(a >> i) - P < b`. Take `P_i = (q >> i) * b` (so `P_w = 0` and
//!   `P_i = 2 P_{i+1} + q_i b`). Floor at 0 with `P_0 = q*b` is the
//!   reading itself (the end lemma states it).
//! - **Up lemma** `i` (reading only): floor at `i` with `P_i = 2 P + q_i
//!   b`, and `P <= zext(a)`, give floor at `i + 1` with `P`. So floor holds
//!   at every `i`, bottom up.
//! - **Step lemma** `i` (the template at `i`): from `zext(a >> (i+1))`
//!   equal to `P` plus `zext(R)` (`P` no more than it) and floor at `i`
//!   with `2 P + q_i b`, the step's word `R'` has
//!   `zext(R') = zext(a >> i) - P_i`, and the carry's word is `q_i`. Top
//!   down from `R = 0` and `P_w = 0` at the top bit, every scratch `s_i`
//!   holds `zext(a >> i) - P_i`, so `s_0 = r < b` and the carries are
//!   `q`'s bits.
//! - **End lemma** (the instruction): from those facts on the carries and
//!   `s_0`, the end template's word is the reading's bits unless poison,
//!   and below `2^w`.
//!
//! The composition is the checker's induction over `i` (the lemmas are
//! instances of it). Two hypotheses rest on that argument alone: the up
//! lemmas' `P <= zext(a)` (`P_{i+1} = (q >> (i+1))*b <= q*b <= a`), and
//! the end lemma's carries and `s_0` (the step lemmas' claims, on the
//! template's own result: each carry in it is the step lemmas' carry). Poison operands: the chain holds for the operands'
//! words, with their own Euclid pair, which exists as `b != 0` (it gives
//! the bounds; the words are the bits when no operand is poison).
//! Precondition: the divisor is neither 0 nor poison (LLVM's undefined
//! behaviour, `crate::llvm_walk`).

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_rules::{Matched, Template, below, operand, placeholders, rename_operands};
use crate::lift_rules::{scratch, word};
use crate::llvm_bv;
use crate::llvm_ir::{Arg as LArg, Ins};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, not, zext};
use recant_lift::llvm::Div;
use recant_lift::ops::{self, Arg};
use recant_lift::rules::{Pre, div_carry, div_end, div_step};
use recant_lift::walk::update;
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use std::collections::HashMap;

/// The remainder before step `i` of a `w`-bit chain: scratch `s_{i+1}`,
/// or 0 above the top bit.
fn before(i: u32, w: u32) -> Expr {
    match i + 1 {
        n if n >= w => ops::lit(0),
        n => ops::var(&scratch(n as usize)),
    }
}

/// The chain of a `w`-bit division of `a` by `b` on the scratch
/// placeholders: the steps, top down, and the end's expression.
pub fn chain(d: Div, w: u32, a: &Arg, b: &Arg) -> (Vec<Stmt>, Expr) {
    let steps = (0..w)
        .rev()
        .map(|i| {
            update(
                UpdateOp::Xor,
                &scratch(i as usize),
                div_step(i, a, b, before(i, w)),
            )
        })
        .collect();
    let carries = (0..w).map(|i| div_carry(i, a, b, before(i, w))).collect();
    (steps, div_end(d, carries, ops::var(&scratch(0))))
}

fn z(x: &str) -> String {
    zext(32, x)
}

/// The operands' words: a placeholder's, declared below `2^w` (the
/// divisor not 0), or a constant's.
fn words(s: &mut Script, m: &Matched, w: u32) -> (HashMap<Value, String>, Vec<String>) {
    let mut env = HashMap::new();
    let mut xs = Vec::new();
    for (k, (a, _)) in m.args.iter().enumerate().take(2) {
        let x = match a {
            LArg::Local(_) => {
                let x = s.declare(&operand(k), Sort::Bv(32));
                s.assert_named(&format!("operand_{k}"), &below(&x, w));
                env.insert(Value(k as u32), x.clone());
                x
            }
            LArg::Int(v) => lit(32, *v),
            LArg::Poison | LArg::Undef => lit(32, 0),
        };
        xs.push(x);
    }
    if m.rule.pre.contains(&Pre::DivisorNonzero) {
        s.assert_named("pre_0", &not(&eq(&xs[1], &lit(32, 0))));
    }
    (env, xs)
}

/// Floor at `i` with `p`: `p <= zext(a >> i)`, `zext(a >> i) - p < b`.
fn floor(a: &str, b: &str, i: u32, p: &str) -> String {
    let lo = z(&app("bvlshr", &[a, &lit(32, u64::from(i))]));
    and(&[
        app("bvule", &[p, &lo]),
        app("bvult", &[&app("bvsub", &[&lo, p]), &z(b)]),
    ])
}

/// `2 p + (q ? b : 0)`, 64-bit.
fn next(p: &str, q: &str, b: &str) -> String {
    let qb = ite(q, &z(b), &lit(64, 0));
    app("bvadd", &[&app("bvshl", &[p, &lit(64, 1)]), &qb])
}

/// A lemma; a counterexample shows every constant the script declares.
fn cert(name: String, premises: &Script, s: &Script) -> Certificate {
    let inputs = s
        .text()
        .lines()
        .filter_map(|l| l.strip_prefix("(declare-const ")?.split(' ').next())
        .map(str::to_string)
        .collect();
    Certificate {
        claim: Claim::LiftRule,
        name,
        query: two_checks(premises, s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// Step lemma `i` of `m`'s chain.
fn step(m: &Matched, w: u32, i: u32, steps: &[Stmt]) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div step lemma: {} bit {i} of {w}\nclaim: the step keeps the remainder of the bits so far, and its carry is the quotient's bit",
        m.rule.name
    ));
    let (mut env, xs) = words(&mut s, m, w);
    let r = match i + 1 < w {
        true => {
            let r = s.declare(&scratch(i as usize + 1), Sort::Bv(32));
            env.insert(Value(1 << 16 | (i + 1)), r.clone());
            r
        }
        false => lit(32, 0),
    };
    let p = s.declare("p", Sort::Bv(64));
    let q = s.declare("q", Sort::Bool);
    let hi = z(&app("bvlshr", &[&xs[0], &lit(32, u64::from(i + 1))]));
    s.assert_named("above_le", &app("bvule", &[&p, &hi]));
    s.assert_named("above", &eq(&hi, &app("bvadd", &[&p, &z(&r)])));
    let p0 = next(&p, &q, &xs[1]);
    s.assert_named("floor", &floor(&xs[0], &xs[1], i, &p0));
    let Some(StmtKind::Update { e, .. }) = steps.get((w - 1 - i) as usize).map(|t| &t.kind) else {
        return Err(format!("{}: no step {i}", m.rule.name));
    };
    let args = placeholders(&m.args);
    let carry = div_carry(i, &args[0], &args[1], before(i, w));
    let (got, c) = (word(e, &env)?, word(&carry, &env)?);
    let premises = s.clone();
    let lo = z(&app("bvlshr", &[&xs[0], &lit(32, u64::from(i))]));
    let claim = and(&[
        eq(&z(&got), &app("bvsub", &[&lo, &p0])),
        eq(&c, &ite(&q, &lit(32, 1), &lit(32, 0))),
    ]);
    s.assert_named("step_differs", &not(&claim));
    Ok(cert(
        format!("lift-div {} step {i}/{w}", m.rule.name),
        &premises,
        &s,
    ))
}

/// Up lemma `i` at width `w` (the reading's floor, one bit up).
fn up(m: &Matched, w: u32, i: u32) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div floor lemma: {} bit {i} of {w}\nclaim: the reading's floor at bit {i} gives it at bit {}",
        m.rule.name,
        i + 1
    ));
    let (_, xs) = words(&mut s, m, w);
    let p = s.declare("p", Sort::Bv(64));
    let q = s.declare("q", Sort::Bool);
    s.assert_named("p_le", &app("bvule", &[&p, &z(&xs[0])]));
    s.assert_named("floor", &floor(&xs[0], &xs[1], i, &next(&p, &q, &xs[1])));
    let premises = s.clone();
    s.assert_named("floor_up_fails", &not(&floor(&xs[0], &xs[1], i + 1, &p)));
    cert(
        format!("lift-div {} floor {i}/{w}", m.rule.name),
        &premises,
        &s,
    )
}

/// The end lemma of instruction `i`.
fn end(i: &Ins, m: &Matched, result: &Expr) -> Result<Certificate, String> {
    let w = i.width;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div end lemma: {}\nclaim: from the chain's carries and last remainder, the end's word is the Euclid reading's bits",
        m.rule.name
    ));
    let mut env = HashMap::new();
    let mut words = HashMap::new();
    let mut ok = Vec::new();
    let mut bits = Vec::new();
    for (k, (a, aw)) in m.args.iter().enumerate() {
        let (b, x) = match a {
            LArg::Local(_) => {
                let b = s.declare(&format!("b{k}"), Sort::Bv(*aw));
                let p = s.declare(&format!("p{k}"), Sort::Bool);
                let x = s.declare(&operand(k), Sort::Bv(32));
                let same = app("=>", &[&not(&p), &eq(&x, &zext(32 - aw, &b))]);
                s.assert_named(&format!("operand_{k}"), &and(&[same, below(&x, *aw)]));
                env.insert(format!("a{k}"), llvm_bv::value(&b, &p, *aw));
                words.insert(Value(k as u32), x.clone());
                ok.push(not(&p));
                (b, x)
            }
            LArg::Int(v) => (lit(*aw, *v), lit(32, *v)),
            LArg::Poison | LArg::Undef => (lit(*aw, 0), lit(32, 0)),
        };
        bits.push((b, x));
    }
    let mut renamed = i.clone();
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    let (v, q, r) = llvm_bv::division(&mut s, &env, &renamed)?;
    let divisor = bits[1].0.clone();
    let poisoned = match &m.args[1].0 {
        LArg::Poison => "true".into(),
        _ => env.get("a1").map_or("false".into(), |v| v.poison.clone()),
    };
    if m.rule.pre.contains(&Pre::DivisorNonzero) {
        let nonzero = not(&eq(&divisor, &lit(w, 0)));
        s.assert_named("pre_0", &and(&[not(&poisoned), nonzero]));
    }
    // the chain's facts: each carry 0 or 1, the last remainder below the
    // divisor, and both the reading's when no operand is poison
    let s0 = s.declare(&scratch(0), Sort::Bv(32));
    words.insert(Value(1 << 16), s0.clone());
    let mut held = vec![eq(&s0, &zext(32 - w, &r))];
    for k in 0..w {
        let c = s.declare(&format!("c{k}"), Sort::Bv(32));
        s.assert_named(&format!("carry_{k}"), &app("bvule", &[&c, &lit(32, 1)]));
        held.push(eq(&c, &zext(31, &extract(k, k, &q))));
        words.insert(Value(2 << 16 | k), c);
    }
    s.assert_named("rem_below", &app("bvult", &[&s0, &bits[1].1]));
    s.assert_named("chain", &app("=>", &[&and(&ok), &and(&held)]));
    // the template's own result, each carry (as the step lemmas state it)
    // in place of `c<k>`: any other read of a scratch has no word here
    let args = placeholders(&m.args);
    let carry: Vec<Expr> = (0..w)
        .map(|k| div_carry(k, &args[0], &args[1], before(k, w)))
        .collect();
    let end = carried(result, &carry);
    let got = word(&end, &words).map_err(|e| format!("{}: the end: {e}", m.rule.name))?;
    let premises = s.clone();
    let zb = |x: &str| zext(64 - w, x);
    let qb = mul(64, &zb(&q), &zb(&divisor));
    let base = and(&[
        app("bvule", &[&qb, &zb(&bits[0].0)]),
        app(
            "bvult",
            &[&app("bvsub", &[&zb(&bits[0].0), &qb]), &zb(&divisor)],
        ),
    ]);
    let exact = app("=>", &[&not(&v.poison), &eq(&got, &zext(32 - w, &v.bits))]);
    let claim = and(&[exact, below(&got, w), base]);
    s.assert_named("end_differs", &not(&claim));
    Ok(cert(format!("lift-div {} end", m.rule.name), &premises, &s))
}

/// `e` with each subexpression equal to `carry[k]` replaced by `c<k>`.
fn carried(e: &Expr, carry: &[Expr]) -> Expr {
    if let Some(k) = carry.iter().position(|c| c == e) {
        return ops::var(&format!("c{k}"));
    }
    let mut out = e.clone();
    match &mut out.kind {
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => **a = carried(a, carry),
        ExprKind::Bin(_, a, b) => {
            **a = carried(a, carry);
            **b = carried(b, carry);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) => {}
    }
    out
}

/// The lemmas of division `i` matched as `m`: `w` step lemmas, `w - 1`
/// up lemmas, the end lemma.
pub fn lemmas(i: &Ins, m: &Matched) -> Result<Vec<Certificate>, String> {
    let Template::Divide(steps, result) = &m.template else {
        return Err(format!("{}: not a division", m.rule.name));
    };
    let w = i.width;
    let mut out = Vec::new();
    for k in 0..w {
        out.push(step(m, w, k, steps)?);
    }
    out.extend((0..w - 1).map(|k| up(m, w, k)));
    out.push(end(i, m, result)?);
    Ok(out)
}

/// The pin of the Euclid reading itself: at width `w`, for `b != 0`, it
/// gives SMT-LIB's `bvudiv` and `bvurem` (a Z3 test runs it at 8 bits,
/// where Z3 decides it at once).
pub fn reading_pin(w: u32) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div reading pin: {w} bits\nclaim: for b != 0 the Euclid reading is bvudiv and bvurem"
    ));
    let a = s.declare("a", Sort::Bv(w));
    let b = s.declare("b", Sort::Bv(w));
    s.assert_named("pre_0", &not(&eq(&b, &lit(w, 0))));
    let (q, r) = llvm_bv::euclid(&mut s, "pin", &a, &b, w);
    let premises = s.clone();
    let same = and(&[
        eq(&q, &app("bvudiv", &[&a, &b])),
        eq(&r, &app("bvurem", &[&a, &b])),
    ]);
    s.assert_named("readings_differ", &not(&same));
    cert(format!("lift-div reading pin {w}"), &premises, &s)
}
