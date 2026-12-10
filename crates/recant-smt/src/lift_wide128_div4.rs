//! The `lift-wide128` lemma for general four-word restoring `sdiv i128 %n, %d`
//! (`Op::SdivGen`, #1730): composes the general plan lemmas
//! (`crate::lift_wide128_div4_plan`) with four 32-stage per-group chunk chains
//! (`word 3` down to `word 0`), `signs`, and `compose`.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_wide128::{Operand, bits, by_place, operand, place};
use crate::lift_wide128_arith::second;
use crate::lift_wide128_div_plan::eval;
use crate::lift_wide128_div4_plan::{
    cat4, cert, decl_prod, general_lemmas, inv, prod, signed, step_concat, template, unique_claim,
    z258,
};
use crate::llvm_bv::{self, V};
use crate::llvm_wide128::{Group, Op};
use crate::llvm_wide128_div::{epilogue_gen, lines_gen, preamble_gen, stage_lines_gen};
use crate::smtlib::{Script, Sort, and, app, eq, extract, ite, lit, not};
use std::collections::HashMap;

/// Validate `Op::SdivGen` group structure and word fields.
fn check_group(g: &Group) -> Result<&str, String> {
    let Op::SdivGen(dv) = &g.op else {
        return Err("not an `sdiv4` group".into());
    };
    for w in by_place(&g.words, &g.value)? {
        let _ = place(&w.from, &g.operand)?;
        if w.off >= 4 {
            return Err(format!(
                "`%{}`: quotient word {} out of range",
                w.name, w.off
            ));
        }
        if w.c >= 4 {
            return Err(format!("`%{}`: divisor word {} out of range", w.name, w.c));
        }
    }
    Ok(dv)
}

/// Terms of a group's sign/preamble/chunk/epilogue decomposition.
struct Face {
    x: String,
    y: String,
    u: [String; 4],
    b: String,
    g: [String; 4],
    r: [String; 5],
    w: [String; 4],
}

/// The `signs` claim: `U = |x|`, `B = |y|`, `R0 = 0`, `W = sign(x, y, G)`.
fn signs_claim(f: &Face) -> String {
    let u128 = cat4(&f.u);
    let g128 = cat4(&f.g);
    let w128 = cat4(&f.w);
    let u_want = ite(
        &app("bvslt", &[&f.x, &lit(128, 0)]),
        &app("bvneg", &[&f.x]),
        &f.x,
    );
    let b_want = ite(
        &app("bvslt", &[&f.y, &lit(128, 0)]),
        &app("bvneg", &[&f.y]),
        &f.y,
    );
    let w_want = signed(&f.x, &f.y, 128, &g128);
    and(&[
        eq(&u128, &u_want),
        eq(&f.b, &b_want),
        eq(&f.r[0], &lit(128, 0)),
        eq(&w128, &w_want),
    ])
}

/// The 4 chunk implications (`word 3` down to `word 0`) over `Face`.
fn chunk_claims(f: &Face) -> [String; 4] {
    let (mut v_cur, mut q_cur) = (lit(258, 0), lit(258, 0));
    let mut out: [String; 4] = Default::default();
    for m in 0..4usize {
        let j = 3 - m;
        let v_next = app("concat", &[&extract(225, 0, &v_cur), &f.u[j]]);
        let q_next = app("concat", &[&extract(225, 0, &q_cur), &f.g[j]]);
        out[m] = app(
            "=>",
            &[
                &inv(&f.b, (&v_cur, &q_cur, &f.r[m])),
                &inv(&f.b, (&v_next, &q_next, &f.r[m + 1])),
            ],
        );
        v_cur = v_next;
        q_cur = q_next;
    }
    out
}

/// Compose premises and final claim over `Face`.
fn compose_parts(s: &mut Script, f: &Face) -> (Vec<String>, String) {
    let u128 = cat4(&f.u);
    let g128 = cat4(&f.g);
    let q_read = s.declare("div_q", Sort::Bv(128));
    let r_read = s.declare("div_r", Sort::Bv(128));
    let zb = z258(&f.b, 128);
    let mut parts = vec![
        not(&eq(&f.y, &lit(128, 0))),
        eq(&prod(&lit(258, 0), &zb), &lit(258, 0)),
        signs_claim(f),
    ];
    parts.extend(chunk_claims(f));
    parts.push(and(&[
        eq(
            &z258(&u128, 128),
            &app(
                "bvadd",
                &[&prod(&z258(&q_read, 128), &zb), &z258(&r_read, 128)],
            ),
        ),
        app("bvult", &[&r_read, &f.b]),
    ]));
    parts.push(unique_claim(&f.b, (&g128, &f.r[4]), (&q_read, &r_read)));
    let want = signed(&f.x, &f.y, 128, &q_read);
    let gives: Vec<String> = (0..4)
        .map(|j| eq(&f.w[j], &bits(j as u32, &want)))
        .collect();
    (parts, and(&gives))
}

/// `compose` lemma over fresh symbolic words (no lines of `g`).
fn compose_lemma() -> Certificate {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma (sdiv4 plan): compose\nclaim: signs, zero258, 4 chunk chains, reading and unique258 give the sdiv words");
    decl_prod(&mut s);
    let mut decl = |n: &str, w: u32| s.declare(n, Sort::Bv(w));
    let (x, y, b) = (decl("x", 128), decl("y", 128), decl("b", 128));
    let u = [
        decl("u0", 32),
        decl("u1", 32),
        decl("u2", 32),
        decl("u3", 32),
    ];
    let g = [
        decl("g0", 32),
        decl("g1", 32),
        decl("g2", 32),
        decl("g3", 32),
    ];
    let r = [
        decl("r0", 128),
        decl("r32", 128),
        decl("r64", 128),
        decl("r96", 128),
        decl("r128", 128),
    ];
    let w = [
        decl("w0", 32),
        decl("w1", 32),
        decl("w2", 32),
        decl("w3", 32),
    ];
    let mut inputs = vec![x.clone(), y.clone(), b.clone()];
    inputs.extend(u.iter().cloned());
    inputs.extend(g.iter().cloned());
    inputs.extend(r.iter().cloned());
    inputs.extend(w.iter().cloned());
    let f = Face {
        x,
        y,
        u,
        b,
        g,
        r,
        w,
    };
    let (parts, claim) = compose_parts(&mut s, &f);
    for (k, p) in parts.iter().enumerate() {
        s.assert_named(&format!("plan_part_{k}"), p);
    }
    cert("compose", s, inputs, &claim, Vec::new())
}

/// Per-group `signs` lemma (exact `QF_BV`): evaluates `preamble_gen(g)` and
/// `epilogue_gen(g)` on `g`'s own lines.
fn signs_lemma(g: &Group) -> Result<Certificate, String> {
    let dv = check_group(g)?;
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma (sdiv4 plan): signs\nclaim: preamble computes |n|, |d|, r0=0 and epilogue applies n^d sign");
    let (n, y) = (operand(&mut s), second(&mut s));
    s.assert_named("pre_not_poison", &and(&[not(&n.p), not(&y.p)]));
    let q_in = [
        s.declare("gq0", Sort::Bv(32)),
        s.declare("gq1", Sort::Bv(32)),
        s.declare("gq2", Sort::Bv(32)),
        s.declare("gq3", Sort::Bv(32)),
    ];
    let mut env = HashMap::new();
    for k in 0..4 {
        env.insert(
            format!("{}.w{k}", g.operand),
            llvm_bv::value(&n.xs[k], &n.qs[k], 32),
        );
        env.insert(format!("{dv}.w{k}"), llvm_bv::value(&y.xs[k], &y.qs[k], 32));
    }
    eval(&mut s, &mut env, &preamble_gen(g))?;
    let v = &g.value;
    for j in 0..4u32 {
        env.insert(
            format!("{v}.q{}", 127 - 32 * j),
            llvm_bv::value(&q_in[j as usize], "false", 32),
        );
    }
    eval(&mut s, &mut env, &epilogue_gen(g))?;
    let get = |name: &str| -> Result<String, String> {
        env.get(&format!("{v}.{name}"))
            .map(|x| x.bits.clone())
            .ok_or_else(|| format!("sdiv4 signs gives no `{name}`"))
    };
    let u = [get("u0")?, get("u1")?, get("u2")?, get("u3")?];
    let b = cat4(&[get("b0")?, get("b1")?, get("b2")?, get("b3")?]);
    let r0 = cat4(&[get("r0.0")?, get("r0.1")?, get("r0.2")?, get("r0.3")?]);
    let w = [get("w0")?, get("w1")?, get("w2")?, get("w3")?];
    let f = Face {
        x: n.x.clone(),
        y: y.x.clone(),
        u,
        b,
        g: q_in.clone(),
        r: [
            r0,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        w,
    };
    let claim = signs_claim(&f);
    let mut inputs = n.inputs;
    inputs.extend(y.inputs);
    inputs.extend(q_in);
    Ok(cert("signs", s, inputs, &claim, Vec::new()))
}

/// Per-group 32-stage chunk chain for word `j` (`3` down to `0`).
fn word_lemma(g: &Group, j: u32) -> Result<Certificate, String> {
    let _ = check_group(g)?;
    let v = &g.value;
    let base = 32 * (3 - j);
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-wide128 lemma (sdiv4 plan): word {j}\nclaim: stages {base}..{} preserve the 258-bit division invariant",
        base + 32
    ));
    decl_prod(&mut s);
    let mut decl = |n: &str, w: u32| s.declare(n, Sort::Bv(w));
    let r_in = [
        decl("ri0", 32),
        decl("ri1", 32),
        decl("ri2", 32),
        decl("ri3", 32),
    ];
    let b_in = [
        decl("bi0", 32),
        decl("bi1", 32),
        decl("bi2", 32),
        decl("bi3", 32),
    ];
    let u_in = decl("ui", 32);
    let v_in = decl("vi", 258);
    let q_in = decl("qi", 258);
    let mut env = HashMap::new();
    for i in 0..4 {
        env.insert(
            format!("{v}.r{base}.{i}"),
            llvm_bv::value(&r_in[i], "false", 32),
        );
        env.insert(format!("{v}.b{i}"), llvm_bv::value(&b_in[i], "false", 32));
    }
    env.insert(format!("{v}.u{j}"), llvm_bv::value(&u_in, "false", 32));
    for k in base..base + 32 {
        eval(&mut s, &mut env, &stage_lines_gen(g, k))?;
    }
    let get = |name: &str| -> Result<String, String> {
        env.get(&format!("{v}.{name}"))
            .map(|x| x.bits.clone())
            .ok_or_else(|| format!("sdiv4 word {j} gives no `{name}`"))
    };
    let d128 = cat4(&b_in);
    let brefs = [
        b_in[0].as_str(),
        b_in[1].as_str(),
        b_in[2].as_str(),
        b_in[3].as_str(),
    ];
    let mut v_bits: Vec<String> = Vec::with_capacity(32);
    let mut q_bits: Vec<String> = Vec::with_capacity(32);
    let make_acc = |base_term: &str, bs: &[String]| -> String {
        if bs.is_empty() {
            base_term.to_string()
        } else {
            let head = extract(257 - bs.len() as u32, 0, base_term);
            let mut args: Vec<&str> = Vec::with_capacity(bs.len() + 1);
            args.push(&head);
            args.extend(bs.iter().map(String::as_str));
            app("concat", &args)
        }
    };
    for k in base..base + 32 {
        let rk = [
            get(&format!("r{k}.0"))?,
            get(&format!("r{k}.1"))?,
            get(&format!("r{k}.2"))?,
            get(&format!("r{k}.3"))?,
        ];
        let ek = if (127 - k) % 32 == 31 {
            get(&format!("u{j}"))?
        } else {
            get(&format!("e{k}"))?
        };
        let rrefs = [
            rk[0].as_str(),
            rk[1].as_str(),
            rk[2].as_str(),
            rk[3].as_str(),
        ];
        let (ct, r_t) = template(&mut s, &rrefs, &ek, &brefs)?;
        let bit_k = extract(31, 31, &ek);
        let mk_bit = extract(31, 31, &get(&format!("m{k}"))?);
        let vc = make_acc(&v_in, &v_bits);
        let qc = make_acc(&q_in, &q_bits);
        v_bits.push(bit_k.clone());
        q_bits.push(mk_bit);
        let vn = make_acc(&v_in, &v_bits);
        let qn = make_acc(&q_in, &q_bits);
        s.assert_named(
            &format!("plan_stage_{k}"),
            &step_concat(
                &d128,
                (&vc, &qc, &cat4(&rk)),
                (&vn, &qn, &cat4(&r_t)),
                (&bit_k, &ct),
            ),
        );
    }
    let end = base + 32;
    let r_end = cat4(&[
        get(&format!("r{end}.0"))?,
        get(&format!("r{end}.1"))?,
        get(&format!("r{end}.2"))?,
        get(&format!("r{end}.3"))?,
    ]);
    let q_word = get(&format!("q{}", base + 31))?;
    let v_end = app("concat", &[&extract(225, 0, &v_in), &u_in]);
    let q_end = app("concat", &[&extract(225, 0, &q_in), &q_word]);
    let claim = app(
        "=>",
        &[
            &inv(&d128, (&v_in, &q_in, &cat4(&r_in))),
            &inv(&d128, (&v_end, &q_end, &r_end)),
        ],
    );
    let mut inputs = Vec::with_capacity(11);
    inputs.extend(r_in);
    inputs.extend(b_in);
    inputs.extend([u_in, v_in, q_in]);
    Ok(cert(&format!("word {j}"), s, inputs, &claim, Vec::new()))
}

/// Evaluate all lines of `g` into `s` and extract `Face`.
fn setup(s: &mut Script, g: &Group) -> Result<(Operand, Operand, Face), String> {
    let dv = check_group(g)?;
    let (n, y) = (operand(s), second(s));
    s.assert_named("pre_not_poison", &and(&[not(&n.p), not(&y.p)]));
    s.assert_named("pre_divisor_nonzero", &not(&eq(&y.x, &lit(128, 0))));
    let mut env: HashMap<String, V> = HashMap::new();
    for k in 0..4 {
        env.insert(
            format!("{}.w{k}", g.operand),
            llvm_bv::value(&n.xs[k], &n.qs[k], 32),
        );
        env.insert(format!("{dv}.w{k}"), llvm_bv::value(&y.xs[k], &y.qs[k], 32));
    }
    eval(s, &mut env, &lines_gen(g))?;
    let v = &g.value;
    let get = |name: &str| -> Result<String, String> {
        env.get(&format!("{v}.{name}"))
            .map(|x| x.bits.clone())
            .ok_or_else(|| format!("sdiv4 gives no `{name}`"))
    };
    let rem = |k: u32| -> Result<String, String> {
        Ok(cat4(&[
            get(&format!("r{k}.0"))?,
            get(&format!("r{k}.1"))?,
            get(&format!("r{k}.2"))?,
            get(&format!("r{k}.3"))?,
        ]))
    };
    let face = Face {
        x: n.x.clone(),
        y: y.x.clone(),
        u: [get("u0")?, get("u1")?, get("u2")?, get("u3")?],
        b: cat4(&[get("b0")?, get("b1")?, get("b2")?, get("b3")?]),
        g: [get("q127")?, get("q95")?, get("q63")?, get("q31")?],
        r: [rem(0)?, rem(32)?, rem(64)?, rem(96)?, rem(128)?],
        w: [get("w0")?, get("w1")?, get("w2")?, get("w3")?],
    };
    Ok((n, y, face))
}

/// Top-level `lift-wide128 sdiv4` certificate of [`Op::SdivGen`] group `g`.
pub(crate) fn lemma(g: &Group) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment("recant-smt lift-wide128 lemma: sdiv4\nclaim: the 4-word restoring division computes 128-bit sdiv");
    decl_prod(&mut s);
    let (n, y, face) = setup(&mut s, g)?;
    let (parts, claim) = compose_parts(&mut s, &face);
    let all = s.declare("plan_parts", Sort::Bool);
    s.assert_named("plan_parts_are", &eq(&all, &and(&parts)));
    s.assert_named("plan_parts_hold", &all);
    s.assert_named("plan_compose", &app("=>", &[&all, &claim]));
    let premises = s.clone();
    s.assert_named("group_differs", &not(&claim));
    let mut plan = general_lemmas()?;
    plan.push(compose_lemma());
    for j in (0..4).rev() {
        plan.push(word_lemma(g, j)?);
    }
    plan.push(signs_lemma(g)?);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-wide128 sdiv4".into(),
        query: two_checks(&premises, &s),
        inputs: n.inputs.iter().chain(&y.inputs).cloned().collect(),
        lemmas: plan,
        refine: None,
    })
}
