//! The division's chain and its lemmas (#158, #366). Trusted code,
//! pinned by the `lift_div` tests. Z3 decides no lemma that links a
//! 32-bit run-time `bvudiv`/`bvurem` to anything else (crate README, The
//! solver), so a division by a run-time divisor is never one lemma. The
//! proof is given, Bend style, and checked:
//!
//! - **The chain** ([`chain`]): this checker's own composition of the rule
//!   table's templates (`recant_lift::rules::div_load`, `div_carry`,
//!   `div_take`, `div_end`): the load `R ^= a` on scratch `s0` (the
//!   remainder), then for each bit `i` from `w - 1` down the carry `Q ^=
//!   c_i` on scratch `s1` (the quotient) and the take `R -= t_i`. The
//!   structural check (`crate::lift_struct`) refuses a lifted division that
//!   is not this chain on two distinct scratch ancillas, so the index and
//!   the operands of each step chain by construction. A constant divisor
//!   is one expression (`div_const`) with no step. Its end lemma alone
//!   proves a `udiv` or a mask; a `urem` by a reciprocal is proved by its
//!   quotient lemma ([`quotient`]: the quotient expression inside it is the
//!   Euclid quotient of the dividend's word) and its end lemma with that
//!   quotient as a premise (as one lemma it took up to 81% of the attempt
//!   limit, split under 15%: the `lift_div_sweep` test).
//! - **The reading** is Euclid's (`crate::llvm_bv::euclid`): `q`, `r` with
//!   `zext(a) = q*b + r` and `r < b`.
//! - **Floor** at `i`, for a 64-bit `P`: `P <= zext(a >> i)` and
//!   `zext(a >> i) - P < b`. Take `P_i = (q >> i) * b` (so `P_w = 0` and
//!   `P_i = 2 P_{i+1} + q_i b`). Floor at 0 with `P_0 = q*b` is the
//!   reading itself (the end lemma states it).
//! - **Up lemma** `i` (reading only): floor at `i` with `P_i = 2 P + q_i
//!   b`, and `P <= zext(a)`, give floor at `i + 1` with `P`. So floor holds
//!   at every `i`, bottom up.
//! - **Step lemma** `i` (the carry and the take at `i`, applied as the
//!   template states them): from `zext(R) = zext(a) - P * 2^(i+1)` (`P`
//!   no more than `zext(a >> (i+1))`), floor at `i` with `2 P + q_i b`,
//!   and bit `i` of `Q` clear, the carry sets bit `i` of `Q` to `q_i` and
//!   the take leaves `zext(R') = zext(a) - P_i * 2^i`. Top down from the
//!   load (`R = a`, `Q = 0`, `P_w = 0`), each step sets only its own bit
//!   of `Q`, so after the last `R = a - q*b = r` and `Q = q`.
//! - **End lemma** (the instruction): from those facts on `R` and `Q`, the
//!   end template's word is the reading's bits unless poison, and below
//!   `2^w`.
//!
//! The composition is the checker's induction over `i` (the lemmas are
//! instances of it). Three hypotheses rest on that argument alone: the up
//! lemmas' `P <= zext(a)` (`P_{i+1} = (q >> (i+1))*b <= q*b <= a`), the
//! step lemmas' clear bit `i` of `Q` (only the steps above set bits, each
//! its own), and the end lemma's `R` and `Q` (the step lemmas' claims, `Q`
//! below `2^w` as only bits below `w` are set). Poison operands: the chain
//! holds for the operands' words, with their own Euclid pair, which exists
//! as `b != 0` (it gives the bounds; the words are the bits when no operand
//! is poison).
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
use recant_lift::rules::{Pre, div_carry, div_const, div_end, div_load, div_take};
use recant_lift::walk::update;
use recant_mir::ir::Value;
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use std::collections::HashMap;

/// The chain of a `w`-bit division of `a` by `b` on the scratch
/// placeholders (`s0` the remainder, `s1` the quotient): the steps, top
/// down, and the end's expression; no step for a constant divisor.
pub fn chain(d: Div, w: u32, a: &Arg, b: &Arg) -> (Vec<Stmt>, Expr) {
    if let Some(e) = b.k.and_then(|c| div_const(d, w, a, c)) {
        return (Vec::new(), e);
    }
    let (r, q) = (scratch(0), scratch(1));
    let mut steps = vec![update(UpdateOp::Xor, &r, div_load(a))];
    for i in (0..w).rev() {
        steps.push(update(UpdateOp::Xor, &q, div_carry(i, b, ops::var(&r))));
        steps.push(update(UpdateOp::Sub, &r, div_take(i, b, ops::var(&q))));
    }
    (steps, div_end(d, ops::var(&q), ops::var(&r)))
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

/// The scratch placeholder's word `s<k>` in `env`.
fn key(k: u32) -> Value {
    Value(1 << 16 | k)
}

/// Template step `st` applied to the words in `env` (R-MIR's `apply`,
/// [`crate::rmir_word::update`]): its target's word after it.
fn apply(st: &Stmt, env: &mut HashMap<Value, String>) -> Result<String, String> {
    let StmtKind::Update { op, x, e } = &st.kind else {
        return Err("a division step is not an update".into());
    };
    let t = crate::lift_rules::placeholder(&x.text)?;
    let old = env
        .get(&t)
        .cloned()
        .ok_or(format!("`{}` has no word", x.text))?;
    let new = crate::rmir_word::update(*op, &old, &word(e, env)?);
    env.insert(t, new.clone());
    Ok(new)
}

/// Step lemma `i` of `m`'s chain.
fn step(m: &Matched, w: u32, i: u32, steps: &[Stmt]) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div step lemma: {} bit {i} of {w}\nclaim: the carry sets the quotient's bit, and the take keeps the remainder of the bits so far",
        m.rule.name
    ));
    let (mut env, xs) = words(&mut s, m, w);
    let r = s.declare(&scratch(0), Sort::Bv(32));
    let qw = s.declare(&scratch(1), Sort::Bv(32));
    env.insert(key(0), r.clone());
    env.insert(key(1), qw.clone());
    let p = s.declare("p", Sort::Bv(64));
    let q = s.declare("q", Sort::Bool);
    let hi = z(&app("bvlshr", &[&xs[0], &lit(32, u64::from(i + 1))]));
    s.assert_named("above_le", &app("bvule", &[&p, &hi]));
    let taken = app("bvshl", &[&p, &lit(64, u64::from(i + 1))]);
    s.assert_named("above", &eq(&z(&r), &app("bvsub", &[&z(&xs[0]), &taken])));
    let p0 = next(&p, &q, &xs[1]);
    s.assert_named("floor", &floor(&xs[0], &xs[1], i, &p0));
    s.assert_named("bit_clear", &eq(&extract(i, i, &qw), &lit(1, 0)));
    let at = 1 + 2 * (w - 1 - i) as usize;
    let (Some(carry), Some(take)) = (steps.get(at), steps.get(at + 1)) else {
        return Err(format!("{}: no step {i}", m.rule.name));
    };
    let premises = s.clone();
    let q2 = apply(carry, &mut env)?;
    let r2 = apply(take, &mut env)?;
    let bit = ite(&q, &lit(32, 1 << i), &lit(32, 0));
    let left = app(
        "bvsub",
        &[&z(&xs[0]), &app("bvshl", &[&p0, &lit(64, u64::from(i))])],
    );
    let claim = and(&[eq(&q2, &app("bvxor", &[&qw, &bit])), eq(&z(&r2), &left)]);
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

/// What the end lemma takes from the lemmas before it.
#[derive(Clone, Copy, PartialEq)]
enum Facts {
    /// The chain's `R` and `Q`.
    Chain,
    /// Nothing: a division by a constant in one lemma.
    None,
    /// A `urem` by the constant `c`: its quotient `c0`, from [`quotient`].
    Quotient(u32),
}

/// The end lemma of instruction `i`.
fn end(i: &Ins, m: &Matched, result: &Expr, facts: Facts) -> Result<Certificate, String> {
    let w = i.width;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div end lemma: {}\nclaim: from the chain's remainder and quotient (a constant divisor: none), the end's word is the Euclid reading's bits",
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
    // the chain's facts (none for a constant divisor): the remainder below
    // the divisor, the quotient below 2^w, and both the reading's when no
    // operand is poison
    if let Facts::Quotient(c) = facts {
        // the quotient lemma's claim, built by the same function: `c0` is
        // the quotient of the word
        let c0 = s.declare("c0", Sort::Bv(32));
        words.insert(Value(2 << 16), c0.clone());
        let q0 = word_quotient(&mut s, &bits[0].1, w, c);
        s.assert_named("quotient", &eq(&c0, &q0));
    }
    if facts == Facts::Chain {
        let (s0, s1) = (
            s.declare(&scratch(0), Sort::Bv(32)),
            s.declare(&scratch(1), Sort::Bv(32)),
        );
        words.insert(key(0), s0.clone());
        words.insert(key(1), s1.clone());
        s.assert_named("rem_below", &app("bvult", &[&s0, &bits[1].1]));
        s.assert_named("quot_below", &below(&s1, w));
        let held = and(&[eq(&s0, &zext(32 - w, &r)), eq(&s1, &zext(32 - w, &q))]);
        s.assert_named("chain", &app("=>", &[&and(&ok), &held]));
    }
    let got = word(result, &words).map_err(|e| format!("{}: the end: {e}", m.rule.name))?;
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
    let what = match facts {
        Facts::Chain => "end",
        Facts::None => "by a constant",
        Facts::Quotient(_) => "by a constant from its quotient",
    };
    Ok(cert(
        format!("lift-div {} {what}", m.rule.name),
        &premises,
        &s,
    ))
}

/// The lemmas of division `i` matched as `m`: `w` step lemmas, `w - 1`
/// up lemmas and the end lemma; for a constant divisor (no step) the end
/// lemma alone, or for a `urem` by a reciprocal its [`quotient`] lemma and
/// the end lemma from it (#366: Z3 decides the two far below the one).
pub fn lemmas(i: &Ins, m: &Matched) -> Result<Vec<Certificate>, String> {
    let Template::Divide(steps, result) = &m.template else {
        return Err(format!("{}: not a division", m.rule.name));
    };
    let w = i.width;
    let mut out = Vec::new();
    if !steps.is_empty() {
        for k in 0..w {
            out.push(step(m, w, k, steps)?);
        }
        out.extend((0..w - 1).map(|k| up(m, w, k)));
        out.push(end(i, m, result, Facts::Chain)?);
        return Ok(out);
    }
    // a `urem`'s `a - qe * k`: the quotient `qe` is the template's own,
    // whatever it is, so the two lemmas prove exactly what is lifted
    let args = placeholders(&m.args);
    let split = match (m.rule.name, args[1].k, &result.kind) {
        ("urem", Some(c), ExprKind::Bin(BinOp::Sub, _, p)) => match &p.kind {
            ExprKind::Bin(BinOp::Mul, qe, k) if matches!(k.kind, ExprKind::Lit(_)) => {
                let rest = replaced(result, qe, &ops::var("c0"));
                Some((c & ops::mask(w), (**qe).clone(), rest))
            }
            _ => None,
        },
        _ => None,
    };
    match split {
        Some((c, qe, rest)) => {
            out.push(quotient(m, w, c, &qe)?);
            out.push(end(i, m, &rest, Facts::Quotient(c))?);
        }
        None => out.push(end(i, m, result, Facts::None)?),
    }
    Ok(out)
}

/// The quotient lemma of a `urem` by the constant `c` lifted as a
/// reciprocal: the quotient expression `qe` it holds is the Euclid
/// quotient of the dividend's word (any word below `2^w`, so poison too).
fn quotient(m: &Matched, w: u32, c: u32, qe: &Expr) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-div quotient lemma: {} by {c} at {w} bits\nclaim: the reciprocal's quotient is the Euclid quotient of the dividend's word",
        m.rule.name
    ));
    let (env, xs) = words(&mut s, m, w);
    let q = word_quotient(&mut s, &xs[0], w, c);
    let got = word(qe, &env)?;
    let premises = s.clone();
    s.assert_named("quotient_differs", &not(&eq(&got, &q)));
    Ok(cert(
        format!("lift-div {} quotient by a constant", m.rule.name),
        &premises,
        &s,
    ))
}

/// The Euclid quotient of the dividend's word `x` (its low `w` bits) by
/// the constant `c`, zero-extended to 32 bits: what [`quotient`] claims of
/// the quotient expression and what the `urem`'s end lemma assumes of
/// `c0`, one term built here for both.
fn word_quotient(s: &mut Script, x: &str, w: u32, c: u32) -> String {
    let x = extract(w - 1, 0, x);
    let (q, _) = llvm_bv::euclid(s, "word", &x, &lit(w, u64::from(c)), w);
    zext(32 - w, &q)
}

/// `e` with each subexpression equal to `from` replaced by `to`.
fn replaced(e: &Expr, from: &Expr, to: &Expr) -> Expr {
    if e == from {
        return to.clone();
    }
    let mut out = e.clone();
    match &mut out.kind {
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => **a = replaced(a, from, to),
        ExprKind::Bin(_, a, b) => {
            **a = replaced(a, from, to);
            **b = replaced(b, from, to);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) => {}
    }
    out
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
