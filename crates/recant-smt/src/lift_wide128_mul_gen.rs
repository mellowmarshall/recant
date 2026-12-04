//! The `lift-wide128` lemma for `mul [nuw] [nsw] i128 %a, %b` of any two
//! values (#1211, `crate::llvm_wide128_mul::lines_gen`): `q16::isqrt`'s
//! `r * r` in `q16::sqrt_round`.
//!
//! The low 128 bits of the product are the ten word products `x_i * y_j`
//! with `i + j <= 3`, each placed at column `i + j` (the 4-limb ring
//! decomposition of `crate::lift_wide128_mul_ring`, its terms of column 4
//! and up being 0 modulo 2^128): below column 3 a 32x32 -> 64 half-word
//! product, in column 3 its low word. The lemma connects the group's
//! lines (each product as its half-word expressions, then columns 0 to 3
//! summed with explicit unsigned carries) to `mul128(x, y)` by the same
//! constant-free sub-lemmas as the other products: the expansion
//! ([`expand_gen_lemma`]), the 32x32 product, the low word, the placed
//! split, the carries, the top column and the column telescoping. No
//! query bit-blasts a 128-bit product.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{bits, by_place, operand, place};
use crate::lift_wide128_arith::second;
use crate::lift_wide128_mul::col_sum_lemma;
use crate::lift_wide128_mul_half::{low_lemma, mul_u32_full_exprs, mul_u32_full_lemma};
use crate::lift_wide128_mul_ring::{
    carry_place_lemma, expand_ring_s_lemma, place_128, place_split_lemma, shift_col, top_add_lemma,
    word_col, word_sum_lemma, zext_mul_lemma,
};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, mul_exact, not, zext};

/// `mul128(concat(a3..a0), concat(b3..b0))` is the sum of the ten placed
/// 64-bit word products `a_i * b_j` (`i + j <= 3`), by the word sums and
/// the 4-limb ring decomposition with word shifts.
fn expand_gen_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: expand_gen\nclaim: the 128-bit product of two values equals the sum of their ten placed 32x32 word products");
    s.raw(&mul_exact(128));
    let a: Vec<String> = (0..4)
        .map(|i| s.declare(&format!("a{i}"), Sort::Bv(32)))
        .collect();
    let b: Vec<String> = (0..4)
        .map(|i| s.declare(&format!("b{i}"), Sort::Bv(32)))
        .collect();
    let m128 = |u: &str, v: &str| app("mul128", &[u, v]);
    let xs: Vec<String> = a.iter().map(|w| zext(96, w)).collect();
    let ys: Vec<String> = b.iter().map(|w| zext(96, w)).collect();
    let sum = |v: &[String]| {
        app(
            "bvadd",
            &[
                &v[0],
                &shift_col(&v[1], 1),
                &shift_col(&v[2], 2),
                &shift_col(&v[3], 3),
            ],
        )
    };
    let (fa, fb) = (
        app("concat", &[&a[3], &a[2], &a[1], &a[0]]),
        app("concat", &[&b[3], &b[2], &b[1], &b[0]]),
    );
    s.assert_named("plan_word_sum_a", &eq(&fa, &sum(&xs)));
    s.assert_named("plan_word_sum_b", &eq(&fb, &sum(&ys)));
    let (mut ring, mut placed) = (Vec::new(), Vec::new());
    for (j, yj) in ys.iter().enumerate() {
        for (i, xi) in xs.iter().enumerate().take(4 - j) {
            let p128 = m128(xi, yj);
            ring.push(shift_col(&p128, i + j));
            let p64 = mul(64, &zext(32, &a[i]), &zext(32, &b[j]));
            s.assert_named(&format!("plan_zext_{i}_{j}"), &eq(&p128, &zext(64, &p64)));
            placed.push(place_128(&p64, i + j));
        }
    }
    let refs: Vec<&str> = ring.iter().map(String::as_str).collect();
    s.assert_named(
        "plan_ring_s",
        &eq(&m128(&sum(&xs), &sum(&ys)), &app("bvadd", &refs)),
    );
    let refs: Vec<&str> = placed.iter().map(String::as_str).collect();
    let claim = eq(&m128(&fa, &fb), &app("bvadd", &refs));
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan expand_gen".into(),
        query: two_checks(&premises, &s),
        inputs: a.into_iter().chain(b).collect(),
        lemmas: vec![word_sum_lemma(), expand_ring_s_lemma(), zext_mul_lemma()],
        refine: None,
    }
}

/// The `lift-wide128` lemma for `%v = mul [nuw] [nsw] i128 %a, %b`.
pub(crate) fn lemma(g: &Group) -> Result<Certificate, String> {
    let ws = by_place(&g.words, &g.value)?;
    let mut s = Script::new();
    s.comment(
        "recant-smt lift-wide128 lemma: mul_gen\nclaim: the low 128 bits of the ten word products, summed by columns with carries, are the 128-bit product of two values",
    );
    s.raw(&mul_exact(128));
    let (a, b) = (operand(&mut s), second(&mut s));
    let mut src = Vec::with_capacity(4);
    let mut rhs = Vec::with_capacity(4);
    for (j, w) in ws.iter().enumerate() {
        if w.off as usize != j {
            return Err(format!("`%{}`: column {} != {j}", w.name, w.off));
        }
        if w.c >= 4 {
            return Err(format!("`%{}`: second word {} out of range", w.name, w.c));
        }
        src.push(place(&w.from, &g.operand)? as usize);
        rhs.push(w.c as usize);
    }
    let cat = |xs: &[String]| app("concat", &[&xs[3], &xs[2], &xs[1], &xs[0]]);
    let mut canon = Vec::new();
    for (j, yj) in b.xs.iter().enumerate() {
        for (i, xi) in a.xs.iter().enumerate().take(4 - j) {
            let p64 = mul(64, &zext(32, xi), &zext(32, yj));
            canon.push(place_128(&p64, i + j));
        }
    }
    let refs: Vec<&str> = canon.iter().map(String::as_str).collect();
    s.assert_named(
        "plan_expand",
        &eq(
            &app("mul128", &[&cat(&a.xs), &cat(&b.xs)]),
            &app("bvadd", &refs),
        ),
    );

    // the symbolic 128-bit ledger of `col_sum_lemma`
    let mut sym_vars = Vec::new();
    let mut fresh = |tag: &str| {
        let name = format!("v{}_{tag}", sym_vars.len());
        sym_vars.push(name.clone());
        name
    };
    let mut cols: [Vec<(String, String)>; 4] = Default::default();
    let (mut sym_prods, mut conc_prods) = (Vec::new(), Vec::new());
    for i in 0..4 {
        for j in 0..(4 - i) {
            let col = i + j;
            let (xi, yj) = (&a.xs[src[i]], &b.xs[rhs[j]]);
            let p64 = mul(64, &zext(32, xi), &zext(32, yj));
            if col == 3 {
                let lo = s.define(&format!("p{i}{j}_lo"), Sort::Bv(32), &mul(32, xi, yj));
                s.assert_named(
                    &format!("plan_low_{i}_{j}"),
                    &eq(&extract(31, 0, &p64), &lo),
                );
                let vs = fresh("low");
                cols[3].push((lo.clone(), vs.clone()));
                sym_prods.push(vs);
                conc_prods.push(word_col(&lo, 3));
                continue;
            }
            let (lo_e, hi_e) = mul_u32_full_exprs(xi, yj);
            let lo = s.define(&format!("p{i}{j}_lo"), Sort::Bv(32), &lo_e);
            let hi = s.define(&format!("p{i}{j}_hi"), Sort::Bv(32), &hi_e);
            let pair = app("concat", &[&hi, &lo]);
            s.assert_named(&format!("plan_mul_{i}_{j}"), &eq(&pair, &p64));
            let split = app("bvadd", &[&word_col(&lo, col), &word_col(&hi, col + 1)]);
            s.assert_named(
                &format!("plan_split_{i}_{j}"),
                &eq(&place_128(&pair, col), &split),
            );
            let (vlo, vhi) = (fresh("lo"), fresh("hi"));
            cols[col].push((lo, vlo.clone()));
            cols[col + 1].push((hi, vhi.clone()));
            sym_prods.push(app("bvadd", &[&vlo, &vhi]));
            conc_prods.push(split);
        }
    }

    let (mut sym_eqs, mut conc_eqs) = (Vec::new(), Vec::new());
    let mut r_exprs: [String; 4] = Default::default();
    let mut r_syms: [String; 4] = Default::default();
    for col in 0..4 {
        let terms = std::mem::take(&mut cols[col]);
        let (mut acc_e, mut acc_s) = terms[0].clone();
        for (idx, (term_e, term_s)) in terms.iter().enumerate().skip(1) {
            let sum_e = s.define(
                &format!("c{col}_s{idx}"),
                Sort::Bv(32),
                &app("bvadd", &[&acc_e, term_e]),
            );
            let sum_s = fresh(&format!("c{col}_s{idx}"));
            let (sym_eq, conc_eq) = if col < 3 {
                let carry = ite(&app("bvult", &[&sum_e, &acc_e]), &lit(32, 1), &lit(32, 0));
                let cv_e = s.define(&format!("c{col}_k{idx}"), Sort::Bv(32), &carry);
                let cv_s = fresh(&format!("c{col}_k{idx}"));
                cols[col + 1].push((cv_e.clone(), cv_s.clone()));
                (
                    eq(
                        &app("bvadd", &[&acc_s, term_s]),
                        &app("bvadd", &[&sum_s, &cv_s]),
                    ),
                    eq(
                        &app("bvadd", &[&word_col(&acc_e, col), &word_col(term_e, col)]),
                        &app(
                            "bvadd",
                            &[&word_col(&sum_e, col), &word_col(&cv_e, col + 1)],
                        ),
                    ),
                )
            } else {
                (
                    eq(&sum_s, &app("bvadd", &[&acc_s, term_s])),
                    eq(
                        &word_col(&sum_e, 3),
                        &app("bvadd", &[&word_col(&acc_e, 3), &word_col(term_e, 3)]),
                    ),
                )
            };
            let tag = if col < 3 { "carry" } else { "top" };
            s.assert_named(&format!("plan_{tag}_{col}_{idx}"), &conc_eq);
            sym_eqs.push(sym_eq);
            conc_eqs.push(conc_eq);
            (acc_e, acc_s) = (sum_e, sum_s);
        }
        r_exprs[col] = acc_e;
        r_syms[col] = acc_s;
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
    let refs: Vec<&str> = conc_prods.iter().map(String::as_str).collect();
    let col_sum = eq(&r_conc, &app("bvadd", &refs));
    s.assert_named("plan_col_sum", &app("=>", &[&and(&conc_eqs), &col_sum]));
    let r_cat = app(
        "concat",
        &[&r_exprs[3], &r_exprs[2], &r_exprs[1], &r_exprs[0]],
    );
    s.assert_named("plan_word_sum_r", &eq(&r_cat, &r_conc));

    let want = app("mul128", &[&a.x, &b.x]);
    let mut gives: Vec<String> = a.qs.iter().chain(&b.qs).map(|q| not(q)).collect();
    for (col, r) in r_exprs.iter().enumerate() {
        gives.push(eq(r, &bits(col as u32, &want)));
    }
    let none = and(&[not(&a.p), not(&b.p)]);
    let claim = app("=>", &[&none, &and(&gives)]);
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul_gen".into(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: vec![
            expand_gen_lemma(),
            mul_u32_full_lemma(),
            low_lemma(),
            place_split_lemma(),
            carry_place_lemma(),
            top_add_lemma(),
            word_sum_lemma(),
            col_sum_lemma(&sym_vars, &sym_eqs, &r_syms, &sym_prods),
        ],
        refine: None,
    })
}
