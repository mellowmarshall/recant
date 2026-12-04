//! The `lift-wide128` lemma of `sdiv i128 %n, %d` by a `zext i32` value
//! (#1224, `crate::llvm_wide128_div`): the group's 32-bit lines compute
//! LLVM's `sdiv` of the dividend by the divisor word `d = %d.w0`.
//!
//! **The 128-bit reading.** Z3 decides no claim that links a 128-bit
//! `bvsdiv` or `bvudiv` by a value to anything else, and not even the
//! uniqueness of a 128-bit quotient by a 32-bit divisor with exact
//! products (#1224 measured each: `unknown` at the attempt limit). So the
//! lemma reads the instruction by long division of words: with `u = |n|`
//! (`n`, or `0 - n` when `n < 0`; `2^127` for the least `n`), fresh
//! 32-bit `q_J`, `s_J` for `J` from 3 to 0, `s_4 = 0`, and
//! `concat(s_(J+1), u_J) = q_J d + s_J`, `s_J < d` (64-bit products);
//! then `sdiv` is `concat(q_3, .., q_0)`, negated when `n < 0`. For `d >
//! 0` each step has one solution and the words are `u`'s quotient by `d`;
//! LLVM's `sdiv` rounds toward zero, and a positive divisor never
//! overflows (`crate::lift_wide128_div_plan::pin` checks the reading
//! against `bvsdiv` at 3 bits a word, every dividend and divisor).
//! `sdiv` by 0 is undefined behaviour, so `d != 0` is a premise; so is
//! the divisor `y = zext(y.w0)` (the reader takes `%d` only as a `zext
//! i32` value, whose own group's lemma proves its words).
//!
//! **The plan**, the group's lines evaluated as the checker reads them
//! (`crate::llvm_bv`) and each part its own query:
//!
//! - **word `J`**: the stages of word `J` (32 instances of the plan's
//!   **stage**, word 3's first one **first**, the others' start **zero**)
//!   give `concat(ρ_(J+1), u_J) = M(G_J) + ρ_J`, `ρ_J < d` when `ρ_(J+1)
//!   < d`, with `G_J` the group's quotient word `J`, `ρ_J` its remainder
//!   after word `J` (`ρ_4 = 0`) and `M` the product by `d` (uninterpreted
//!   in the abstract form). Each instance applies the group's builder to
//!   the group's own remainder and word, so its conclusion is the next
//!   instance's premise only when the group's stage is the builder's;
//! - **signs** (exact, no product): the group's magnitude words are `|n|`
//!   and its result words are `G` negated when `n < 0`;
//! - **the group** (abstract): the word claims, **signs**, the reading
//!   and an instance of **unique** per word give `G_J = q_J` from word 3
//!   down, so the result words are the reading's.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{Operand, bits, operand};
use crate::lift_wide128_arith::second;
use crate::lift_wide128_div_plan::{
    Times, abstracted, eval, general, inv, lemmas, reading, signed, step, template, unique_claim,
    z64,
};
use crate::llvm_bv::{self, V};
use crate::llvm_wide128::{Group, Op};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not};
use std::collections::HashMap;

/// The group's terms in a script: the operands, the divisor word, the
/// group's values by name.
struct Terms {
    n: Operand,
    y: Operand,
    d: String,
    env: HashMap<String, V>,
    v: String,
}

impl Terms {
    /// The bits of the group's value `%v.<name>`.
    fn at(&self, name: &str) -> Result<String, String> {
        self.env
            .get(&format!("{}.{name}", self.v))
            .map(|x| x.bits.clone())
            .ok_or(format!("the division's group gives no `{name}`"))
    }

    /// The word whose top bit stage `k` takes.
    fn word(&self, k: u32) -> Result<String, String> {
        let (j, b) = ((127 - k) / 32, (127 - k) % 32);
        self.at(&if b == 31 {
            format!("u{j}")
        } else {
            format!("e{k}")
        })
    }

    /// The remainder `ρ_J` after word `J` (`ρ_4 = 0`).
    fn rho(&self, j: u32) -> Result<String, String> {
        match j {
            4 => Ok(lit(32, 0)),
            j => self.at(&format!("r{}", 32 * (4 - j))),
        }
    }

    /// The group's quotient word `J`.
    fn quot(&self, j: u32) -> Result<String, String> {
        self.at(&format!("q{}", 127 - 32 * j))
    }
}

/// Declare `g`'s operands in `s` with the lemma's premises, and evaluate
/// its lines.
fn setup(s: &mut Script, g: &Group) -> Result<Terms, String> {
    let Op::Sdiv(dv) = &g.op else {
        return Err("not an `sdiv` group".into());
    };
    let (n, y) = (operand(s), second(s));
    s.assert_named("pre_not_poison", &and(&[not(&n.p), not(&y.p)]));
    s.assert_named(
        "pre_zext_d",
        &eq(&y.x, &app("concat", &[&lit(96, 0), &y.xs[0]])),
    );
    s.assert_named("pre_divisor_nonzero", &not(&eq(&y.xs[0], &lit(32, 0))));
    let mut env = HashMap::new();
    for k in 0..4 {
        let name = format!("{}.w{k}", g.operand);
        env.insert(name, llvm_bv::value(&n.xs[k], &n.qs[k], 32));
        env.insert(format!("{dv}.w{k}"), llvm_bv::value(&y.xs[k], &y.qs[k], 32));
    }
    eval(s, &mut env, &crate::llvm_wide128_div::lines(g))?;
    let d = y.xs[0].clone();
    Ok(Terms {
        n,
        y,
        d,
        env,
        v: g.value.clone(),
    })
}

/// The terms the plan's claims name: the dividend `x`, the divisor word
/// `d`, the magnitude's words `u_J`, the quotient's words `G_J`, the
/// remainders `ρ_J` after each word (`ρ_4 = 0`) and the result words.
struct Face {
    x: String,
    d: String,
    u: Vec<String>,
    g: Vec<String>,
    rho: Vec<String>,
    w: Vec<String>,
}

impl Terms {
    /// The group's terms the plan's claims name.
    fn face(&self) -> Result<Face, String> {
        let words = |f: &dyn Fn(u32) -> Result<String, String>| {
            (0..4).map(f).collect::<Result<Vec<_>, _>>()
        };
        Ok(Face {
            x: self.n.x.clone(),
            d: self.d.clone(),
            u: words(&|j| self.at(&format!("u{j}")))?,
            g: words(&|j| self.quot(j))?,
            rho: (0..5).map(|j| self.rho(j)).collect::<Result<_, _>>()?,
            w: words(&|j| self.at(&format!("w{j}")))?,
        })
    }
}

/// The claim of word `J`: `concat(ρ_(J+1), u_J) = M(G_J) + ρ_J`, `ρ_J <
/// d`, when `ρ_(J+1) < d` (for `J < 3`).
fn word_claim(f: &Face, m: Times, j: usize) -> String {
    let above = &f.rho[j + 1];
    let claim = inv(
        m,
        &f.d,
        (
            &app("concat", &[above, &f.u[j]]),
            &z64(&f.g[j], 32),
            &f.rho[j],
        ),
    );
    match j {
        3 => claim,
        _ => app("=>", &[&app("bvult", &[above, &f.d]), &claim]),
    }
}

/// The claim of **signs**: the magnitude words are `|x|`, the result
/// words `G` negated when `x < 0`.
fn signs_claim(f: &Face) -> String {
    let cat = |xs: &[String]| {
        let refs: Vec<&str> = xs.iter().rev().map(String::as_str).collect();
        app("concat", &refs)
    };
    let neg = app("bvslt", &[&f.x, &lit(128, 0)]);
    let sign = |x: &str| ite(&neg, &app("bvneg", &[x]), x);
    and(&[
        eq(&cat(&f.u), &sign(&f.x)),
        eq(&cat(&f.w), &sign(&cat(&f.g))),
    ])
}

/// The composition's premises (`d != 0`, the word claims, **signs**, the
/// reading's steps and an instance of **unique** per word, the reading's
/// words declared in `s`) and its claim: the result words are the
/// reading's.
fn compose(s: &mut Script, f: &Face, m: Times) -> (Vec<String>, String) {
    let mut parts = vec![not(&eq(&f.d, &lit(32, 0)))];
    parts.extend((0..4).map(|j| word_claim(f, m, j)));
    parts.push(signs_claim(f));
    let (qs, rs, steps) = reading(s, "div", (&f.x, 32), &f.d, m);
    parts.extend(steps);
    for (i, j) in (0..4).rev().enumerate() {
        parts.push(unique_claim(
            m,
            &f.d,
            (&f.g[j], &f.rho[j]),
            (&qs[i], &rs[i]),
        ));
    }
    let want = signed(&f.x, 32, &qs);
    let gives = (0..4)
        .map(|j| eq(&f.w[j], &bits(j as u32, &want)))
        .collect::<Vec<_>>();
    (parts, and(&gives))
}

/// **compose**, over fresh words: the plan's claims and the reading give
/// the reading's result words (abstract: no line of the group in it).
fn compose_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma (sdiv plan): compose\nclaim: the word claims, signs and unique give the reading's words");
    let mut fresh = |n: String, w: u32| s.declare(&n, Sort::Bv(w));
    let x = fresh("x".into(), 128);
    let d = fresh("x_d".into(), 32);
    let mut words = |p: &str, k: u32| {
        (0..k)
            .map(|j| fresh(format!("{p}{j}"), 32))
            .collect::<Vec<_>>()
    };
    let (u, g, mut rho, w) = (words("u", 4), words("g", 4), words("r", 4), words("w", 4));
    rho.push(lit(32, 0));
    let inputs = [
        vec![x.clone(), d.clone()],
        u.clone(),
        g.clone(),
        rho[..4].to_vec(),
        w.clone(),
    ]
    .concat();
    let f = Face { x, d, u, g, rho, w };
    let (parts, claim) = compose(&mut s, &f, &abstracted("x_d"));
    for (k, p) in parts.iter().enumerate() {
        s.assert_named(&format!("plan_part_{k}"), p);
    }
    general("compose", s, inputs, &claim)
}

/// The query of word `J`'s stages (module docs).
fn word(g: &Group, j: u32) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma (sdiv plan): word {j}\nclaim: the stages of word {j} are a step of long division"
    ));
    let t = setup(&mut s, g)?;
    let m = abstracted(&t.d);
    let base = 32 * (3 - j);
    let mut bs = vec![t.rho(j + 1)?];
    let mut cs: Vec<String> = Vec::new();
    let cat = |xs: &[String], w: u32| match xs {
        [] => lit(64, 0),
        [one] => z64(one, w),
        _ => {
            let refs: Vec<&str> = xs.iter().map(String::as_str).collect();
            z64(&app("concat", &refs), w)
        }
    };
    let mut start = 0;
    if j == 3 {
        let e = t.word(0)?;
        let (c, r1) = template(&mut s, (None, &e, &t.d))?;
        let b = extract(31, 31, &e);
        let first = inv(&m, &t.d, (&z64(&b, 1), &z64(&c, 1), &r1));
        let nonzero = not(&eq(&t.d, &lit(32, 0)));
        s.assert_named("plan_first", &app("=>", &[&nonzero, &first]));
        bs = vec![b];
        cs.push(extract(31, 31, &t.at("m0")?));
        start = 1;
    } else {
        s.assert_named("plan_zero", &eq(&m(&lit(64, 0)), &lit(64, 0)));
        s.assert_named("plan_above", &app("bvult", &[&bs[0], &t.d]));
    }
    for k in base + start..base + 32 {
        let (r, e) = (t.at(&format!("r{k}"))?, t.word(k)?);
        let (c, r2) = template(&mut s, (Some(&r), &e, &t.d))?;
        let b = extract(31, 31, &e);
        let width = 32 * u32::from(j < 3) + bs.len() as u32 - u32::from(j < 3);
        let (v, q) = (cat(&bs, width), cat(&cs, cs.len() as u32));
        bs.push(b.clone());
        cs.push(extract(31, 31, &t.at(&format!("m{k}"))?));
        let (v2, q2) = (cat(&bs, width + 1), cat(&cs, cs.len() as u32));
        s.assert_named(
            &format!("plan_stage_{k}"),
            &step(&m, &t.d, (&v, &q, &r), (&v2, &q2, &r2), (&b, &c)),
        );
    }
    let face = t.face()?;
    let refs: Vec<&str> = cs.iter().map(String::as_str).collect();
    let claim = and(&[
        word_claim(&face, &m, j as usize),
        eq(&t.quot(j)?, &app("concat", &refs)),
    ]);
    let inputs = t.n.inputs.iter().chain(&t.y.inputs).cloned().collect();
    Ok(general(&format!("word {j}"), s, inputs, &claim))
}

/// The query of **signs** (module docs).
fn signs(g: &Group) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma (sdiv plan): signs\nclaim: the magnitude is |n| and the result words are G with n's sign");
    let t = setup(&mut s, g)?;
    let claim = signs_claim(&t.face()?);
    let inputs = t.n.inputs.iter().chain(&t.y.inputs).cloned().collect();
    Ok(general("signs", s, inputs, &claim))
}

/// The `lift-wide128` lemma of [`Op::Sdiv`] group `g`, with its plan's
/// lemmas (module docs): the group's terms in the plan's claims, and
/// **compose**'s instance on them (`plan_parts` names their conjunction,
/// so the query needs no arithmetic past the claims).
pub(crate) fn lemma(g: &Group) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma: sdiv\nclaim: the group's 32-bit lines do what its 128-bit line does");
    let t = setup(&mut s, g)?;
    let face = t.face()?;
    let (parts, claim) = compose(&mut s, &face, &abstracted(&t.d));
    let all = s.declare("plan_parts", Sort::Bool);
    s.assert_named("plan_parts_are", &eq(&all, &and(&parts)));
    s.assert_named("plan_parts_hold", &all);
    s.assert_named("plan_compose", &app("=>", &[&all, &claim]));
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));
    let mut plan = lemmas()?;
    plan.push(compose_lemma());
    for j in (0..4).rev() {
        plan.push(word(g, j)?);
    }
    plan.push(signs(g)?);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 sdiv".into(),
        query: two_checks(&premises, &s),
        inputs: t.n.inputs.iter().chain(&t.y.inputs).cloned().collect(),
        lemmas: plan,
        refine: None,
    })
}
