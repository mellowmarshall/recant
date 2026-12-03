//! Constant-free 32x32 -> 64 half-word product sub-lemmas for
//! `lift_wide128_mul` (`mul [nuw] [nsw] i128 %a, C`).

use crate::cert::{Certificate, Claim, two_checks};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, mul, not, zext};

const K16: u64 = 1 << 16;
const K32: u64 = 1 << 32;

fn scaled64(a: &str, k: u64) -> String {
    app("bvmul", &[a, &lit(64, k)])
}

fn sum(ts: &[&str]) -> String {
    app("bvadd", ts)
}

pub(crate) fn general(name: &str, what: &str, decls: &[(&str, u32)], claim: &str) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 mul plan: {name}\nclaim: {what}"
    ));
    for (n, w) in decls {
        s.declare(n, Sort::Bv(*w));
    }
    let premises = s.clone();
    s.assert_named("plan_differs", &not(claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 mul plan {name}"),
        query: two_checks(&premises, &s),
        inputs: decls.iter().map(|(n, _)| n.to_string()).collect(),
        lemmas: Vec::new(),
        refine: None,
    }
}

pub(crate) fn mul_u32_u16_exprs(x: &str, k: &str) -> (String, String) {
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let x0 = app("bvand", &[x, &half]);
    let x1 = app("bvlshr", &[x, &s16]);
    let m0 = mul(32, &x0, k);
    let m1 = mul(32, &x1, k);
    let c0 = app("bvlshr", &[&m0, &s16]);
    let mid = app("bvadd", &[&m1, &c0]);
    let s0 = app("bvshl", &[&mid, &s16]);
    let l0 = app("bvand", &[&m0, &half]);
    let lo = app("bvor", &[&s0, &l0]);
    let hi = app("bvlshr", &[&mid, &s16]);
    (lo, hi)
}

pub(crate) fn mul_u32_full_exprs(x: &str, k: &str) -> (String, String) {
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let x0 = app("bvand", &[x, &half]);
    let x1 = app("bvlshr", &[x, &s16]);
    let k0 = app("bvand", &[k, &half]);
    let k1 = app("bvlshr", &[k, &s16]);
    let m00 = mul(32, &x0, &k0);
    let m01 = mul(32, &x0, &k1);
    let m10 = mul(32, &x1, &k0);
    let m11 = mul(32, &x1, &k1);
    let c0 = app("bvlshr", &[&m00, &s16]);
    let h01 = app("bvand", &[&m01, &half]);
    let h10 = app("bvand", &[&m10, &half]);
    let mid0 = app("bvadd", &[&c0, &h01]);
    let mid = app("bvadd", &[&mid0, &h10]);
    let s0 = app("bvshl", &[&mid, &s16]);
    let l0 = app("bvand", &[&m00, &half]);
    let lo = app("bvor", &[&s0, &l0]);
    let u01 = app("bvlshr", &[&m01, &s16]);
    let u10 = app("bvlshr", &[&m10, &s16]);
    let u13 = app("bvlshr", &[&mid, &s16]);
    let hi0 = app("bvadd", &[&m11, &u01]);
    let hi1 = app("bvadd", &[&hi0, &u10]);
    let hi = app("bvadd", &[&hi1, &u13]);
    (lo, hi)
}

fn exact_sublemma() -> Certificate {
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
    general(
        "exact",
        "a product of two words below 2^16 is exact in 32 bits",
        &[("x", 32), ("y", 32)],
        &exact,
    )
}

pub(crate) fn mul_u32_u16_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: u16\nclaim: 32x16 -> 64 half-word product equals 64-bit product");
    let x = s.declare("x", Sort::Bv(32));
    let k = s.declare("k", Sort::Bv(32));
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let x0 = s.define("x0", Sort::Bv(32), &app("bvand", &[&x, &half]));
    let x1 = s.define("x1", Sort::Bv(32), &app("bvlshr", &[&x, &s16]));
    let m0 = s.define("m0", Sort::Bv(32), &mul(32, &x0, &k));
    let m1 = s.define("m1", Sort::Bv(32), &mul(32, &x1, &k));
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    let small_k = app("bvult", &[&k, &lit(32, K16)]);
    for (tag, p, a) in [("m0", &m0, &x0), ("m1", &m1, &x1)] {
        let small = and(&[app("bvult", &[a, &lit(32, K16)]), small_k.clone()]);
        s.assert_named(
            &format!("plan_exact_{tag}"),
            &app("=>", &[&small, &eq(&z(p), &m(&z(a), &z(&k)))]),
        );
        s.assert_named(
            &format!("plan_bound16_{tag}"),
            &app("=>", &[&small, &app("bvule", &[p, &lit(32, 0xfffe_0001)])]),
        );
    }
    let halves = eq(
        &m(&sum(&[&scaled64(&z(&x1), K16), &z(&x0)]), &z(&k)),
        &sum(&[&m(&z(&x0), &z(&k)), &scaled64(&m(&z(&x1), &z(&k)), K16)]),
    );
    s.assert_named("plan_halves_u16", &halves);
    let (lo, hi) = mul_u32_u16_exprs(&x, &k);
    let claim = app(
        "=>",
        &[
            &small_k,
            &eq(&app("concat", &[&hi, &lo]), &m(&z(&x), &z(&k))),
        ],
    );
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    let mb = |a: &str, b: &str| app("bvmul", &[a, b]);
    let small = |a: &str| app("bvult", &[a, &lit(32, K16)]);
    let bound16 = app(
        "=>",
        &[
            &and(&[small("x"), small("y")]),
            &app("bvule", &[&mb("x", "y"), &lit(32, 0xfffe_0001)]),
        ],
    );
    let halves_gen = eq(
        &mb(&sum(&[&scaled64("x1", K16), "x0"]), "y"),
        &sum(&[&mb("x0", "y"), &scaled64(&mb("x1", "y"), K16)]),
    );
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan u16".into(),
        query: two_checks(&premises, &s),
        inputs: vec![x, k],
        lemmas: vec![
            exact_sublemma(),
            general(
                "bound16",
                "a product of two words below 2^16 is at most (2^16 - 1)^2",
                &[("x", 32), ("y", 32)],
                &bound16,
            ),
            general(
                "halves_u16",
                "a 64-bit product with one operand split at 16 bits",
                &[("x1", 64), ("x0", 64), ("y", 64)],
                &halves_gen,
            ),
        ],
        refine: None,
    }
}

pub(crate) fn mul_u32_full_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: full\nclaim: 32x32 -> 64 half-word product equals 64-bit product");
    let x = s.declare("x", Sort::Bv(32));
    let k = s.declare("k", Sort::Bv(32));
    let half = lit(32, 0xffff);
    let s16 = lit(32, 16);
    let x0 = s.define("x0", Sort::Bv(32), &app("bvand", &[&x, &half]));
    let x1 = s.define("x1", Sort::Bv(32), &app("bvlshr", &[&x, &s16]));
    let k0 = s.define("k0", Sort::Bv(32), &app("bvand", &[&k, &half]));
    let k1 = s.define("k1", Sort::Bv(32), &app("bvlshr", &[&k, &s16]));
    let m00 = s.define("m00", Sort::Bv(32), &mul(32, &x0, &k0));
    let m01 = s.define("m01", Sort::Bv(32), &mul(32, &x0, &k1));
    let m10 = s.define("m10", Sort::Bv(32), &mul(32, &x1, &k0));
    let m11 = s.define("m11", Sort::Bv(32), &mul(32, &x1, &k1));
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| mul(64, a, b);
    for (tag, p, a, b) in [
        ("m00", &m00, &x0, &k0),
        ("m01", &m01, &x0, &k1),
        ("m10", &m10, &x1, &k0),
        ("m11", &m11, &x1, &k1),
    ] {
        let small = and(&[
            app("bvult", &[a, &lit(32, K16)]),
            app("bvult", &[b, &lit(32, K16)]),
        ]);
        s.assert_named(
            &format!("plan_exact_{tag}"),
            &app("=>", &[&small, &eq(&z(p), &m(&z(a), &z(b)))]),
        );
    }
    let (a0, a1, b0, b1) = (z(&x0), z(&x1), z(&k0), z(&k1));
    let halves = eq(
        &m(
            &sum(&[&scaled64(&a1, K16), &a0]),
            &sum(&[&scaled64(&b1, K16), &b0]),
        ),
        &sum(&[
            &m(&a0, &b0),
            &scaled64(&sum(&[&m(&a0, &b1), &m(&a1, &b0)]), K16),
            &scaled64(&m(&a1, &b1), K32),
        ]),
    );
    s.assert_named("plan_halves", &halves);
    let (lo, hi) = mul_u32_full_exprs(&x, &k);
    let claim = eq(&app("concat", &[&hi, &lo]), &m(&z(&x), &z(&k)));
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    let mb = |a: &str, b: &str| app("bvmul", &[a, b]);
    let halves_gen = eq(
        &mb(
            &sum(&[&scaled64("x1", K16), "x0"]),
            &sum(&[&scaled64("y1", K16), "y0"]),
        ),
        &sum(&[
            &mb("x0", "y0"),
            &scaled64(&sum(&[&mb("x0", "y1"), &mb("x1", "y0")]), K16),
            &scaled64(&mb("x1", "y1"), K32),
        ]),
    );
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan full".into(),
        query: two_checks(&premises, &s),
        inputs: vec![x, k],
        lemmas: vec![
            exact_sublemma(),
            general(
                "halves",
                "a 64-bit product split at 16 bits",
                &[("x1", 64), ("x0", 64), ("y1", 64), ("y0", 64)],
                &halves_gen,
            ),
        ],
        refine: None,
    }
}

pub(crate) fn low_lemma() -> Certificate {
    let z = |a: &str| zext(32, a);
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let claim = eq(&extract(31, 0, &m(&z("x"), &z("y"))), &m("x", "y"));
    general(
        "low",
        "the low word of a 64-bit product of zero-extended words",
        &[("x", 32), ("y", 32)],
        &claim,
    )
}
