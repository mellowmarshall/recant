//! The `lift-wide128` lemma for `mul [nuw] [nsw] i128 %a, %b` where `%a` and
//! `%b` are `sext i32` values (`crate::llvm_wide128_mul::lines_pair`).
//!
//! Proves the signed 32x32->128 lowering (one unsigned 32x32->64 half-word
//! product, signed high-word correction `p.hi - (a.w1 & b.w0) - (b.w1 & a.w0)`,
//! and sign extension to words 2 and 3) against 128-bit `mul128(x, y)` via
//! a separated signed-correction lemma (`mul_sext32_signed_lemma`, zero `mul32`
//! terms) proved from four universal `QF_BV` sub-lemmas, composed with
//! `mul_u32_full_lemma`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{by_place, operand, place};
use crate::lift_wide128_arith::second;
use crate::lift_wide128_mul_half::{general, mul_u32_full_exprs, mul_u32_full_lemma};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, mul_exact, not, zext};

const K31: u64 = 1 << 31;
const K32: u64 = 1 << 32;
const K62: u64 = 1 << 62;

fn sext(n: u32, a: &str) -> String {
    format!("((_ sign_extend {n}) {a})")
}

/// For 64-bit `u, v <= 2^31`: `u * v <= 2^62` and `zext64(u * v) == zext64(u) * zext64(v)`.
fn mul64_abs_bound_lemma() -> Certificate {
    let bound = and(&[
        app("bvule", &["u", &lit(64, K31)]),
        app("bvule", &["v", &lit(64, K31)]),
    ]);
    let p64 = app("bvmul", &["u", "v"]);
    let p128 = app("bvmul", &[&zext(64, "u"), &zext(64, "v")]);
    let rhs = and(&[
        app("bvule", &[&p64, &lit(64, K62)]),
        eq(&zext(64, &p64), &p128),
    ]);
    general(
        "mul64_abs_bound",
        "for u, v <= 2^31: u*v <= 2^62 and zero-extension commutes with multiplication",
        &[("u", 64), ("v", 64)],
        &app("=>", &[&bound, &rhs]),
    )
}

/// Sign-negation laws for multiplication of width `w`.
fn mul_neg_lemma(w: u32) -> Certificate {
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let claim = and(&[
        eq(
            &m(&app("bvneg", &["x"]), "y"),
            &app("bvneg", &[&m("x", "y")]),
        ),
        eq(
            &m("x", &app("bvneg", &["y"])),
            &app("bvneg", &[&m("x", "y")]),
        ),
        eq(
            &m(&app("bvneg", &["x"]), &app("bvneg", &["y"])),
            &m("x", "y"),
        ),
    ]);
    general(
        if w == 128 { "mul128_neg" } else { "mul64_neg" },
        "multiplication commutes with two's-complement negation",
        &[("x", w), ("y", w)],
        &claim,
    )
}

/// Exact 64-bit ring identity connecting `(ua - a_neg*2^32) * (ub - b_neg*2^32)`
/// to `ua * ub - a_neg*(ub << 32) - b_neg*(ua << 32)`.
fn mul64_signed_shift_lemma() -> Certificate {
    let an = eq("a_neg", "(_ bv1 1)");
    let bn = eq("b_neg", "(_ bv1 1)");
    let k32 = lit(64, K32);
    let z64 = lit(64, 0);
    let s32 = lit(64, 32);
    let lhs = app(
        "bvmul",
        &[
            &app("bvsub", &["ua", &ite(&an, &k32, &z64)]),
            &app("bvsub", &["ub", &ite(&bn, &k32, &z64)]),
        ],
    );
    let rhs = app(
        "bvsub",
        &[
            &app(
                "bvsub",
                &[
                    &app("bvmul", &["ua", "ub"]),
                    &ite(&an, &app("bvshl", &["ub", &s32]), &z64),
                ],
            ),
            &ite(&bn, &app("bvshl", &["ua", &s32]), &z64),
        ],
    );
    general(
        "mul64_signed_shift",
        "64-bit product with conditional 2^32 subtractions expands to shifted subtractions",
        &[("a_neg", 1), ("b_neg", 1), ("ua", 64), ("ub", 64)],
        &eq(&lhs, &rhs),
    )
}

/// Signed high-word adjustment and 128-bit sign extension of an unsigned
/// 32x32->64 product `(p_hi, p_lo) = mul64(zext32(a), zext32(b))`.
/// Kept separate from `mul32` half-word expansion so Z3 solves `mul64`/`mul128`
/// in ~1.3s with zero `mul32` Ackermann interference.
fn mul_sext32_signed_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment(
        "recant-smt lift-wide128 mul plan: sext32_signed\nclaim: signed adjustment of unsigned 32x32->64 product equals mul128(sext96(a), sext96(b))",
    );
    s.raw(&mul_exact(128));
    let a = s.declare("a", Sort::Bv(32));
    let b = s.declare("b", Sort::Bv(32));
    let p_lo = s.declare("p_lo", Sort::Bv(32));
    let p_hi = s.declare("p_hi", Sort::Bv(32));
    let (ua64, ub64) = (zext(32, &a), zext(32, &b));
    let (sa64, sb64) = (sext(32, &a), sext(32, &b));
    let (x, y) = (sext(96, &a), sext(96, &b));
    let m64 = |u: &str, v: &str| mul(64, u, v);
    let m128 = |u: &str, v: &str| app("mul128", &[u, v]);

    s.assert_named(
        "pre_u64",
        &eq(&app("concat", &[&p_hi, &p_lo]), &m64(&ua64, &ub64)),
    );

    let a_neg = eq(&extract(31, 31, &a), "(_ bv1 1)");
    let b_neg = eq(&extract(31, 31, &b), "(_ bv1 1)");
    let a_abs = s.define(
        "a_abs",
        Sort::Bv(64),
        &ite(&a_neg, &app("bvneg", &[&sa64]), &sa64),
    );
    let b_abs = s.define(
        "b_abs",
        Sort::Bv(64),
        &ite(&b_neg, &app("bvneg", &[&sb64]), &sb64),
    );
    let (a_abs128, b_abs128) = (zext(64, &a_abs), zext(64, &b_abs));

    let abs_bound = and(&[
        app("bvule", &[&a_abs, &lit(64, K31)]),
        app("bvule", &[&b_abs, &lit(64, K31)]),
    ]);
    let abs_p64 = m64(&a_abs, &b_abs);
    let abs_p128 = m128(&a_abs128, &b_abs128);
    s.assert_named(
        "plan_abs_bound",
        &app(
            "=>",
            &[
                &abs_bound,
                &and(&[
                    app("bvule", &[&abs_p64, &lit(64, K62)]),
                    eq(&zext(64, &abs_p64), &abs_p128),
                ]),
            ],
        ),
    );

    let (k32, z64, s32) = (lit(64, K32), lit(64, 0), lit(64, 32));
    s.assert_named(
        "plan_signed_shift",
        &eq(
            &m64(
                &app("bvsub", &[&ua64, &ite(&a_neg, &k32, &z64)]),
                &app("bvsub", &[&ub64, &ite(&b_neg, &k32, &z64)]),
            ),
            &app(
                "bvsub",
                &[
                    &app(
                        "bvsub",
                        &[
                            &m64(&ua64, &ub64),
                            &ite(&a_neg, &app("bvshl", &[&ub64, &s32]), &z64),
                        ],
                    ),
                    &ite(&b_neg, &app("bvshl", &[&ua64, &s32]), &z64),
                ],
            ),
        ),
    );

    let (na64, nb64) = (app("bvneg", &[&a_abs]), app("bvneg", &[&b_abs]));
    s.assert_named(
        "plan_neg64_l",
        &app(
            "=>",
            &[
                &and(&[eq(&sa64, &na64), eq(&sb64, &b_abs)]),
                &eq(&m64(&sa64, &sb64), &app("bvneg", &[&abs_p64])),
            ],
        ),
    );
    s.assert_named(
        "plan_neg64_r",
        &app(
            "=>",
            &[
                &and(&[eq(&sa64, &a_abs), eq(&sb64, &nb64)]),
                &eq(&m64(&sa64, &sb64), &app("bvneg", &[&abs_p64])),
            ],
        ),
    );
    s.assert_named(
        "plan_neg64_lr",
        &app(
            "=>",
            &[
                &and(&[eq(&sa64, &na64), eq(&sb64, &nb64)]),
                &eq(&m64(&sa64, &sb64), &abs_p64),
            ],
        ),
    );

    let (na128, nb128) = (app("bvneg", &[&a_abs128]), app("bvneg", &[&b_abs128]));
    s.assert_named(
        "plan_neg128_l",
        &app(
            "=>",
            &[
                &and(&[eq(&x, &na128), eq(&y, &b_abs128)]),
                &eq(&m128(&x, &y), &app("bvneg", &[&abs_p128])),
            ],
        ),
    );
    s.assert_named(
        "plan_neg128_r",
        &app(
            "=>",
            &[
                &and(&[eq(&x, &a_abs128), eq(&y, &nb128)]),
                &eq(&m128(&x, &y), &app("bvneg", &[&abs_p128])),
            ],
        ),
    );
    s.assert_named(
        "plan_neg128_lr",
        &app(
            "=>",
            &[
                &and(&[eq(&x, &na128), eq(&y, &nb128)]),
                &eq(&m128(&x, &y), &abs_p128),
            ],
        ),
    );

    let sa = app("bvand", &[&app("bvashr", &[&a, &lit(32, 31)]), &b]);
    let sb = app("bvand", &[&app("bvashr", &[&b, &lit(32, 31)]), &a]);
    let w1 = s.define(
        "w1",
        Sort::Bv(32),
        &app("bvsub", &[&app("bvsub", &[&p_hi, &sa]), &sb]),
    );
    let w2 = s.define("w2", Sort::Bv(32), &app("bvashr", &[&w1, &lit(32, 31)]));
    let claim = eq(&app("concat", &[&w2, &w2, &w1, &p_lo]), &m128(&x, &y));
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan sext32_signed".into(),
        query: two_checks(&premises, &s),
        inputs: vec![a, b, p_lo, p_hi],
        lemmas: vec![
            mul64_abs_bound_lemma(),
            mul64_signed_shift_lemma(),
            mul_neg_lemma(64),
            mul_neg_lemma(128),
        ],
        refine: None,
    }
}

/// The `lift-wide128` lemma for `%v = mul [nuw] [nsw] i128 %a, %b` (`sext i32`).
pub(crate) fn lemma(g: &Group) -> Result<Certificate, String> {
    let ws = by_place(&g.words, &g.value)?;
    let mut s = Script::new();
    s.comment(
        "recant-smt lift-wide128 lemma: mul_pair (sext i32)\nclaim: signed 32x32->128 lowering equals 128-bit multiplication of sign-extended i32 operands",
    );
    s.raw(&mul_exact(128));
    let (a, b) = (operand(&mut s), second(&mut s));
    let mut src_idx = Vec::with_capacity(4);
    let mut rhs_idx = Vec::with_capacity(4);
    for (j, w) in ws.iter().enumerate() {
        let k = place(&w.from, &g.operand)? as usize;
        if w.off as usize != j {
            return Err(format!("`%{}`: column {} != {j}", w.name, w.off));
        }
        if w.c >= 4 {
            return Err(format!("`%{}`: rhs word {} out of range", w.name, w.c));
        }
        src_idx.push(k);
        rhs_idx.push(w.c as usize);
    }

    s.assert_named("a_not_poison", &not(&a.p));
    s.assert_named("b_not_poison", &not(&b.p));
    s.assert_named("pre_sext_a", &eq(&a.x, &sext(96, &a.xs[0])));
    s.assert_named("pre_sext_b", &eq(&b.x, &sext(96, &b.xs[0])));

    let (a_lo, a_hi) = (&a.xs[src_idx[0]], &a.xs[src_idx[1]]);
    let (b_lo, b_hi) = (&b.xs[rhs_idx[0]], &b.xs[rhs_idx[1]]);
    let (p_lo_e, p_hi_e) = mul_u32_full_exprs(a_lo, b_lo);
    let p_lo = s.define("p_lo", Sort::Bv(32), &p_lo_e);
    let p_hi = s.define("p_hi", Sort::Bv(32), &p_hi_e);
    let sa = s.define("sa", Sort::Bv(32), &app("bvand", &[a_hi, b_lo]));
    let sb = s.define("sb", Sort::Bv(32), &app("bvand", &[b_hi, a_lo]));
    let h0 = s.define("h0", Sort::Bv(32), &app("bvsub", &[&p_hi, &sa]));
    let w1 = s.define("w1", Sort::Bv(32), &app("bvsub", &[&h0, &sb]));
    let w2 = s.define("w2", Sort::Bv(32), &app("bvashr", &[&w1, &lit(32, 31)]));
    let out = [p_lo.clone(), w1, w2.clone(), w2];

    let p64 = mul(64, &zext(32, a_lo), &zext(32, b_lo));
    s.assert_named("plan_mul_u32", &eq(&app("concat", &[&p_hi, &p_lo]), &p64));

    let (a0, b0) = (&a.xs[0], &b.xs[0]);
    let p64_true = mul(64, &zext(32, a0), &zext(32, b0));
    let sa_t = app("bvand", &[&app("bvashr", &[a0, &lit(32, 31)]), b0]);
    let sb_t = app("bvand", &[&app("bvashr", &[b0, &lit(32, 31)]), a0]);
    let w1_t = app("bvsub", &[&app("bvsub", &[&p_hi, &sa_t]), &sb_t]);
    let w2_t = app("bvashr", &[&w1_t, &lit(32, 31)]);
    s.assert_named(
        "plan_sext32_signed",
        &app(
            "=>",
            &[
                &eq(&app("concat", &[&p_hi, &p_lo]), &p64_true),
                &eq(
                    &app("concat", &[&w2_t, &w2_t, &w1_t, &p_lo]),
                    &app("mul128", &[&sext(96, a0), &sext(96, b0)]),
                ),
            ],
        ),
    );

    let wide = app("mul128", &[&a.x, &b.x]);
    let words = app("concat", &[&out[3], &out[2], &out[1], &out[0]]);
    let premises = s.clone();
    s.assert_named("group_differs", &not(&eq(&words, &wide)));
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 mul_pair `{}`", g.value),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: vec![mul_u32_full_lemma(), mul_sext32_signed_lemma()],
        refine: None,
    })
}
