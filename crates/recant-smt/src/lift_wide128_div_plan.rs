//! The general lemmas of the `sdiv i128` plan (#1224,
//! `crate::lift_wide128_div`), each over fresh 32- and 64-bit words with
//! `M(x) = x * zext(d)` the 64-bit product by the divisor word `d`. Each
//! is proved exactly (`bvmul`), but **unique**, proved in its abstract
//! form (`mul64` uninterpreted) from instances of **ring** and **bound**:
//!
//! - **first**: stage 0 of the group's builder
//!   (`crate::llvm_wide128_div::stage`) on a word `e`, with `d != 0`,
//!   gives `zext(b) = M(zext(c)) + zext(r1)`, `r1 < d` (`b` the top bit of
//!   `e`, `c` the stage's quotient bit);
//! - **stage**: a stage `k > 0` keeps the invariant `V = M(Q) + zext(r)`,
//!   `r < d` when `V' = 2 V + b` and `Q' = 2 Q + c` (64 bits; the stage
//!   reads the remainder's 33rd bit, so `2 r + b` of 33 bits is whole);
//! - **zero**: `M(0) = 0`;
//! - **ring**: `A = B + 1 + E` gives `M(A) = M(B) + zext(d) + M(E)`;
//! - **bound**: `M(zext(e)) <= (2^32 - 1)^2` for a 32-bit `e`;
//! - **unique**: two pairs of 32-bit words `(G, R)`, `(q, r)` with
//!   `M(zext(G)) + zext(R) = M(zext(q)) + zext(r)`, `R < d` and `r < d` are
//!   the same pair (a step of long division has one quotient word and one
//!   remainder): for `G > q`, **ring** at `E = G - q - 1` and **bound**
//!   make `r = R + d + M(E)` with no wrap, so `r >= d`; the same for `q >
//!   G`. (Z3 5.3.3 does not decide the claim exactly within the attempt
//!   limit, #1224 measured it.)
//!
//! [`pin`] checks the reading itself at a small width: the long division
//! by words of `|n|` by `d`, negated when `n < 0`, is `bvsdiv`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{self, V};
use crate::llvm_line::{Line, line_with};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, not, zext};
use std::collections::HashMap;

/// A product by the divisor word: exact (`bvmul`) or the script's `mul64`.
pub(crate) type Times<'a> = &'a dyn Fn(&str) -> String;

/// `x * zext(d)` at 64 bits, exact.
pub(crate) fn exact(d: &str) -> impl Fn(&str) -> String + '_ {
    move |x| app("bvmul", &[x, &zext(32, d)])
}

/// `x * zext(d)` at 64 bits by the script's product function (`mul64`,
/// uninterpreted in the abstract form).
pub(crate) fn abstracted(d: &str) -> impl Fn(&str) -> String + '_ {
    move |x| mul(64, x, &zext(32, d))
}

/// `x` (`w` bits) zero-extended to 64.
pub(crate) fn z64(x: &str, w: u32) -> String {
    match w {
        64 => x.to_string(),
        _ => zext(64 - w, x),
    }
}

/// The invariant `V = M(Q) + zext(r)`, `r < d`.
pub(crate) fn inv(m: Times, d: &str, (v, q, r): (&str, &str, &str)) -> String {
    and(&[
        eq(v, &app("bvadd", &[&m(q), &z64(r, 32)])),
        app("bvult", &[r, d]),
    ])
}

/// A stage: from the invariant of `(v, q, r)`, with `v2 = 2 v + b` and
/// `q2 = 2 q + c` (`b`, `c` one bit each), the invariant of `(v2, q2, r2)`.
pub(crate) fn step(
    m: Times,
    d: &str,
    from: (&str, &str, &str),
    to: (&str, &str, &str),
    (b, c): (&str, &str),
) -> String {
    let twice =
        |x: &str, bit: &str| app("bvadd", &[&app("bvmul", &[x, &lit(64, 2)]), &z64(bit, 1)]);
    app(
        "=>",
        &[
            &and(&[
                inv(m, d, from),
                eq(to.0, &twice(from.0, b)),
                eq(to.1, &twice(from.1, c)),
            ]),
            &inv(m, d, to),
        ],
    )
}

/// Evaluate 32-bit `lines` in `s` over `env`, each value into `env`.
pub(crate) fn eval(
    s: &mut Script,
    env: &mut HashMap<String, V>,
    lines: &[String],
) -> Result<(), String> {
    for l in lines {
        let Line::Ins(i) = line_with(l.trim(), false)? else {
            return Err(format!("`{}` is no instruction", l.trim()));
        };
        let name = i
            .name
            .clone()
            .ok_or(format!("`{}` names no value", l.trim()))?;
        let v = llvm_bv::inst(s, env, &i)?;
        env.insert(name, v);
    }
    Ok(())
}

/// The stage template: a stage of the group's builder (stage 0 when the
/// remainder `r` is `None`, else stage 1) on `r`, the word `e` and the
/// divisor word `d` (32-bit terms): its quotient bit (the mask's top bit)
/// and next remainder.
pub(crate) fn template(
    s: &mut Script,
    (r, e, d): (Option<&str>, &str, &str),
) -> Result<(String, String), String> {
    let k = u32::from(r.is_some());
    let mut env = HashMap::new();
    for (n, t) in [("x_r", r.unwrap_or(e)), ("x_e", e), ("x_d", d)] {
        env.insert(n.to_string(), llvm_bv::value(t, "false", 32));
    }
    eval(
        s,
        &mut env,
        &crate::llvm_wide128_div::stage("x", k, "%x_r", "%x_e", "%x_d"),
    )?;
    let get = |n: &str| {
        env.get(n)
            .map(|v| v.bits.clone())
            .ok_or(format!("no `{n}`"))
    };
    Ok((
        extract(31, 31, &get(&format!("x.m{k}"))?),
        get(&format!("x.r{}", k + 1))?,
    ))
}

/// A lemma of the plan named `name`: `claim` after the script `s`.
pub(crate) fn general(name: &str, s: Script, inputs: Vec<String>, claim: &str) -> Certificate {
    let premises = s.clone();
    let mut s = s;
    s.assert_named("plan_differs", &not(claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 sdiv plan {name}"),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// A script that says `what` its claim is, with `names` declared at their
/// widths.
fn fresh(what: &str, names: &[(&str, u32)]) -> (Script, Vec<String>) {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma (sdiv plan)\nclaim: {what}"
    ));
    let ns = names
        .iter()
        .map(|(n, w)| s.declare(n, Sort::Bv(*w)))
        .collect();
    (s, ns)
}

/// **first** (module docs).
fn first() -> Result<Certificate, String> {
    let (mut s, ns) = fresh("stage 0 starts the invariant", &[("x_e", 32), ("x_d", 32)]);
    s.assert_named("pre_divisor_nonzero", &not(&eq("x_d", &lit(32, 0))));
    let (c, r1) = template(&mut s, (None, "x_e", "x_d"))?;
    let m = exact("x_d");
    let claim = inv(
        &m,
        "x_d",
        (&z64(&extract(31, 31, "x_e"), 1), &z64(&c, 1), &r1),
    );
    Ok(general("first", s, ns, &claim))
}

/// **stage** (module docs).
fn stage() -> Result<Certificate, String> {
    let (mut s, ns) = fresh(
        "a stage keeps V = M(Q) + r, r < d",
        &[
            ("x_r", 32),
            ("x_e", 32),
            ("x_d", 32),
            ("v", 64),
            ("q", 64),
            ("v2", 64),
            ("q2", 64),
        ],
    );
    let (c, r2) = template(&mut s, (Some("x_r"), "x_e", "x_d"))?;
    let m = exact("x_d");
    let claim = step(
        &m,
        "x_d",
        ("v", "q", "x_r"),
        ("v2", "q2", &r2),
        (&extract(31, 31, "x_e"), &c),
    );
    Ok(general("stage", s, ns, &claim))
}

/// **ring** and **bound** (module docs), the premises of **unique**.
fn ring_and_bound() -> [Certificate; 2] {
    let what = "A = B + 1 + E gives M(A) = M(B) + d + M(E)";
    let (s, ns) = fresh(what, &[("a", 64), ("b", 64), ("e", 64), ("x_d", 32)]);
    let m = exact("x_d");
    let ring = app(
        "=>",
        &[
            &eq("a", &app("bvadd", &["b", &lit(64, 1), "e"])),
            &eq(&m("a"), &app("bvadd", &[&m("b"), &z64("x_d", 32), &m("e")])),
        ],
    );
    let ring = general("ring", s, ns, &ring);
    let (s, ns) = fresh("M(zext(e)) <= (2^32 - 1)^2", &[("e", 32), ("x_d", 32)]);
    let bound = app(
        "bvule",
        &[&m(&z64("e", 32)), &lit(64, 0xffff_fffe_0000_0001)],
    );
    [ring, general("bound", s, ns, &bound)]
}

/// The claim of **unique** for `(g, r1)` and `(q, r2)` (32-bit terms):
/// equal sums and remainders below `d` give equal pairs.
pub(crate) fn unique_claim(
    m: Times,
    d: &str,
    (g, r1): (&str, &str),
    (q, r2): (&str, &str),
) -> String {
    let sum = |x: &str, r: &str| app("bvadd", &[&m(&z64(x, 32)), &z64(r, 32)]);
    app(
        "=>",
        &[
            &and(&[
                eq(&sum(g, r1), &sum(q, r2)),
                app("bvult", &[r1, d]),
                app("bvult", &[r2, d]),
            ]),
            &and(&[eq(g, q), eq(r1, r2)]),
        ],
    )
}

/// **unique** (module docs), with **ring** and **bound** as its lemmas.
fn unique() -> Certificate {
    let what = "a step of long division has one quotient word and remainder";
    let (mut s, ns) = fresh(
        what,
        &[("g", 32), ("q", 32), ("r1", 32), ("r2", 32), ("x_d", 32)],
    );
    let m = abstracted("x_d");
    for (k, (a, b)) in [("g", "q"), ("q", "g")].into_iter().enumerate() {
        let e = s.define(
            "e",
            Sort::Bv(32),
            &app("bvsub", &[&app("bvsub", &[a, b]), &lit(32, 1)]),
        );
        let (za, zb, ze) = (z64(a, 32), z64(b, 32), z64(&e, 32));
        let ring = app(
            "=>",
            &[
                &eq(&za, &app("bvadd", &[&zb, &lit(64, 1), &ze])),
                &eq(&m(&za), &app("bvadd", &[&m(&zb), &z64("x_d", 32), &m(&ze)])),
            ],
        );
        let bound = app("bvule", &[&m(&ze), &lit(64, 0xffff_fffe_0000_0001)]);
        s.assert_named(
            &format!("plan_order_{k}"),
            &app("=>", &[&app("bvugt", &[a, b]), &and(&[ring, bound])]),
        );
    }
    let claim = unique_claim(&m, "x_d", ("g", "r1"), ("q", "r2"));
    let mut c = general("unique", s, ns, &claim);
    c.lemmas = ring_and_bound().into();
    c
}

/// The plan's general lemmas: **first**, **stage**, **zero**, **unique**
/// (with **ring** and **bound**).
pub(crate) fn lemmas() -> Result<Vec<Certificate>, String> {
    let (s, ns) = fresh("M(0) = 0", &[("x_d", 32)]);
    let zero = eq(&exact("x_d")(&lit(64, 0)), &lit(64, 0));
    Ok(vec![
        first()?,
        stage()?,
        general("zero", s, ns, &zero),
        unique(),
    ])
}

/// The long-division reading of `sdiv` of the `4w`-bit `n` by the `w`-bit
/// `d > 0`, products `times` at `2w` bits: fresh words `q_J`, `s_J` with
/// `concat(s_(J+1), u_J) = q_J d + s_J`, `s_J < d`, `s_4 = 0`, `u_J` word
/// `J` of `|n|` (`tag` names them): the quotient's words and the
/// remainders, high first, and the steps' conditions (not asserted).
pub(crate) fn reading(
    s: &mut Script,
    tag: &str,
    (n, w): (&str, u32),
    d: &str,
    times: Times,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let neg = app("bvslt", &[n, &lit(4 * w, 0)]);
    let u = ite(&neg, &app("bvneg", &[n]), n);
    let (mut qs, mut ss, mut steps) = (Vec::new(), Vec::new(), Vec::new());
    let mut above = lit(w, 0);
    for j in (0..4).rev() {
        let q = s.declare(&format!("{tag}_q{j}"), Sort::Bv(w));
        let r = s.declare(&format!("{tag}_s{j}"), Sort::Bv(w));
        let uj = extract(w * j + w - 1, w * j, &u);
        let wide = |x: &str| zext(w, x);
        steps.push(and(&[
            eq(
                &app("concat", &[&above, &uj]),
                &app("bvadd", &[&times(&wide(&q)), &wide(&r)]),
            ),
            app("bvult", &[&r, d]),
        ]));
        above = r.clone();
        qs.push(q);
        ss.push(r);
    }
    (qs, ss, steps)
}

/// The reading's `sdiv` value: the quotient words `qs` (high first) as
/// one word, negated when `n < 0`.
pub(crate) fn signed(n: &str, w: u32, qs: &[String]) -> String {
    let refs: Vec<&str> = qs.iter().map(String::as_str).collect();
    let q = app("concat", &refs);
    ite(
        &app("bvslt", &[n, &lit(4 * w, 0)]),
        &app("bvneg", &[&q]),
        &q,
    )
}

/// The pin of the reading at `w` bits a word (3 in the test): for every
/// `4w`-bit `n` and `w`-bit `d != 0`, [`reading`]'s [`signed`] quotient
/// is `bvsdiv n zext(d)` (LLVM's `sdiv`, which rounds toward zero).
pub fn pin(w: u32) -> Certificate {
    let (mut s, _) = fresh("the long-division reading is bvsdiv", &[]);
    let n = s.declare("n", Sort::Bv(4 * w));
    let d = s.declare("d", Sort::Bv(w));
    s.assert_named("pin_divisor", &not(&eq(&d, &lit(w, 0))));
    let times = |x: &str| app("bvmul", &[x, &zext(w, &d)]);
    let (qs, _, steps) = reading(&mut s, "pin", (&n, w), &d, &times);
    for (j, c) in steps.iter().enumerate() {
        s.assert_named(&format!("pin_word_{}", 3 - j), c);
    }
    let claim = eq(&signed(&n, w, &qs), &app("bvsdiv", &[&n, &zext(3 * w, &d)]));
    general(&format!("pin at {w} bits a word"), s, vec![n, d], &claim)
}
