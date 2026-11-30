//! The proof plan of the two-word 64-bit product (#496,
//! `crate::llvm_two64_groups`'s `mul` group), and the 64-bit reading of
//! `sdiv` by `2^k` for its group's lemma.
//!
//! **Why a plan.** Z3 does not decide the group's high word against
//! `bvmul` at 64 bits in one query: the whole claim is undecided at the
//! 100,000,000 attempt limit (#496 measured it: `unknown`, 16.9 s). A
//! product is a multiplier circuit to the SAT solver, and two different
//! multipliers that compute the same word are a hard equivalence (the
//! recant-lift README's "Divisions" note: the 32-bit product's high word
//! from 16-bit products, #366).
//!
//! **The plan.** Four general lemmas, each proved exactly (with `bvmul`)
//! on fresh words, then their instances as premises of the group's lemma,
//! whose products are the script's `mul32`/`mul64` functions. That lemma
//! is proved in its abstract form (`crate::smtlib::abstract_products`:
//! every product uninterpreted), where only adders, shifts and the
//! instances' equalities remain. Sound: each instance holds of `bvmul` by
//! its lemma, so `bvmul` is one of the functions the abstract form ranges
//! over. The lemmas (`x`, `y` 32-bit, `X*` 64-bit, `k16 = 2^16`,
//! `k32 = 2^32`, products modulo `2^64`):
//!
//! - **exact**: `x, y < 2^16` gives `zext(x * y) = zext(x) * zext(y)` (a
//!   16-bit product fits in 32 bits);
//! - **halves**: `(X1 k16 + X0)(Y1 k16 + Y0) = X0 Y0 + (X0 Y1 + X1 Y0) k16
//!   + X1 Y1 k32` (a ring identity: Z3 normalizes both sides);
//! - **words**: `(XH k32 + XL)(YH k32 + YL) = XL YL + (XH YL + XL YH) k32`
//!   (the term `XH YH k32 k32` is 0 modulo `2^64`);
//! - **low**: the low 32 bits of `zext(x) * zext(y)` are `x * y`.
//!
//! The instances: **exact** for the four products of the 16-bit halves
//! (`t5..t8` of `t1..t4`), **halves** for `zext(a.lo) * zext(b.lo)` split
//! at 16 bits, **words** for the 64-bit operands split at 32 bits, and
//! **low** for `a.hi * b.lo` (`t22`) and `a.lo * b.hi` (`t23`). Scalings
//! are `bvmul` by a literal, never a product function: Z3 normalizes the
//! ring identities with them, and does not with `bvshl` (#496: both
//! identities `unknown` at the limit with shifts).
//!
//! **Instances, not assumptions (#1006).** Each instance is its lemma at
//! the group's operand terms, its 32-bit products the products of those
//! terms (`mul32 t1 t3`, `mul32 a.hi b.lo`), never the group's own
//! product values: the premises are checked only to be satisfiable, so an
//! instance that named the group's `t22` would assume the group right (a
//! group whose `t22` is `a.hi * b.hi` proved). The group's products then
//! equal the instances' only when they multiply the same words.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::Arg;
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, mul, not, or, zext};
use std::collections::HashMap;

const K16: u64 = 1 << 16;
const K32: u64 = 1 << 32;

fn scaled(a: &str, k: u64) -> String {
    app("bvmul", &[a, &lit(64, k)])
}

fn sum(ts: &[&str]) -> String {
    app("bvadd", ts)
}

/// A general lemma of the plan: `claim` over the fresh words `decls`.
fn general(name: &str, what: &str, decls: &[(&str, u32)], claim: &str) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma (two-word product plan): {name}\nclaim: {what}"
    ));
    for (n, w) in decls {
        s.declare(n, Sort::Bv(*w));
    }
    let premises = s.clone();
    s.assert_named("plan_differs", &not(claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word mul plan {name}"),
        query: two_checks(&premises, &s),
        inputs: decls.iter().map(|(n, _)| n.to_string()).collect(),
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The four general lemmas of the plan.
pub fn lemmas() -> Vec<Certificate> {
    let z = |a: &str| zext(32, a);
    let small = |a: &str| app("bvult", &[a, &lit(32, K16)]);
    let exact = app(
        "=>",
        &[
            &and(&[small("x"), small("y")]),
            &eq(
                &z(&app("bvmul", &["x", "y"])),
                &app("bvmul", &[&z("x"), &z("y")]),
            ),
        ],
    );
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let halves = eq(
        &m(
            &sum(&[&scaled("x1", K16), "x0"]),
            &sum(&[&scaled("y1", K16), "y0"]),
        ),
        &sum(&[
            &m("x0", "y0"),
            &scaled(&sum(&[&m("x0", "y1"), &m("x1", "y0")]), K16),
            &scaled(&m("x1", "y1"), K32),
        ]),
    );
    let words = eq(
        &m(
            &sum(&[&scaled("xh", K32), "xl"]),
            &sum(&[&scaled("yh", K32), "yl"]),
        ),
        &sum(&[
            &m("xl", "yl"),
            &scaled(&sum(&[&m("xh", "yl"), &m("xl", "yh")]), K32),
        ]),
    );
    let low = eq(&extract(31, 0, &m(&z("x"), &z("y"))), &m("x", "y"));
    let w32 = [("x", 32), ("y", 32)];
    vec![
        general(
            "exact",
            "a product of two words below 2^16 is exact in 32 bits",
            &w32,
            &exact,
        ),
        general(
            "halves",
            "a 64-bit product split at 16 bits",
            &[("x1", 64), ("x0", 64), ("y1", 64), ("y0", 64)],
            &halves,
        ),
        general(
            "words",
            "a 64-bit product split at 32 bits",
            &[("xh", 64), ("xl", 64), ("yh", 64), ("yl", 64)],
            &words,
        ),
        general(
            "low",
            "the low word of a product of zero-extended words",
            &w32,
            &low,
        ),
    ]
}

/// General lemmas of the plan for a constant 16-bit multiplier `2 <= k <= 0xffff`
/// (`mul_u16`): `exact`, `bound16`, `halves_u16`, `words_lo`, `low`, plus `comm`
/// when the constant is the left operand.
pub fn lemmas_u16(const_is_lhs: bool) -> Vec<Certificate> {
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let small = |a: &str| app("bvult", &[a, &lit(32, K16)]);
    let w32 = [("x", 32), ("y", 32)];
    let exact = app(
        "=>",
        &[
            &and(&[small("x"), small("y")]),
            &eq(&z(&m("x", "y")), &m(&z("x"), &z("y"))),
        ],
    );
    let bound16 = app(
        "=>",
        &[
            &and(&[small("x"), small("y")]),
            &app("bvule", &[&m("x", "y"), &lit(32, 0xfffe_0001)]),
        ],
    );
    let halves_u16 = eq(
        &m(&sum(&[&scaled("x1", K16), "x0"]), "y"),
        &sum(&[&m("x0", "y"), &scaled(&m("x1", "y"), K16)]),
    );
    let words_lo = eq(
        &m(&sum(&[&scaled("xh", K32), "xl"]), "yl"),
        &sum(&[&m("xl", "yl"), &scaled(&m("xh", "yl"), K32)]),
    );
    let low = eq(&extract(31, 0, &m(&z("x"), &z("y"))), &m("x", "y"));
    let mut out = vec![
        general(
            "exact",
            "a product of two words below 2^16 is exact in 32 bits",
            &w32,
            &exact,
        ),
        general(
            "bound16",
            "a product of two words below 2^16 is at most (2^16 - 1)^2",
            &w32,
            &bound16,
        ),
        general(
            "halves_u16",
            "a 64-bit product with one operand split at 16 bits",
            &[("x1", 64), ("x0", 64), ("y", 64)],
            &halves_u16,
        ),
        general(
            "words_lo",
            "a 64-bit product with a 32-bit right operand",
            &[("xh", 64), ("xl", 64), ("yl", 64)],
            &words_lo,
        ),
        general(
            "low",
            "the low word of a product of zero-extended words",
            &w32,
            &low,
        ),
    ];
    if const_is_lhs {
        out.push(general(
            "comm",
            "64-bit multiplication is commutative",
            &[("x", 64), ("y", 64)],
            &eq(&m("x", "y"), &m("y", "x")),
        ));
    }
    out
}

/// The two 32-bit result words `(lo, hi)` of the constant-multiplier wide
/// `mul` group on 32-bit operand words `(al, ah)` and `(bl, bh)` (`bh = None`
/// when the high 32 bits of the constant are 0). Shared between the general
/// lemma [`wide_mul_lemma`] and its ground instance [`instances_const`] so
/// every constant `k > 0xffff` (including `b0 == b1` such as `u64::MAX`)
/// instantiates one constant-free lemma proved once by Z3.
fn wide_mul_exprs(al: &str, ah: &str, bl: &str, bh: Option<&str>) -> (String, String) {
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let t1 = app("bvand", &[al, &half]);
    let t2 = app("bvlshr", &[al, &s16]);
    let b0 = app("bvand", &[bl, &half]);
    let b1 = app("bvlshr", &[bl, &s16]);
    let t5 = mul(32, &t1, &b0);
    let t6 = mul(32, &t1, &b1);
    let t7 = mul(32, &t2, &b0);
    let t8 = mul(32, &t2, &b1);
    let t9 = app("bvlshr", &[&t5, &s16]);
    let t10 = app("bvand", &[&t6, &half]);
    let t11 = app("bvand", &[&t7, &half]);
    let t12 = app("bvadd", &[&t9, &t10]);
    let t13 = app("bvadd", &[&t12, &t11]);
    let t14 = app("bvshl", &[&t13, &s16]);
    let t15 = app("bvand", &[&t5, &half]);
    let lo = app("bvor", &[&t14, &t15]);
    let t16 = app("bvlshr", &[&t6, &s16]);
    let t17 = app("bvlshr", &[&t7, &s16]);
    let t18 = app("bvlshr", &[&t13, &s16]);
    let t19 = app("bvadd", &[&t8, &t16]);
    let t20 = app("bvadd", &[&t19, &t17]);
    let t21 = app("bvadd", &[&t20, &t18]);
    let t22 = mul(32, ah, bl);
    let hi = match bh {
        None => app("bvadd", &[&t21, &t22]),
        Some(bh) => {
            let t23 = mul(32, al, bh);
            let t24 = app("bvadd", &[&t21, &t22]);
            app("bvadd", &[&t24, &t23])
        }
    };
    (lo, hi)
}

/// Constant-free general lemma for [`wide_mul_exprs`] over free 32-bit words
/// `(al, ah, bl)` (and `bh` when `!khi_zero`), proved once under
/// `abstract_products` from the four algebraic plan lemmas.
fn wide_mul_lemma(khi_zero: bool) -> Certificate {
    let mut s = Script::new();
    let tag = if khi_zero { "wide_lo" } else { "wide" };
    s.comment(&format!(
        "recant-smt lift-rule lemma (two-word product plan): {tag}\nclaim: the wide two-word product group matches 64-bit multiplication"
    ));
    let al = s.declare("al", Sort::Bv(32));
    let ah = s.declare("ah", Sort::Bv(32));
    let bl = s.declare("bl", Sort::Bv(32));
    let bh = (!khi_zero).then(|| s.declare("bh", Sort::Bv(32)));
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let t1 = s.define("t1", Sort::Bv(32), &app("bvand", &[&al, &half]));
    let t2 = s.define("t2", Sort::Bv(32), &app("bvlshr", &[&al, &s16]));
    let b0 = s.define("b0", Sort::Bv(32), &app("bvand", &[&bl, &half]));
    let b1 = s.define("b1", Sort::Bv(32), &app("bvlshr", &[&bl, &s16]));
    let t5 = s.define("t5", Sort::Bv(32), &mul(32, &t1, &b0));
    let t6 = s.define("t6", Sort::Bv(32), &mul(32, &t1, &b1));
    let t7 = s.define("t7", Sort::Bv(32), &mul(32, &t2, &b0));
    let t8 = s.define("t8", Sort::Bv(32), &mul(32, &t2, &b1));
    let t22 = s.define("t22", Sort::Bv(32), &mul(32, &ah, &bl));
    let t23 = bh
        .as_ref()
        .map(|bh| s.define("t23", Sort::Bv(32), &mul(32, &al, bh)));
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    for (name, p, x, y) in [
        ("t5", &t5, &t1, &b0),
        ("t6", &t6, &t1, &b1),
        ("t7", &t7, &t2, &b0),
        ("t8", &t8, &t2, &b1),
    ] {
        let small = and(&[
            app("bvult", &[x, &lit(32, K16)]),
            app("bvult", &[y, &lit(32, K16)]),
        ]);
        let exact = eq(&z(p), &m(&z(x), &z(y)));
        s.assert_named(&format!("plan_exact_{name}"), &app("=>", &[&small, &exact]));
    }
    let (a0, a1, y0, y1) = (z(&t1), z(&t2), z(&b0), z(&b1));
    let halves = eq(
        &m(
            &sum(&[&scaled(&a1, K16), &a0]),
            &sum(&[&scaled(&y1, K16), &y0]),
        ),
        &sum(&[
            &m(&a0, &y0),
            &scaled(&sum(&[&m(&a0, &y1), &m(&a1, &y0)]), K16),
            &scaled(&m(&a1, &y1), K32),
        ]),
    );
    s.assert_named("plan_halves", &halves);
    let (xl, xh, yl) = (z(&al), z(&ah), z(&bl));
    let full_a = sum(&[&scaled(&xh, K32), &xl]);
    let full_b = match &bh {
        None => yl.clone(),
        Some(bh) => sum(&[&scaled(&z(bh), K32), &yl]),
    };
    if let Some(bh) = &bh {
        let yh = z(bh);
        let words = eq(
            &m(&full_a, &full_b),
            &sum(&[
                &m(&xl, &yl),
                &scaled(&sum(&[&m(&xh, &yl), &m(&xl, &yh)]), K32),
            ]),
        );
        s.assert_named("plan_words", &words);
        s.assert_named("plan_low_t22", &eq(&extract(31, 0, &m(&xh, &yl)), &t22));
        s.assert_named(
            "plan_low_t23",
            &eq(&extract(31, 0, &m(&xl, &yh)), t23.as_ref().expect("t23")),
        );
    } else {
        let words = eq(
            &m(&full_a, &yl),
            &sum(&[&m(&xl, &yl), &scaled(&m(&xh, &yl), K32)]),
        );
        s.assert_named("plan_words_lo", &words);
        s.assert_named("plan_low_t22", &eq(&extract(31, 0, &m(&xh, &yl)), &t22));
    }
    let (lo, hi) = wide_mul_exprs(&al, &ah, &bl, bh.as_deref());
    let prod = m(&full_a, &full_b);
    let claim = and(&[
        eq(&lo, &extract(31, 0, &prod)),
        eq(&hi, &extract(63, 32, &prod)),
    ]);
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    let mut sub = lemmas();
    if khi_zero {
        let mb = |a: &str, b: &str| app("bvmul", &[a, b]);
        let words_lo = eq(
            &mb(&sum(&[&scaled("xh", K32), "xl"]), "yl"),
            &sum(&[&mb("xl", "yl"), &scaled(&mb("xh", "yl"), K32)]),
        );
        sub[2] = general(
            "words_lo",
            "a 64-bit product with a 32-bit right operand",
            &[("xh", 64), ("xl", 64), ("yl", 64)],
            &words_lo,
        );
    }
    let mut inputs = vec![al, ah, bl];
    if let Some(bh) = bh {
        inputs.push(bh);
    }
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule two-word mul plan {tag}"),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: sub,
        refine: None,
    }
}

/// General lemmas of the plan for a constant multiplier `k > 0xffff`.
pub fn lemmas_const(khi_zero: bool, const_is_lhs: bool) -> Vec<Certificate> {
    let mut out = vec![wide_mul_lemma(khi_zero)];
    if const_is_lhs {
        let m = |a: &str, b: &str| app("bvmul", &[a, b]);
        out.push(general(
            "comm",
            "64-bit multiplication is commutative",
            &[("x", 64), ("y", 64)],
            &eq(&m("x", "y"), &m("y", "x")),
        ));
    }
    out
}

/// Plan instances for the 12-instruction `mul_u16` group (`2 <= k <= 0xffff`).
pub fn instances_u16(
    s: &mut Script,
    v: (&str, &str),
    k: u64,
    const_is_lhs: bool,
    t: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(), String> {
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    let c32 = lit(32, k);
    let c64 = z(&c32);
    for (p, a) in [("t3", "t1"), ("t4", "t2")] {
        let ta = t(a)?;
        let tp = mul(32, &ta, &c32);
        let small = and(&[
            app("bvult", &[&ta, &lit(32, K16)]),
            app("bvult", &[&c32, &lit(32, K16)]),
        ]);
        let exact = eq(&z(&tp), &m(&z(&ta), &c64));
        s.assert_named(&format!("plan_exact_{p}"), &app("=>", &[&small, &exact]));
        let bnd = app("bvule", &[&tp, &lit(32, 0xfffe_0001)]);
        s.assert_named(&format!("plan_bound16_{p}"), &app("=>", &[&small, &bnd]));
    }
    let (a0, a1) = (z(&t("t1")?), z(&t("t2")?));
    let halves = eq(
        &m(&sum(&[&scaled(&a1, K16), &a0]), &c64),
        &sum(&[&m(&a0, &c64), &scaled(&m(&a1, &c64), K16)]),
    );
    s.assert_named("plan_halves_u16", &halves);
    let (xl, xh) = (z(v.0), z(v.1));
    let full = sum(&[&scaled(&xh, K32), &xl]);
    let words = eq(
        &m(&full, &c64),
        &sum(&[&m(&xl, &c64), &scaled(&m(&xh, &c64), K32)]),
    );
    s.assert_named("plan_words_lo", &words);
    s.assert_named(
        "plan_low_t10",
        &eq(&extract(31, 0, &m(&xh, &c64)), &mul(32, v.1, &c32)),
    );
    if const_is_lhs {
        s.assert_named("plan_comm", &eq(&m(&c64, &full), &m(&full, &c64)));
    }
    Ok(())
}

/// Plan instances for a constant multiplier `k > 0xffff`: instantiates the
/// constant-free [`wide_mul_lemma`] at `(v.0, v.1, klo, khi)` (plus `comm`
/// when the constant is the left operand).
pub fn instances_const(s: &mut Script, v: (&str, &str), k: u64, const_is_lhs: bool) {
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    let klo = k & 0xffff_ffff;
    let khi = k >> 32;
    let bl = lit(32, klo);
    let bh = (khi != 0).then(|| lit(32, khi));
    let full_v = sum(&[&scaled(&z(v.1), K32), &z(v.0)]);
    let full_k = match &bh {
        None => z(&bl),
        Some(bh) => sum(&[&scaled(&z(bh), K32), &z(&bl)]),
    };
    let (lo, hi) = wide_mul_exprs(v.0, v.1, &bl, bh.as_deref());
    let prod = m(&full_v, &full_k);
    let wide = and(&[
        eq(&lo, &extract(31, 0, &prod)),
        eq(&hi, &extract(63, 32, &prod)),
    ]);
    s.assert_named("plan_wide_mul", &wide);
    if const_is_lhs {
        s.assert_named("plan_comm", &eq(&m(&full_k, &full_v), &m(&full_v, &full_k)));
    }
}

/// The instances of the plan as premises of `s`: `x` and `y` the 32-bit
/// words (low, high) of the two operands, `t` the group's values by name
/// (its halves `t1`..`t4`, the operands of its products).
pub fn instances(
    s: &mut Script,
    x: (&str, &str),
    y: (&str, &str),
    t: &dyn Fn(&str) -> Result<String, String>,
) -> Result<(), String> {
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    for (p, a, b) in [
        ("t5", "t1", "t3"),
        ("t6", "t1", "t4"),
        ("t7", "t2", "t3"),
        ("t8", "t2", "t4"),
    ] {
        let (ta, tb) = (t(a)?, t(b)?);
        let small = and(&[
            app("bvult", &[&ta, &lit(32, K16)]),
            app("bvult", &[&tb, &lit(32, K16)]),
        ]);
        let exact = eq(&z(&mul(32, &ta, &tb)), &m(&z(&ta), &z(&tb)));
        s.assert_named(&format!("plan_exact_{p}"), &app("=>", &[&small, &exact]));
    }
    let (a0, a1, b0, b1) = (z(&t("t1")?), z(&t("t2")?), z(&t("t3")?), z(&t("t4")?));
    let halves = eq(
        &m(
            &sum(&[&scaled(&a1, K16), &a0]),
            &sum(&[&scaled(&b1, K16), &b0]),
        ),
        &sum(&[
            &m(&a0, &b0),
            &scaled(&sum(&[&m(&a0, &b1), &m(&a1, &b0)]), K16),
            &scaled(&m(&a1, &b1), K32),
        ]),
    );
    s.assert_named("plan_halves", &halves);
    let (xl, xh, yl, yh) = (z(x.0), z(x.1), z(y.0), z(y.1));
    let words = eq(
        &m(
            &sum(&[&scaled(&xh, K32), &xl]),
            &sum(&[&scaled(&yh, K32), &yl]),
        ),
        &sum(&[
            &m(&xl, &yl),
            &scaled(&sum(&[&m(&xh, &yl), &m(&xl, &yh)]), K32),
        ]),
    );
    s.assert_named("plan_words", &words);
    s.assert_named(
        "plan_low_t22",
        &eq(&extract(31, 0, &m(&xh, &yl)), &mul(32, x.1, y.0)),
    );
    s.assert_named(
        "plan_low_t23",
        &eq(&extract(31, 0, &m(&xl, &yh)), &mul(32, x.0, y.1)),
    );
    Ok(())
}

/// The 64-bit reading of `sdiv a, b` with `flags`, `b` the group's
/// constant `2^k` (`1 <= k <= 31`: never 0 nor -1, so no undefined
/// behaviour): `bvsdiv`, poison when an operand is, or when `exact` leaves
/// a remainder.
pub(crate) fn sdiv(
    s: &mut Script,
    env: &HashMap<String, V>,
    flags: &[String],
    (a, b): (&Arg, &Arg),
) -> Result<V, String> {
    let (a, b) = (llvm_bv::operand(env, a, 64)?, llvm_bv::operand(env, b, 64)?);
    let mut p = vec![a.poison.clone(), b.poison.clone()];
    if flags.iter().any(|f| f == "exact") {
        let r = app("bvsrem", &[&a.bits, &b.bits]);
        p.push(not(&eq(&r, &lit(64, 0))));
    }
    let q = app("bvsdiv", &[&a.bits, &b.bits]);
    Ok(llvm_bv::define(s, &q, &or(&p), 64))
}
