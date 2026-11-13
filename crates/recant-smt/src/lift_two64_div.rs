//! The lemma of a 64-bit division by a constant (#498,
//! `crate::llvm_two64_div`'s group): `sdiv` or `srem i64 a, d`, `d` from
//! 3 to `2^31 - 1` and no power of two.
//!
//! **The 64-bit reading.** Z3 decides no claim that links `bvsdiv`,
//! `bvudiv` or `bvurem` by such a constant at 64 bits to anything else:
//! the group against `bvsdiv` is `unknown` at the attempt limit, and so is
//! even `x = (x / d) d + x % d` for `bvudiv` at 32 bits (#498 measured
//! each one). So the lemma reads the 64-bit instruction as Euclid's
//! (`crate::llvm_bv::euclid`, #158, at 64 bits): `u = |a|` (`a`, or `0 -
//! a` when `a < 0`; `2^63` for the least `a`), fresh `q` and `r` with
//! `u = q d + r` in 128 bits and `r < d`, then `sdiv` is `q` and `srem`
//! is `r`, each negated when `a < 0`. For `d > 0` the pair is unique, and
//! LLVM's `sdiv` rounds toward zero and its `srem` has the dividend's
//! sign, so this is LangRef's meaning exactly (a Z3 test pins it against
//! `bvsdiv` and `bvsrem` at 8 bits, every dividend and divisor). `exact`
//! makes `sdiv` poison when `r` is not 0.
//!
//! **The plan.** Five lemmas, each proved exactly, and the group's lemma,
//! proved in its abstract form (the products by `d` uninterpreted,
//! `crate::smtlib::abstract_products`) with their instances as premises:
//!
//! - **stage** (general): one stage of the group keeps the invariant
//!   `V = Q d + r, r < d` when `V` takes the next bit (`V' = 2 V + b`)
//!   and `Q` the stage's quotient bit (`Q' = 2 Q + c`);
//! - **chain** (this group): the instances of **stage** for the group's
//!   stages, from the first `k0` bits of `|a|` to all 64, give
//!   `|a| = G d + R` and `R < d`, `G` the stage's quotient bits and `R`
//!   the last remainder. Each instance's conclusion is the next one's premise, the
//!   same term, so they chain without arithmetic;
//! - **signs** (this group): bit by bit, the group's magnitude is `|a|`
//!   of the operand's words, its result words are `G` (`R`) negated when
//!   `a < 0`, and for `sdiv` the words of `G` are `v.q32`, `v.q64`, with
//!   **chain**'s claim as a premise (together in one query they are
//!   `unknown` at the limit);
//! - **ring** (general): `(x d + r) - (y d + t) = (x - y) d + (r - t)`;
//! - **core** (general): a 65-bit signed `k` (in 128 bits) with `-d < k
//!   d < d` is 0; its instance is `k = x - y`.
//!
//! The group's lemma has **chain**'s claim, the reading's Euclid pair and
//! the instances of **ring** and **core** for the two pairs: then `G = q`
//! and `R = r`, and the group's sign step gives the words. Z3 decides each
//! part far below the attempt limit (#498: the whole claim in one query is
//! `unknown`). Sound as #496's plan: each instance holds of `bvmul` by
//! its lemma, so `bvmul` is one of the functions the abstract form ranges
//! over.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Kind};
use crate::llvm_two64::Group;
use crate::llvm_two64_div::{divisor, first, stage};
use crate::llvm_two64_groups::Grp;
use crate::smtlib::{Script, Sort, and, app, dmul_exact, eq, extract, ite, lit, not, or, zext};
use std::collections::HashMap;

/// Whether `g` is a division of this plan, and its divisor.
fn division(g: &Group) -> Option<(bool, u64)> {
    match &g.wide.kind {
        Kind::Bin {
            op, b: Arg::Int(d), ..
        } if g.wide.width == 64 && (op == "sdiv" || op == "srem") && divisor(*d) => {
            Some((op == "srem", *d))
        }
        _ => None,
    }
}

/// Whether `g`'s lemma is this plan's.
pub(crate) fn applies(g: &Group) -> bool {
    division(g).is_some()
}

/// `x`, `w` bits, zero-extended to 128.
fn z(x: &str, w: u32) -> String {
    zext(128 - w, x)
}

/// The products by `d`: `(dmul x)` in the group's lemma (uninterpreted in
/// its abstract form), `(bvmul x d)` in the exact lemmas.
type Times<'a> = &'a dyn Fn(&str) -> String;

fn add(a: &str, b: &str) -> String {
    app("bvadd", &[a, b])
}

/// The invariant `V = Q d + r` (128 bits), `r < d`.
fn inv(t: Times, d: u64, (v, q, r): (&str, &str, &str)) -> String {
    and(&[
        eq(v, &add(&t(q), &z(r, 32))),
        app("bvult", &[r, &lit(32, d)]),
    ])
}

/// A stage: from the invariant of `(v, q, r)`, with `v2 = 2 v + b` and
/// `q2 = 2 q + c`, the invariant of `(v2, q2, r2)`.
fn step(
    t: Times,
    d: u64,
    from: (&str, &str, &str),
    to: (&str, &str, &str),
    (b, c): (&str, &str),
) -> String {
    let two = |x: &str| app("bvmul", &[x, &lit(128, 2)]);
    app(
        "=>",
        &[
            &and(&[
                inv(t, d, from),
                eq(to.0, &add(&two(from.0), &z(b, 1))),
                eq(to.1, &add(&two(from.1), &z(c, 1))),
            ]),
            &inv(t, d, to),
        ],
    )
}

/// The ring identity of `(x, r)` and `(y, t)` (64-bit words).
fn ring(m: Times, (x, r): (&str, &str), (y, t): (&str, &str)) -> String {
    let w = |a: &str| z(a, 64);
    let sub = |a: &str, b: &str| app("bvsub", &[a, b]);
    eq(
        &sub(&add(&m(&w(x)), &w(r)), &add(&m(&w(y)), &w(t))),
        &add(&m(&sub(&w(x), &w(y))), &sub(&w(r), &w(t))),
    )
}

/// The core: a 128-bit `k` that is a 65-bit signed word (its high 64
/// bits copy bit 64), with `-d < k d < d`, is 0. (Z3 decides it so;
/// stated on `zext(x) - zext(y)` it is `unknown` at the attempt limit.)
fn core(m: Times, d: u64, k: &str) -> String {
    let kd = m(k);
    let dd = lit(128, d);
    let ones = app("bvnot", &[&lit(64, 0)]);
    let top = eq(&extract(64, 64, k), &lit(1, 1));
    let range = eq(&extract(127, 64, k), &ite(&top, &ones, &lit(64, 0)));
    let small = and(&[
        range,
        app("bvslt", &[&kd, &dd]),
        app("bvsgt", &[&kd, &app("bvneg", &[&dd])]),
    ]);
    app("=>", &[&small, &eq(k, &lit(128, 0))])
}

/// A general lemma of the plan: `claim` over `decls`.
fn general(name: &str, what: &str, decls: &[(&str, u32)], claim: &str) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma (two-word division plan): {name}\nclaim: {what}"
    ));
    for (n, w) in decls {
        s.declare(n, Sort::Bv(*w));
    }
    let premises = s.clone();
    s.assert_named("plan_differs", &not(claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word division plan {name}"),
        query: two_checks(&premises, &s),
        inputs: decls.iter().map(|(n, _)| n.to_string()).collect(),
        lemmas: Vec::new(),
        refine: None,
    }
}

/// **stage** by `d`: one stage of the group's own builder
/// (`crate::llvm_two64_div::stage`) on fresh words.
fn stage_lemma(d: u64) -> Result<Certificate, String> {
    let exact = |x: &str| app("bvmul", &[x, &lit(128, d)]);
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma (two-word division plan): stage\nclaim: one stage of the restoring division by {d} keeps V = Q d + r, r < d"
    ));
    let names = ["x_r", "x_s", "v", "q", "v2", "q2"];
    for (n, w) in names.iter().zip([32, 32, 128, 128, 128, 128]) {
        s.declare(n, Sort::Bv(w));
    }
    let (m, r2) = template(&mut s, d, "x_r", "x_s")?;
    let claim = step(
        &exact,
        d,
        ("v", "q", "x_r"),
        ("v2", "q2", &r2),
        (&extract(31, 31, "x_s"), &extract(31, 31, &m)),
    );
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule two-word division plan stage".into(),
        query: two_checks(&premises, &s),
        inputs: names.map(String::from).to_vec(),
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The general lemmas by `d`: **stage**, **ring** and **core**.
fn lemmas(d: u64) -> Result<Vec<Certificate>, String> {
    let exact = |x: &str| app("bvmul", &[x, &lit(128, d)]);
    Ok(vec![
        stage_lemma(d)?,
        general(
            "ring",
            &format!("(x {d} + r) - (y {d} + t) = (x - y) {d} + (r - t)"),
            &[("x", 64), ("r", 64), ("y", 64), ("t", 64)],
            &ring(&exact, ("x", "r"), ("y", "t")),
        ),
        general(
            "core",
            &format!("a 65-bit signed k with -{d} < k {d} < {d} is 0"),
            &[("k", 128)],
            &core(&exact, d, "k"),
        ),
    ])
}

/// The group's terms of the plan, read in a script.
struct Terms {
    /// `|a|` as the group's words, `concat(v.uh, v.ul)`.
    u: String,
    /// The quotient bits, a 64-bit word.
    g: String,
    /// The last remainder, 32 bits.
    r: String,
    /// The chain's premises (the **stage** instances).
    steps: Vec<String>,
    /// For `sdiv`: the group's quotient words are `g`.
    words: Option<String>,
    /// The group's magnitude is `|a|`, and its result words are `g` or
    /// `r` negated when `a < 0` (bit-level facts, decided exactly).
    signs: String,
}

/// One stage of the group's own builder (`crate::llvm_two64_div::stage`)
/// read in `s` on the remainder `r` and the bits `x` (32-bit terms, not
/// poison): its mask and its next remainder.
fn template(s: &mut Script, d: u64, r: &str, x: &str) -> Result<(String, String), String> {
    let mut g = Grp::new("r");
    let (xr, xs) = (Arg::Local("x_r".into()), Arg::Local("x_s".into()));
    stage(&mut g, 0, (xr, xs), None, d, true);
    let mut env = HashMap::new();
    env.insert("x_r".to_string(), llvm_bv::value(r, "false", 32));
    env.insert("x_s".to_string(), llvm_bv::value(x, "false", 32));
    for i in g.finish() {
        let name = i.name.clone().ok_or("a stage instruction with no name")?;
        let v = llvm_bv::inst(s, &env, &i)?;
        env.insert(name, v);
    }
    let bits = |n: &str| {
        env.get(n)
            .map(|v| v.bits.clone())
            .ok_or(format!("no `{n}`"))
    };
    Ok((bits("r.m0")?, bits("r.r1")?))
}

/// The plan's terms of the group read in `env32` (canonical names), with
/// the products `t`. Each **stage** instance is the stage of the group's
/// builder applied in `s` to the group's own remainder and bits: its
/// conclusion is the next instance's premise, on the group's next
/// remainder, only when the group's stage is the builder's (the two
/// terms are then the same after expansion; else Z3 has to prove them
/// equal, and a wrong stage fails).
fn terms(
    s: &mut Script,
    (env, a): (&HashMap<String, V>, &(String, String)),
    t: Times,
    rem: bool,
    d: u64,
) -> Result<Terms, String> {
    let bits = |n: &str| {
        env.get(&format!("r.{n}"))
            .map(|v| v.bits.clone())
            .ok_or(format!("the division's group gives no `{n}`"))
    };
    let u = app("concat", &[&bits("uh")?, &bits("ul")?]);
    let k0 = first(d);
    let v_at = |k: u64| z(&extract(63, (64 - k) as u32, &u), k as u32);
    let mut cs: Vec<String> = Vec::new();
    let q_at = |cs: &[String]| match cs {
        [] => lit(128, 0),
        _ => z(&concat(cs), cs.len() as u32),
    };
    let mut steps = Vec::new();
    for k in k0..64 {
        let x = bits(&if k == 32 {
            "ul".into()
        } else {
            format!("s{k}")
        })?;
        let r = bits(&format!("r{k}"))?;
        let (m, r2) = template(s, d, &r, &x)?;
        let (v, q) = (v_at(k), q_at(&cs));
        cs.push(extract(31, 31, &m));
        let (v2, q2) = (v_at(k + 1), q_at(&cs));
        steps.push(step(
            t,
            d,
            (&v, &q, &r),
            (&v2, &q2, &r2),
            (&extract(31, 31, &x), cs.last().map_or("", |c| c.as_str())),
        ));
    }
    let g = zext(k0 as u32, &concat(&cs));
    let words = match rem {
        true => None,
        false => Some(eq(&app("concat", &[&bits("q32")?, &bits("q64")?]), &g)),
    };
    let r = bits("r64")?;
    let a = app("concat", &[&a.1, &a.0]);
    let neg = app("bvslt", &[&a, &lit(64, 0)]);
    let signed = |x: &str| ite(&neg, &app("bvneg", &[x]), x);
    let x = if rem { zext(32, &r) } else { g.clone() };
    let out = app("concat", &[&bits("hi")?, &bits("lo")?]);
    let signs = and(&[eq(&u, &signed(&a)), eq(&out, &signed(&x))]);
    Ok(Terms {
        u,
        g,
        r,
        steps,
        words,
        signs,
    })
}

fn concat(bits: &[String]) -> String {
    match bits {
        [one] => one.clone(),
        _ => {
            let refs: Vec<&str> = bits.iter().map(String::as_str).collect();
            app("concat", &refs)
        }
    }
}

/// The claims of **chain** (`|a| = G d + R` and `R < d`) and of
/// **signs** (the quotient words for `sdiv`, the magnitude and the result
/// words' signs): each its own exact lemma; the group's lemma reads both.
fn chain_claims(t: Times, p: &Terms, d: u64) -> [String; 2] {
    let chain = and(&[
        eq(&z(&p.u, 64), &add(&t(&z(&p.g, 64)), &z(&p.r, 32))),
        app("bvult", &[&p.r, &lit(32, d)]),
    ]);
    let mut signs: Vec<String> = p.words.clone().into_iter().collect();
    signs.push(p.signs.clone());
    [chain, and(&signs)]
}

/// Euclid's signed reading of `a` (`w` bits) by `d > 0` (the module
/// documentation), the products by `d` at `2w` bits `t`: the quotient
/// and the remainder, and the fresh unsigned pair `q`, `r` (`tag` names
/// them and the premise).
fn euclid(s: &mut Script, tag: &str, (a, w): (&str, u32), d: &str, t: Times) -> [String; 4] {
    let wide = |x: &str| zext(w, x);
    let neg = app("bvslt", &[a, &lit(w, 0)]);
    let u = ite(&neg, &app("bvneg", &[a]), a);
    let q = s.declare(&format!("{tag}_q"), Sort::Bv(w));
    let r = s.declare(&format!("{tag}_r"), Sort::Bv(w));
    s.assert_named(
        &format!("{tag}_euclid"),
        &and(&[
            eq(&wide(&u), &add(&t(&wide(&q)), &wide(&r))),
            app("bvult", &[&r, d]),
        ]),
    );
    let signed = |x: &str| ite(&neg, &app("bvneg", &[x]), x);
    [signed(&q), signed(&r), q, r]
}

/// The 64-bit reading of `sdiv`/`srem` (`rem`) of `a` by `d` with
/// `flags`, its products by `d` `t`: its value, and the unsigned pair.
fn reading(
    s: &mut Script,
    env: &HashMap<String, V>,
    t: Times,
    (rem, d): (bool, u64),
    (a, flags): (&Arg, &[String]),
) -> Result<(V, String, String), String> {
    let a = llvm_bv::operand(env, a, 64)?;
    let [sq, sr, q, r] = euclid(s, "div", (&a.bits, 64), &lit(64, d), t);
    let bits = if rem { sr } else { sq };
    let p = poison(rem, flags, &a.poison, (&r, 64));
    Ok((llvm_bv::define(s, &bits, &p, 64), q, r))
}

/// The poison of the reading of `sdiv`/`srem` (`rem`) with `flags`, its
/// operand's poison `a` and its unsigned remainder `r` (`w` bits): the
/// operand's, and for `sdiv exact` also a remainder that is not 0 (its
/// pin, [`pin`], checks both against LangRef's rule).
fn poison(rem: bool, flags: &[String], a: &str, (r, w): (&str, u32)) -> String {
    let mut p = vec![a.to_string()];
    if !rem && flags.iter().any(|f| f == "exact") {
        p.push(not(&eq(r, &lit(w, 0))));
    }
    or(&p)
}

/// The pin of the reading (the module documentation): at `w` bits (8 in
/// the test), for every dividend `a` and divisor `0 < d < 2^(w-1)`, its
/// quotient and remainder are `bvsdiv` and `bvsrem`, and its poison
/// ([`poison`], `a` poison when `p`) is LangRef's: `p` for `sdiv` and
/// `srem`, and `p` or `bvsrem a d != 0` for `sdiv exact`.
pub fn pin(w: u32) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma (two-word division plan): the reading's pin at {w} bits\nclaim: Euclid's signed pair by d > 0 is bvsdiv and bvsrem, and its poison is LangRef's"
    ));
    let a = s.declare("a", Sort::Bv(w));
    let d = s.declare("d", Sort::Bv(w));
    s.assert_named("pin_divisor", &app("bvsgt", &[&d, &lit(w, 0)]));
    let dw = zext(w, &d);
    let times = |x: &str| app("bvmul", &[x, &dw]);
    let p = s.declare("p", Sort::Bool);
    let [q, r, _, ur] = euclid(&mut s, "pin", (&a, w), &d, &times);
    let premises = s.clone();
    let srem = app("bvsrem", &[&a, &d]);
    let exact = ["exact".to_string()];
    let claim = and(&[
        eq(&q, &app("bvsdiv", &[&a, &d])),
        eq(&r, &srem),
        eq(&poison(false, &[], &p, (&ur, w)), &p),
        eq(&poison(true, &[], &p, (&ur, w)), &p),
        eq(
            &poison(false, &exact, &p, (&ur, w)),
            &or(&[p.clone(), not(&eq(&srem, &lit(w, 0)))]),
        ),
    ]);
    s.assert_named("pin_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word division plan pin at {w} bits"),
        query: two_checks(&premises, &s),
        inputs: vec!["a".into(), "d".into(), "p".into()],
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The lemma of the division group `g`, with the plan's five lemmas;
/// refused by name when `g`'s words are not the group the checker's
/// builder makes (`crate::llvm_two64_div::divide`): **chain**'s premises
/// are instances of **stage** only for the builder's stages.
pub fn lemma(g: &Group) -> Result<Certificate, String> {
    let ours = crate::llvm_two64_groups::group(&g.wide);
    if ours.as_ref() != Some(&g.words) {
        return Err(format!(
            "the group of `%{}` is not the division group the checker builds",
            g.wide.name.as_deref().unwrap_or_default()
        ));
    }
    lemma_as_given(g)
}

/// [`lemma`] of `g` as it is, without the builder check: the tests' near
/// misses of the plan's lemmas (a wrong group must fail a lemma).
pub fn lemma_as_given(g: &Group) -> Result<Certificate, String> {
    let (rem, d) = division(g).ok_or("not a division of the plan")?;
    let Kind::Bin { a, flags, .. } = &g.wide.kind else {
        return Err("not a division".into());
    };
    let exact = |x: &str| app("bvmul", &[x, &lit(128, d)]);
    let dm = |x: &str| app("dmul", &[x]);
    let rule = crate::lift_two64::rule(g);
    // chain, then signs: the group's stages, exact, each in its own query
    let mut parts = Vec::new();
    for (k, (part, what)) in [
        ("chain", "the group's stages give |a| = G d + R, R < d"),
        (
            "signs",
            "the group's magnitude is |a|, its words are G or R with a's sign",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = Script::new();
        c.comment(&format!(
            "recant-smt lift-rule lemma (two-word division plan): {part} of {rule} by {d}\nclaim: {what}"
        ));
        let mut o = crate::lift_two64::declare(&mut c, g)?;
        crate::lift_two64::read_words(&mut c, g, &mut o)?;
        let p = terms(&mut c, (&o.env32, &o.terms[0]), &exact, rem, d)?;
        let claims = chain_claims(&exact, &p, d);
        if k == 0 {
            for (i, st) in p.steps.iter().enumerate() {
                c.assert_named(&format!("plan_stage_{i}"), st);
            }
        } else {
            // chain's claim (its own lemma): R < d bounds the remainder's
            // sign bit, which the stages alone leave to the solver
            c.assert_named("plan_chain", &claims[0]);
        }
        let premises = c.clone();
        c.assert_named("plan_differs", &not(&claims[k]));
        parts.push(Certificate {
            claim: Claim::LiftRule,
            name: format!("lift-rule two-word division plan {part} of {rule}"),
            query: two_checks(&premises, &c),
            inputs: o.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        });
    }
    // the group's lemma: the same operands and group, then the reading
    let mut s = Script::new();
    s.raw(&dmul_exact(d));
    s.comment(&crate::lift_two64::heading(g));
    let mut o = crate::lift_two64::declare(&mut s, g)?;
    crate::lift_two64::read_words(&mut s, g, &mut o)?;
    let p = terms(&mut s, (&o.env32, &o.terms[0]), &dm, rem, d)?;
    let mut a = a.clone();
    if let Arg::Local(_) = a {
        a = Arg::Local("a0".into());
    }
    let (want, q, r) = reading(&mut s, &o.env64, &dm, (rem, d), (&a, flags))?;
    s.assert_named("plan_chain", &and(&chain_claims(&dm, &p, d)));
    let r64 = zext(32, &p.r);
    s.assert_named("plan_ring", &ring(&dm, (&p.g, &r64), (&q, &r)));
    let k = app("bvsub", &[&z(&p.g, 64), &z(&q, 64)]);
    s.assert_named("plan_core", &core(&dm, d, &k));
    let gives = crate::lift_two64::gives(g, &o.env32, &want)?;
    let premises = s.clone();
    let claim = app("=>", &[&not(&want.poison), &gives]);
    s.assert_named("group_differs", &not(&claim));
    let mut plan = lemmas(d)?;
    for (k, p) in parts.into_iter().enumerate() {
        plan.insert(1 + k, p);
    }
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word {rule} by a constant"),
        query: two_checks(&premises, &s),
        inputs: o.inputs,
        lemmas: plan,
        refine: None,
    })
}
