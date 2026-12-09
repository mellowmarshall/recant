//! The `lift-wide128` lemmas of four-word `lshr`/`ashr i128` groups (#1011,
//! #1536, `crate::llvm_wide128_shift`). For constant shifts `K`, the operand is
//! bits `x` with a poison flag, its words `x.wK` (`crate::lift_wide128::operand`),
//! and when `x` is not poison each defined word `r.wJ` is not poison and equals
//! bits `32J..=32J+31` of `x >> K`. For variable shifts `%a, %b` (`Op::LshrVar`,
//! `Op::AshrVar`), [`var_cert`] evaluates the group's real 7-stage barrel-shifter
//! lines through `llvm_bv`, binds each stage's output to its real `env` words,
//! instantiates the 7 per-stage `QF_BV` lemmas and 7 concrete `bvlshr`/`bvashr`
//! top-down step lemmas on those real terms, and proves the group's real output
//! words match `bvlshr`/`bvashr` of `(x, y)` whenever `!p_x && !p_y && y < 128`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{bits, by_place, operand, place};
use crate::llvm_wide128::{Group, Op};
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not, or};
use std::collections::HashMap;

/// The claim and inputs of the lemma of `lshr` group `g` by `k`.
pub(crate) fn lemma(s: &mut Script, g: &Group, k: u32) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let want = app("bvlshr", &[&o.x, &format!("(_ bv{k} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off > 32 || w.c > 31 || (w.off == 32 && w.c > 0) {
            return Err(format!("`%{}`: shifts {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        let mut r = app("bvlshr", &[&o.xs[from], &lit(32, u64::from(w.off))]);
        gives.push(not(&o.qs[from]));
        if w.c > 0 {
            let up = crate::llvm_wide128_shift::next(&g.operand, &w.from)
                .ok_or(format!("`%{}` is no word of `%{}`", w.from, g.operand))?;
            let up = place(&up, &g.operand)? as usize;
            let high = app("bvshl", &[&o.xs[up], &lit(32, u64::from(w.c))]);
            r = app("bvor", &[&r, &high]);
            gives.push(not(&o.qs[up]));
        }
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

/// The claim and inputs of the lemma of `ashr` group `g` by `k`.
pub(crate) fn ashr_lemma(
    s: &mut Script,
    g: &Group,
    k: u32,
) -> Result<(String, Vec<String>), String> {
    let o = operand(s);
    let want = app("bvashr", &[&o.x, &format!("(_ bv{k} 128)")]);
    let mut gives = Vec::new();
    for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
        if w.off > 32 || w.c > 31 || (w.off == 32 && w.c > 0) {
            return Err(format!("`%{}`: shifts {} and {}", w.name, w.off, w.c));
        }
        let from = place(&w.from, &g.operand)? as usize;
        gives.push(not(&o.qs[from]));
        let r = match (w.off, w.c) {
            (32, 0) => app("bvashr", &[&o.xs[from], &lit(32, 31)]),
            (0, 0) => o.xs[from].clone(),
            (off, 0) => app("bvashr", &[&o.xs[from], &lit(32, u64::from(off))]),
            (off, c) => {
                let up = crate::llvm_wide128_shift::next(&g.operand, &w.from)
                    .ok_or(format!("`%{}` is no word of `%{}`", w.from, g.operand))?;
                let up = place(&up, &g.operand)? as usize;
                let low = app("bvlshr", &[&o.xs[from], &lit(32, u64::from(off))]);
                let high = app("bvshl", &[&o.xs[up], &lit(32, u64::from(c))]);
                gives.push(not(&o.qs[up]));
                app("bvor", &[&low, &high])
            }
        };
        gives.push(eq(&r, &bits(j as u32, &want)));
    }
    Ok((app("=>", &[&not(&o.p), &and(&gives)]), o.inputs))
}

const STAGES: [u32; 7] = [64, 32, 16, 8, 4, 2, 1];

fn stage_lemma(
    g: &Group,
    op: &str,
    rule: &str,
    bv: &str,
    arith: bool,
    k: u32,
) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma: {rule} stage {k}\nclaim: stage {k} of the 7-stage barrel shifter shifts by {k} iff bit {k} of y is set"
    ));
    let (a, b) = (operand(&mut s), crate::lift_wide128_arith::second(&mut s));
    let mut env = HashMap::new();
    for j in 0..4 {
        let in_name = if k == 64 {
            format!("{}.w{j}", g.operand)
        } else {
            format!("{}.s{}.w{j}", g.value, k * 2)
        };
        env.insert(in_name, crate::llvm_bv::value(&a.xs[j], &a.qs[j], 32));
        env.insert(
            format!("{bv}.w{j}"),
            crate::llvm_bv::value(&b.xs[j], &b.qs[j], 32),
        );
    }
    let mut pre_terms = vec![not(&a.p), not(&b.p), app("bvult", &[&b.x, "(_ bv128 128)"])];
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    if arith && k == 32 {
        let sb = s.declare("sign_b", Sort::Bv(32));
        let sp = s.declare("sign_p", Sort::Bool);
        env.insert(
            format!("{}.sign", g.value),
            crate::llvm_bv::value(&sb, &sp, 32),
        );
        pre_terms.push(not(&sp));
        pre_terms.push(eq(&sb, &app("bvashr", &[&a.xs[3], &lit(32, 31)])));
        inputs.push(sb);
    }
    let ls = crate::llvm_wide128_shift::var_stage_lines(g, k);
    if ls.is_empty() {
        return Err(format!("empty stage {k} in variable-shift group"));
    }
    crate::lift_wide128_div_plan::eval(&mut s, &mut env, &ls)?;
    let bit = not(&eq(
        &app("bvand", &[&b.x, &format!("(_ bv{k} 128)")]),
        "(_ bv0 128)",
    ));
    let want = ite(&bit, &app(op, &[&a.x, &format!("(_ bv{k} 128)")]), &a.x);
    let mut gives = Vec::new();
    let mut out_w3 = String::new();
    if k == 1 {
        for (j, w) in by_place(&g.words, &g.value)?.into_iter().enumerate() {
            let got = env
                .get(&w.name)
                .ok_or_else(|| format!("`%{}` is not defined by stage 1", w.name))?;
            gives.push(not(&got.poison));
            gives.push(eq(&got.bits, &bits(j as u32, &want)));
        }
    } else {
        for j in 0..4u32 {
            let nm = format!("{}.s{k}.w{j}", g.value);
            let got = env
                .get(&nm)
                .ok_or_else(|| format!("`%{nm}` is not defined by stage {k}"))?;
            gives.push(not(&got.poison));
            gives.push(eq(&got.bits, &bits(j, &want)));
            if j == 3 {
                out_w3 = got.bits.clone();
            }
        }
    }
    if arith && k == 64 {
        let sg = env
            .get(&format!("{}.sign", g.value))
            .ok_or_else(|| "missing sign word after stage 64".to_string())?;
        gives.push(not(&sg.poison));
        gives.push(eq(&sg.bits, &app("bvashr", &[&out_w3, &lit(32, 31)])));
    }
    let claim = app("=>", &[&and(&pre_terms), &and(&gives)]);
    let premises = s.clone();
    s.assert_named("stage_differs", &not(&claim));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 {rule} stage {k}"),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    })
}

fn step_lemma(op: &str, rule: &str, k: u32) -> Certificate {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma: {rule} step {k}\nclaim: top-down shift decomposition at bit {k}"
    ));
    let v = s.declare("v", Sort::Bv(128));
    let y = s.declare("y", Sort::Bv(128));
    s.assert_named(
        "pre_bound",
        &app("bvult", &[&y, &format!("(_ bv{} 128)", 2 * k)]),
    );
    let bit = not(&eq(
        &app("bvand", &[&y, &format!("(_ bv{k} 128)")]),
        "(_ bv0 128)",
    ));
    let staged = ite(&bit, &app(op, &[&v, &format!("(_ bv{k} 128)")]), &v);
    let lhs = if k == 1 {
        staged
    } else {
        app(
            op,
            &[
                &staged,
                &app("bvand", &[&y, &format!("(_ bv{} 128)", k - 1)]),
            ],
        )
    };
    let claim = eq(&lhs, &app(op, &[&v, &y]));
    let premises = s.clone();
    s.assert_named("step_differs", &not(&claim));
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 {rule} step {k}"),
        query: two_checks(&premises, &s),
        inputs: vec![v, y],
        lemmas: Vec::new(),
        refine: None,
    }
}

pub(crate) fn var_cert(g: &Group) -> Result<Certificate, String> {
    let (op, rule, arith, bv) = match &g.op {
        Op::LshrVar(b) => ("bvlshr", "lshr_var", false, b.as_str()),
        Op::AshrVar(b) => ("bvashr", "ashr_var", true, b.as_str()),
        _ => return Err("not a variable-shift group".into()),
    };
    if g.operand == bv {
        return Err(format!("shift of `%{}` by itself", g.operand));
    }
    let ordered = by_place(&g.words, &g.value)?;
    for w in &ordered {
        if w.off >= 4 || w.c >= 4 {
            return Err(format!(
                "`%{}`: invalid lane {} or shift word {}",
                w.name, w.off, w.c
            ));
        }
    }
    let mut plan = Vec::with_capacity(14);
    for k in STAGES {
        plan.push(stage_lemma(g, op, rule, bv, arith, k)?);
    }
    for k in STAGES {
        plan.push(step_lemma(op, rule, k));
    }
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma: {rule}\nclaim: the 7-stage barrel shifter computes 128-bit {op} for y < 128"
    ));
    let (a, b) = (operand(&mut s), crate::lift_wide128_arith::second(&mut s));
    let mut env = HashMap::new();
    for j in 0..4 {
        env.insert(
            format!("{}.w{j}", g.operand),
            crate::llvm_bv::value(&a.xs[j], &a.qs[j], 32),
        );
        env.insert(
            format!("{bv}.w{j}"),
            crate::llvm_bv::value(&b.xs[j], &b.qs[j], 32),
        );
    }
    let ls = crate::llvm_wide128_shift::var_lines(g);
    if ls.is_empty() {
        return Err("empty variable-shift group".into());
    }
    crate::lift_wide128_div_plan::eval(&mut s, &mut env, &ls)?;
    let sign = if arith {
        Some(
            env.get(&format!("{}.sign", g.value))
                .ok_or_else(|| "missing sign word after stage 64".to_string())?
                .clone(),
        )
    } else {
        None
    };
    let pre = and(&[not(&a.p), not(&b.p), app("bvult", &[&b.x, "(_ bv128 128)"])]);
    let mut prev_s = a.x.clone();
    let mut prev_y = b.x.clone();
    let mut prev_p = a.p.clone();
    let mut prev_w3 = a.xs[3].clone();
    for k in STAGES {
        let mut out = Vec::with_capacity(4);
        for (j, w) in ordered.iter().enumerate() {
            let nm = if k == 1 {
                w.name.clone()
            } else {
                format!("{}.s{k}.w{j}", g.value)
            };
            let v = env
                .get(&nm)
                .ok_or_else(|| format!("`%{nm}` is not defined by stage {k}"))?;
            out.push(v.clone());
        }
        let cur_s = s.define(
            &format!("s{k}_"),
            Sort::Bv(128),
            &app(
                "concat",
                &[&out[3].bits, &out[2].bits, &out[1].bits, &out[0].bits],
            ),
        );
        let cur_p = or(&out.iter().map(|v| v.poison.clone()).collect::<Vec<_>>());
        let bit = not(&eq(
            &app("bvand", &[&b.x, &format!("(_ bv{k} 128)")]),
            "(_ bv0 128)",
        ));
        let staged = s.define(
            &format!("staged_{k}_"),
            Sort::Bv(128),
            &ite(
                &bit,
                &app(op, &[&prev_s, &format!("(_ bv{k} 128)")]),
                &prev_s,
            ),
        );
        let mut stage_pre = vec![
            not(&prev_p),
            not(&b.p),
            app("bvult", &[&b.x, "(_ bv128 128)"]),
        ];
        if let (Some(sg), 32) = (&sign, k) {
            stage_pre.push(not(&sg.poison));
            stage_pre.push(eq(&sg.bits, &app("bvashr", &[&prev_w3, &lit(32, 31)])));
        }
        let mut stage_gives = Vec::new();
        for (j, v) in out.iter().enumerate() {
            stage_gives.push(not(&v.poison));
            stage_gives.push(eq(&v.bits, &bits(j as u32, &staged)));
        }
        if let (Some(sg), 64) = (&sign, k) {
            stage_gives.push(not(&sg.poison));
            stage_gives.push(eq(&sg.bits, &app("bvashr", &[&out[3].bits, &lit(32, 31)])));
        }
        s.assert_named(
            &format!("plan_stage_{k}"),
            &app("=>", &[&and(&stage_pre), &and(&stage_gives)]),
        );
        let cur_y = app("bvand", &[&b.x, &format!("(_ bv{} 128)", k - 1)]);
        let step_bit = not(&eq(
            &app("bvand", &[&prev_y, &format!("(_ bv{k} 128)")]),
            "(_ bv0 128)",
        ));
        let step_staged = ite(
            &step_bit,
            &app(op, &[&prev_s, &format!("(_ bv{k} 128)")]),
            &prev_s,
        );
        let step_lhs = if k == 1 {
            step_staged
        } else {
            app(
                op,
                &[
                    &step_staged,
                    &app("bvand", &[&prev_y, &format!("(_ bv{} 128)", k - 1)]),
                ],
            )
        };
        let step_eq = eq(&step_lhs, &app(op, &[&prev_s, &prev_y]));
        s.assert_named(
            &format!("plan_step_{k}"),
            &app(
                "=>",
                &[
                    &app("bvult", &[&prev_y, &format!("(_ bv{} 128)", 2 * k)]),
                    &step_eq,
                ],
            ),
        );
        prev_s = cur_s;
        prev_y = cur_y;
        prev_p = cur_p;
        prev_w3 = out[3].bits.clone();
    }
    let mut gives = Vec::new();
    let want = app(op, &[&a.x, &b.x]);
    for (j, w) in ordered.iter().enumerate() {
        let got = env
            .get(&w.name)
            .ok_or_else(|| format!("`%{}` is not defined by {rule}", w.name))?;
        gives.push(not(&got.poison));
        gives.push(eq(&got.bits, &bits(j as u32, &want)));
    }
    let claim = app("=>", &[&pre, &and(&gives)]);
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));
    let mut inputs = a.inputs;
    inputs.extend(b.inputs);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-wide128 {rule}"),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: plan,
        refine: None,
    })
}
