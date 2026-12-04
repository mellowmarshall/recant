//! The `lift-wide128` lemma for `mul [nuw] [nsw] i128 %a, %b` where `%a` and
//! `%b` are `zext i64` values (`crate::llvm_wide128_mul::lines_u64_pair`).
//!
//! Proves the unsigned 64x64->128 schoolbook lowering (four unsigned 32x32->64
//! half-word products reduced across columns 0..3 with explicit unsigned
//! carries) against 128-bit `mul128(x, y)` via constant-free algebraic,
//! 32x32->64, and pure-128-bit column-telescoping sub-lemmas with zero
//! nonlinear 64-bit/128-bit bit-blasting in the top-level query.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{by_place, operand, place};
use crate::lift_wide128_arith::second;
use crate::lift_wide128_mul::col_sum_lemma;
use crate::lift_wide128_mul_half::{general, mul_u32_full_exprs, mul_u32_full_lemma};
use crate::lift_wide128_mul_ring::{
    carry_place_lemma, place_128, place_split_lemma, shift_col, shift_mul_lemma, top_add_lemma,
    word_col, word_sum_lemma, zext_mul_lemma,
};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, mul, mul_exact, not, zext};

const B32: &str = "(_ bv4294967296 128)";
const B64: &str = "(_ bv18446744073709551616 128)";

fn u64_ring_lemma() -> Certificate {
    let m = |a: &str, b: &str| app("bvmul", &[a, b]);
    let x = app("bvadd", &["x0", &m("x1", B32)]);
    let y = app("bvadd", &["y0", &m("y1", B32)]);
    let rhs = app(
        "bvadd",
        &[
            &m("x0", "y0"),
            &m(&m("x0", "y1"), B32),
            &m(&m("x1", "y0"), B32),
            &m(&m("x1", "y1"), B64),
        ],
    );
    general(
        "u64_ring",
        "2-limb 128-bit ring distributivity modulo 2^128",
        &[("x0", 128), ("x1", 128), ("y0", 128), ("y1", 128)],
        &eq(&m(&x, &y), &rhs),
    )
}

fn expand_u64_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: expand_u64\nclaim: 128-bit product of two zext64 values equals sum of four placed 32x32->64 products");
    s.raw(&mul_exact(128));
    let a = [s.declare("a0", Sort::Bv(32)), s.declare("a1", Sort::Bv(32))];
    let b = [s.declare("b0", Sort::Bv(32)), s.declare("b1", Sort::Bv(32))];
    let xs = [zext(96, &a[0]), zext(96, &a[1])];
    let ys = [zext(96, &b[0]), zext(96, &b[1])];
    let m128 = |u: &str, v: &str| app("mul128", &[u, v]);

    s.assert_named("plan_sx1", &eq(&m128(&xs[1], B32), &shift_col(&xs[1], 1)));
    s.assert_named("plan_sy1", &eq(&m128(&ys[1], B32), &shift_col(&ys[1], 1)));

    let mut p128s = Vec::with_capacity(4);
    let mut placed = Vec::with_capacity(4);
    for (i, xi) in xs.iter().enumerate() {
        for (j, yj) in ys.iter().enumerate() {
            let p128 = m128(xi, yj);
            let p64 = mul(64, &zext(32, &a[i]), &zext(32, &b[j]));
            s.assert_named(&format!("plan_zext_{i}_{j}"), &eq(&p128, &zext(64, &p64)));
            let col = i + j;
            if col > 0 {
                let pow = if col == 1 { B32 } else { B64 };
                s.assert_named(
                    &format!("plan_sp_{i}_{j}"),
                    &eq(&m128(&p128, pow), &shift_col(&p128, col)),
                );
            }
            p128s.push(p128);
            placed.push(place_128(&p64, col));
        }
    }

    let x_sum = app("bvadd", &[&xs[0], &m128(&xs[1], B32)]);
    let y_sum = app("bvadd", &[&ys[0], &m128(&ys[1], B32)]);
    s.assert_named(
        "plan_u64_ring",
        &eq(
            &m128(&x_sum, &y_sum),
            &app(
                "bvadd",
                &[
                    &p128s[0],
                    &m128(&p128s[1], B32),
                    &m128(&p128s[2], B32),
                    &m128(&p128s[3], B64),
                ],
            ),
        ),
    );

    let z32 = lit(32, 0);
    let a_cat = app("concat", &[&z32, &z32, &a[1], &a[0]]);
    let b_cat = app("concat", &[&z32, &z32, &b[1], &b[0]]);
    let rhs = app("bvadd", &[&placed[0], &placed[1], &placed[2], &placed[3]]);
    let claim = eq(&m128(&a_cat, &b_cat), &rhs);
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan expand_u64".into(),
        query: two_checks(&premises, &s),
        inputs: vec![a[0].clone(), a[1].clone(), b[0].clone(), b[1].clone()],
        lemmas: vec![u64_ring_lemma(), shift_mul_lemma(), zext_mul_lemma()],
        refine: None,
    }
}

/// The `lift-wide128` lemma for `%v = mul [nuw] [nsw] i128 %a, %b` (`zext i64`).
pub(crate) fn lemma(g: &Group) -> Result<Certificate, String> {
    let ws = by_place(&g.words, &g.value)?;
    let mut s = Script::new();
    s.comment(
        "recant-smt lift-wide128 lemma: mul_u64_pair (zext i64)\nclaim: unsigned 64x64->128 schoolbook lowering equals 128-bit multiplication of zero-extended i64 operands",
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

    let z32 = lit(32, 0);
    let a_cat = app("concat", &[&z32, &z32, &a.xs[1], &a.xs[0]]);
    let b_cat = app("concat", &[&z32, &z32, &b.xs[1], &b.xs[0]]);
    s.assert_named("a_not_poison", &not(&a.p));
    s.assert_named("b_not_poison", &not(&b.p));
    s.assert_named("pre_zext_a", &eq(&a.x, &a_cat));
    s.assert_named("pre_zext_b", &eq(&b.x, &b_cat));

    let mut placed_true = Vec::with_capacity(4);
    for (i, ai) in a.xs.iter().enumerate().take(2) {
        for (j, bj) in b.xs.iter().enumerate().take(2) {
            let p64 = mul(64, &zext(32, ai), &zext(32, bj));
            placed_true.push(place_128(&p64, i + j));
        }
    }
    s.assert_named(
        "plan_expand",
        &eq(
            &app("mul128", &[&a_cat, &b_cat]),
            &app(
                "bvadd",
                &[
                    &placed_true[0],
                    &placed_true[1],
                    &placed_true[2],
                    &placed_true[3],
                ],
            ),
        ),
    );

    let mut sym_vars = Vec::new();
    let mut fresh = |tag: &str| {
        let name = format!("v{}_{tag}", sym_vars.len());
        sym_vars.push(name.clone());
        name
    };
    let mut cols: [Vec<(String, String)>; 4] = Default::default();
    let mut sym_prods = Vec::with_capacity(4);
    let mut conc_prods = Vec::with_capacity(4);

    for (i, &si) in src_idx.iter().enumerate().take(2) {
        for (j, &rj) in rhs_idx.iter().enumerate().take(2) {
            let col = i + j;
            let xi = &a.xs[si];
            let yj = &b.xs[rj];
            let (lo_e, hi_e) = mul_u32_full_exprs(xi, yj);
            let lo = s.define(&format!("p{i}{j}_lo"), Sort::Bv(32), &lo_e);
            let hi = s.define(&format!("p{i}{j}_hi"), Sort::Bv(32), &hi_e);
            let pair = app("concat", &[&hi, &lo]);
            let p64 = mul(64, &zext(32, xi), &zext(32, yj));
            s.assert_named(&format!("plan_mul_{i}_{j}"), &eq(&pair, &p64));
            let split_rhs = app("bvadd", &[&word_col(&lo, col), &word_col(&hi, col + 1)]);
            s.assert_named(
                &format!("plan_split_{i}_{j}"),
                &eq(&place_128(&pair, col), &split_rhs),
            );
            let vlo = fresh("lo");
            let vhi = fresh("hi");
            cols[col].push((lo, vlo.clone()));
            cols[col + 1].push((hi, vhi.clone()));
            sym_prods.push(app("bvadd", &[&vlo, &vhi]));
            conc_prods.push(split_rhs);
        }
    }

    let mut sym_eqs = Vec::new();
    let mut conc_eqs = Vec::new();
    let mut r_exprs = [String::new(), String::new(), String::new(), String::new()];
    let mut r_syms = [String::new(), String::new(), String::new(), String::new()];

    for col in 0..4 {
        let terms = std::mem::take(&mut cols[col]);
        match terms.as_slice() {
            [(only_e, only_s)] => {
                r_exprs[col] = only_e.clone();
                r_syms[col] = only_s.clone();
            }
            _ => {
                let (mut acc_e, mut acc_s) = terms[0].clone();
                for (idx, (term_e, term_s)) in terms.iter().enumerate().skip(1) {
                    let sum_e = s.define(
                        &format!("c{col}_s{idx}"),
                        Sort::Bv(32),
                        &app("bvadd", &[&acc_e, term_e]),
                    );
                    let sum_s = fresh(&format!("c{col}_s{idx}"));
                    if col < 3 {
                        let carry = ite(&app("bvult", &[&sum_e, &acc_e]), &lit(32, 1), &lit(32, 0));
                        let cv_e = s.define(&format!("c{col}_k{idx}"), Sort::Bv(32), &carry);
                        let cv_s = fresh(&format!("c{col}_k{idx}"));
                        cols[col + 1].push((cv_e.clone(), cv_s.clone()));
                        let sym_eq = eq(
                            &app("bvadd", &[&acc_s, term_s]),
                            &app("bvadd", &[&sum_s, &cv_s]),
                        );
                        let conc_eq = eq(
                            &app("bvadd", &[&word_col(&acc_e, col), &word_col(term_e, col)]),
                            &app(
                                "bvadd",
                                &[&word_col(&sum_e, col), &word_col(&cv_e, col + 1)],
                            ),
                        );
                        s.assert_named(&format!("plan_carry_{col}_{idx}"), &conc_eq);
                        sym_eqs.push(sym_eq);
                        conc_eqs.push(conc_eq);
                    } else {
                        let sym_eq = eq(&sum_s, &app("bvadd", &[&acc_s, term_s]));
                        let conc_eq = eq(
                            &word_col(&sum_e, 3),
                            &app("bvadd", &[&word_col(&acc_e, 3), &word_col(term_e, 3)]),
                        );
                        s.assert_named(&format!("plan_top_{idx}"), &conc_eq);
                        sym_eqs.push(sym_eq);
                        conc_eqs.push(conc_eq);
                    }
                    acc_e = sum_e;
                    acc_s = sum_s;
                }
                r_exprs[col] = acc_e;
                r_syms[col] = acc_s;
            }
        }
    }

    let r_conc = app(
        "bvadd",
        &[
            &word_col(&r_exprs[0], 0),
            &word_col(&r_exprs[1], 1),
            &word_col(&r_exprs[2], 2),
            &word_col(&r_exprs[3], 3),
        ],
    );
    let col_sum_concl = eq(
        &r_conc,
        &app(
            "bvadd",
            &[
                &conc_prods[0],
                &conc_prods[1],
                &conc_prods[2],
                &conc_prods[3],
            ],
        ),
    );
    s.assert_named(
        "plan_col_sum",
        &app("=>", &[&and(&conc_eqs), &col_sum_concl]),
    );
    let r_cat = app(
        "concat",
        &[&r_exprs[3], &r_exprs[2], &r_exprs[1], &r_exprs[0]],
    );
    s.assert_named("plan_word_sum_r", &eq(&r_cat, &r_conc));

    let wide = app("mul128", &[&a.x, &b.x]);
    let premises = s.clone();
    s.assert_named("group_differs", &not(&eq(&r_cat, &wide)));
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul_u64_pair".into(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: vec![
            expand_u64_lemma(),
            mul_u32_full_lemma(),
            place_split_lemma(),
            carry_place_lemma(),
            top_add_lemma(),
            word_sum_lemma(),
            col_sum_lemma(&sym_vars, &sym_eqs, &r_syms, &sym_prods),
        ],
        refine: None,
    })
}
