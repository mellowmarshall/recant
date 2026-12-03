//! The `lift-wide128` lemma for `mul [nuw] [nsw] i128 %a, C`
//! (`crate::llvm_wide128_mul`).
//!
//! Connects the group's 32-bit half-word products and carry-propagated column
//! additions to `mul128(x, C)` in the abstract product form
//! (`crate::smtlib::abstract_products`) via the constant-free algebraic,
//! 32x32 -> 64, and pure-128-bit column-telescoping lemmas.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{bits, by_place, operand, place};
use crate::lift_wide128_mul_half::{
    general, low_lemma, mul_u32_full_exprs, mul_u32_full_lemma, mul_u32_u16_exprs,
    mul_u32_u16_lemma,
};
use crate::lift_wide128_mul_ring::{
    carry_place_lemma, expand_lemma, place_128, place_split_lemma, place_zext_lemma, top_add_lemma,
    word_col, word_sum_lemma,
};
use crate::llvm_wide128::Group;
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, mul, mul_exact, not, zext};

/// Pure 128-bit linear telescoping lemma proving that carry-chain equations
/// sum the column results to the exact sum of partial product terms.
pub(crate) fn col_sum_lemma(
    vars: &[String],
    eqs: &[String],
    r_syms: &[String; 4],
    p_syms: &[String],
) -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 mul plan: col_sum\nclaim: carry-chain column equations sum to the partial products in 128 bits");
    for v in vars {
        s.declare(v, Sort::Bv(128));
    }
    let lhs = app("bvadd", &[&r_syms[0], &r_syms[1], &r_syms[2], &r_syms[3]]);
    let rhs = match p_syms {
        [] => "(_ bv0 128)".to_string(),
        [only] => only.clone(),
        _ => {
            let refs: Vec<&str> = p_syms.iter().map(String::as_str).collect();
            app("bvadd", &refs)
        }
    };
    let conclusion = eq(&lhs, &rhs);
    let claim = if eqs.is_empty() {
        conclusion
    } else {
        app("=>", &[&and(eqs), &conclusion])
    };
    let premises = s.clone();
    s.assert_named("plan_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul plan col_sum".into(),
        query: two_checks(&premises, &s),
        inputs: vars.to_vec(),
        lemmas: Vec::new(),
        refine: None,
    }
}

fn bvadd_many(terms: &[String]) -> String {
    match terms {
        [] => "(_ bv0 128)".to_string(),
        [only] => only.clone(),
        _ => {
            let refs: Vec<&str> = terms.iter().map(String::as_str).collect();
            app("bvadd", &refs)
        }
    }
}

/// The `lift-wide128` lemma for `%v = mul [nuw] [nsw] i128 %a, c`.
pub(crate) fn lemma(g: &Group, c: u128) -> Result<Certificate, String> {
    let ws = by_place(&g.words, &g.value)?;
    let mut s = Script::new();
    s.comment(
        "recant-smt lift-wide128 lemma: mul\nclaim: the group's four 32-bit words do what 128-bit constant multiplication does",
    );
    s.raw(&mul_exact(128));
    let o = operand(&mut s);
    let mut src_idx = Vec::with_capacity(4);
    let mut cs = [0u32; 4];
    for (j, w) in ws.iter().enumerate() {
        let k = place(&w.from, &g.operand)? as usize;
        if w.off as usize != j {
            return Err(format!("`%{}`: column {} != {j}", w.name, w.off));
        }
        src_idx.push(k);
        cs[j] = w.c;
    }
    let c_lit = format!("(_ bv{c} 128)");
    let canon_cs = [
        c as u32,
        (c >> 32) as u32,
        (c >> 64) as u32,
        (c >> 96) as u32,
    ];
    let mut placed = Vec::new();
    for (j, &k) in canon_cs.iter().enumerate() {
        if k == 0 {
            continue;
        }
        for (i, xi) in o.xs.iter().enumerate().take(4 - j) {
            let p64 = mul(64, &zext(32, xi), &zext(32, &lit(32, u64::from(k))));
            placed.push(place_128(&p64, i + j));
        }
    }
    let full_x = app("concat", &[&o.xs[3], &o.xs[2], &o.xs[1], &o.xs[0]]);
    s.assert_named(
        "plan_expand",
        &eq(&app("mul128", &[&full_x, &c_lit]), &bvadd_many(&placed)),
    );

    // Parallel symbolic 128-bit ledger for `col_sum_lemma`.
    let mut sym_vars = Vec::new();
    let mut fresh = |tag: &str| {
        let name = format!("v{}_{tag}", sym_vars.len());
        sym_vars.push(name.clone());
        name
    };
    let mut cols: [Vec<(String, String)>; 4] = Default::default();
    let mut sym_prods = Vec::new();
    let mut conc_prods = Vec::new();
    let mut need_u16 = false;
    let mut need_full = false;
    let mut need_low = false;
    let mut need_one = false;
    let mut need_split = false;

    if c != 0 {
        for (j, &k) in cs.iter().enumerate() {
            if k == 0 {
                continue;
            }
            for i in 0..(4 - j) {
                let col = i + j;
                let xi = &o.xs[src_idx[i]];
                let k32 = lit(32, u64::from(k));
                let p64 = mul(64, &zext(32, xi), &zext(32, &k32));
                if k == 1 {
                    need_one = true;
                    s.assert_named(&format!("plan_one_{i}_{j}"), &eq(&p64, &zext(32, xi)));
                    s.assert_named(
                        &format!("plan_pz_{i}_{j}"),
                        &eq(&place_128(&zext(32, xi), col), &word_col(xi, col)),
                    );
                    let vs = fresh("one");
                    cols[col].push((xi.clone(), vs.clone()));
                    sym_prods.push(vs);
                    conc_prods.push(word_col(xi, col));
                } else if col == 3 {
                    need_low = true;
                    let lo = s.define(&format!("p{i}{j}_lo"), Sort::Bv(32), &mul(32, xi, &k32));
                    s.assert_named(
                        &format!("plan_low_{i}_{j}"),
                        &eq(&extract(31, 0, &p64), &lo),
                    );
                    let vs = fresh("low");
                    cols[3].push((lo.clone(), vs.clone()));
                    sym_prods.push(vs);
                    conc_prods.push(word_col(&lo, 3));
                } else {
                    need_split = true;
                    let (lo_e, hi_e) = if k <= 0xffff {
                        need_u16 = true;
                        mul_u32_u16_exprs(xi, &k32)
                    } else {
                        need_full = true;
                        mul_u32_full_exprs(xi, &k32)
                    };
                    let lo = s.define(&format!("p{i}{j}_lo"), Sort::Bv(32), &lo_e);
                    let hi = s.define(&format!("p{i}{j}_hi"), Sort::Bv(32), &hi_e);
                    let pair = app("concat", &[&hi, &lo]);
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
        }
    }

    let mut sym_eqs = Vec::new();
    let mut conc_eqs = Vec::new();
    let mut r_exprs = [String::new(), String::new(), String::new(), String::new()];
    let mut r_syms = [String::new(), String::new(), String::new(), String::new()];
    let mut need_carry = false;
    let mut need_top = false;

    for col in 0..4 {
        let terms = std::mem::take(&mut cols[col]);
        match terms.as_slice() {
            [] => {
                r_exprs[col] = lit(32, 0);
                r_syms[col] = "(_ bv0 128)".to_string();
            }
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
                        need_carry = true;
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
                        need_top = true;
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
    let col_sum_concl = eq(&r_conc, &bvadd_many(&conc_prods));
    let col_sum_inst = if conc_eqs.is_empty() {
        col_sum_concl
    } else {
        app("=>", &[&and(&conc_eqs), &col_sum_concl])
    };
    s.assert_named("plan_col_sum", &col_sum_inst);
    let r_cat = app(
        "concat",
        &[&r_exprs[3], &r_exprs[2], &r_exprs[1], &r_exprs[0]],
    );
    s.assert_named("plan_word_sum_r", &eq(&r_cat, &r_conc));

    let want = app("mul128", &[&o.x, &c_lit]);
    let mut gives = Vec::new();
    for q in &o.qs {
        gives.push(not(q));
    }
    for (col, r) in r_exprs.iter().enumerate() {
        gives.push(eq(r, &bits(col as u32, &want)));
    }
    let claim = app("=>", &[&not(&o.p), &and(&gives)]);
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));

    let mut lemmas = vec![
        expand_lemma(c),
        word_sum_lemma(),
        col_sum_lemma(&sym_vars, &sym_eqs, &r_syms, &sym_prods),
    ];
    if need_split {
        lemmas.push(place_split_lemma());
    }
    if need_carry {
        lemmas.push(carry_place_lemma());
    }
    if need_top {
        lemmas.push(top_add_lemma());
    }
    if need_u16 {
        lemmas.push(mul_u32_u16_lemma());
    }
    if need_full {
        lemmas.push(mul_u32_full_lemma());
    }
    if need_low {
        lemmas.push(low_lemma());
    }
    if need_one {
        lemmas.push(place_zext_lemma());
        let one = eq(
            &app("bvmul", &[&zext(32, "x"), &lit(64, 1)]),
            &zext(32, "x"),
        );
        lemmas.push(general(
            "one",
            "multiplying by 1 leaves a 64-bit word unchanged",
            &[("x", 32)],
            &one,
        ));
    }
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 mul".into(),
        query: two_checks(&premises, &s),
        inputs: o.inputs,
        lemmas,
        refine: None,
    })
}
