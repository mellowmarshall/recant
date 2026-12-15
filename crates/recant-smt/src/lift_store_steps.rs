//! Per-store inductive lemmas for loop-free lifted functions with narrow
//! read-modify-writes (#482): `arrays::huffman::count_lengths` and its peers.
//!
//! Without a history word, `k` narrow read-modify-writes chain `2 * k`
//! exchanges on the shadow array in the forward half and `2 * k` in the
//! uncompute half. In one whole-run `QF_ABV` query, Z3 inlines every
//! `(define-fun m .. (store ..))` and Ackermannizes all `4 * k` aliasing
//! stores at once.
//!
//! **The inductive cut.** Define `J(r, m)` as [`crate::sim_lift_mem::Data::related`]`(r, m)`
//! with `m.poison = DEFINED`. [`crate::sim_lift_mem::Data::top`] (free shadow
//! words `s_i < 2^w`, no word poison) parameterizes `J` with no approximation.
//!
//! - **Lemma `fill`** proves the prefix before the first run-time exchange
//!   does not stop and leaves `(r_0, initial)` in `J`.
//! - **Lemma `store k`** starts from `Data::top` and proves LLVM's `k`-th
//!   store slice against R-MIR's `k`-th forward bracket (`not oob`, `not
//!   panic`, no stop, `(r', m')` in `J`, carrier `0`).
//! - **Lemma `unstore k`** (for [`Claim::Lift`]) starts from any memory `m_in`,
//!   runs forward bracket `k` then its mirror bracket `K - 1 - k`, and proves
//!   no stop, carrier `0`, and `m_out = m_in`.
//! - **The end query** runs `fill` to `r_0`, skips proved brackets, runs the
//!   copies from `Data::top`, and (for [`Claim::Lift`]) `unfill`s `r_0` to
//!   `DATA`; [`Refine::Steps`] falls back to the whole-run query otherwise.

use crate::cert::{Certificate, Claim, each_check, two_checks};
use crate::cert_lift::Io;
use crate::lift_pieces::Refine;
use crate::lift_split;
use crate::lift_store_plan::{Plan, Runner, make_data, start_words, walk_end, walk_step};
use crate::llvm_ir::Func;
use crate::llvm_mem::DATA;
use crate::llvm_store::DEFINED;
use crate::llvm_walk;
use crate::machine::{self, Mem};
use crate::sim_invert::{Mirror, mirrored};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, or, zext};
use recant_lift::{Contract, Lifted};
use recant_mir::wf::Checked;

pub(crate) type Whole<'a> = (&'a Script, &'a Script, &'a [String], &'a [String]);

fn fallback(
    claim: Claim,
    name: &str,
    (w_pre, w_s, w_goals, w_in): Whole,
    tag: &str,
) -> Certificate {
    let mut s = w_s.clone();
    s.assert_named(tag, &not(&and(w_goals)));
    Certificate {
        lemmas: Vec::new(),
        claim,
        name: name.to_string(),
        query: two_checks(w_pre, &s),
        inputs: w_in.to_vec(),
        refine: None,
    }
}

pub(crate) fn cert(f: &Func, c: &Checked, io: &Io, name: &str, w: Whole) -> Option<Certificate> {
    let plan = Plan::of(f, c, io)?;
    let fb = fallback(Claim::Lift, name, w, "lift_differs");
    let mut lemmas = vec![fill_lemma(f, c, &plan, Claim::Lift, name)?];
    for k in 0..plan.stores.len() {
        lemmas.push(step_lemma(f, c, &plan, k, Claim::Lift, name)?);
        lemmas.push(unstore_lemma(f, c, &plan, k, name)?);
    }
    let (query, inputs) = lift_end(f, c, io, &plan, w.1)?;
    Some(Certificate {
        lemmas,
        claim: Claim::Lift,
        name: name.to_string(),
        query,
        inputs,
        refine: Some(Box::new(Refine::Steps(fb))),
    })
}

pub(crate) fn sim(f: &Func, l: &Lifted, name: &str, w: Whole) -> Option<Certificate> {
    if !l.headers.is_empty() || l.contract != Contract::Copy {
        return None;
    }
    let checked = l.checked().ok()?;
    let plan = Plan::of(f, &checked, &Io::of(l))?;
    let fb = fallback(Claim::LiftSim, name, w, "sim_differs");
    let mut lemmas = vec![fill_lemma(f, &checked, &plan, Claim::LiftSim, name)?];
    for k in 0..plan.stores.len() {
        lemmas.push(step_lemma(f, &checked, &plan, k, Claim::LiftSim, name)?);
    }
    let (query, inputs) = sim_end(f, l, &checked, &plan, w.1)?;
    Some(Certificate {
        lemmas,
        claim: Claim::LiftSim,
        name: name.to_string(),
        query,
        inputs,
        refine: Some(Box::new(Refine::Steps(fb))),
    })
}

fn assert_all(s: &mut Script, pre: &[(String, String)], tag: &str, assumed: &[String]) {
    for (n, t) in pre {
        s.assert_named(n, t);
    }
    for (idx, a) in assumed.iter().enumerate() {
        s.assert_named(&format!("{tag}{idx}"), a);
    }
}

fn fill_lemma(f: &Func, c: &Checked, plan: &Plan, claim: Claim, name: &str) -> Option<Certificate> {
    let mut s = Script::new();
    s.comment(&format!("recant-smt lift store lemma: {name} (fill)"));
    let data = make_data(&mut s, f)?;
    let (p_env, mut pre, params) = llvm_walk::params(&mut s, f, "p").ok()?;
    let m0 = data.begin(f, &p_env).ok()??;
    pre.extend(walk_end(&mut s, f, plan, p_env, Some(m0.clone()))?.pre);
    pre.extend(data.pre.clone());
    assert_all(&mut s, &pre, "", &[]);
    let start = start_words(f, &params, c.module().vars.len());
    let mut run = Runner::new(c, &start, data.mem.clone())?;
    let (stops, _) = machine::first(&run.range(&mut s, 0, plan.fwd[0].lo)?);
    if !run.side.parks.is_empty() {
        return None;
    }
    let r0 = &run.side.mem.as_ref()?.array;
    let goal = and(&[
        not(&stops),
        data.related(Some(r0), Some(&m0))?,
        eq(m0.poison.as_deref()?, DEFINED),
    ]);
    let premises = s.clone();
    s.assert_named("fill_step_fails", &not(&goal));
    Some(Certificate {
        lemmas: Vec::new(),
        claim,
        name: format!("{name} (store fill)"),
        query: two_checks(&premises, &s),
        inputs: params,
        refine: None,
    })
}

fn step_lemma(
    f: &Func,
    c: &Checked,
    plan: &Plan,
    k: usize,
    claim: Claim,
    name: &str,
) -> Option<Certificate> {
    let mut s = Script::new();
    s.comment(&format!("recant-smt lift store lemma: {name} (store {k})"));
    let data = make_data(&mut s, f)?;
    let (p_env, mut pre, mut inputs) = llvm_walk::params(&mut s, f, "p").ok()?;
    let (r_free, m_free, assumed) = data.top(&mut s, "s_", &mut inputs);
    let m_free = m_free?;
    pre.extend(walk_end(&mut s, f, plan, p_env.clone(), Some(m_free.clone()))?.pre);
    let step_walk = walk_step(&mut s, f, plan, k, p_env, m_free)?;
    let m_next = step_walk.arrivals.first()?.mem.as_ref()?;
    pre.extend(data.pre.clone());
    assert_all(&mut s, &pre, "pre_shadow_", &assumed);
    let start = start_words(f, &inputs[..f.params.len()], c.module().vars.len());
    let mut run = Runner::new(c, &start, data.mem.clone())?;
    run.range(&mut s, 0, plan.fwd[0].lo)?;
    run.skip_brackets(&mut s, plan.fwd[0].lo, plan.fwd[k].lo, &plan.fwd[..k])?;
    let fbr = plan.fwd[k];
    run.check_zero(fbr.src)?;
    run.side.mem = Some(r_free);
    let (fwd_stops, _) = machine::first(&run.range(&mut s, fbr.lo, fbr.hi + 1)?);
    let r_next = run.side.mem.as_ref()?.array.clone();
    let goals = [
        not(&or(&step_walk.oob)),
        not(&or(&step_walk.panics)),
        not(&fwd_stops),
        eq(run.env.get(&fbr.dst)?, &lit(32, 0)),
        eq(&run.side.park(fbr.dst), &machine::live()),
        data.related(Some(&r_next), Some(m_next))?,
        eq(m_next.poison.as_deref()?, DEFINED),
    ];
    let premises = s.clone();
    s.assert_named("store_step_fails", &not(&and(&goals)));
    Some(Certificate {
        lemmas: Vec::new(),
        claim,
        name: format!("{name} (store {k})"),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

fn unstore_lemma(f: &Func, c: &Checked, plan: &Plan, k: usize, name: &str) -> Option<Certificate> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift store lemma: {name} (unstore {k})"
    ));
    let data = make_data(&mut s, f)?;
    let (p_env, mut pre, params) = llvm_walk::params(&mut s, f, "p").ok()?;
    let m0 = data.begin(f, &p_env).ok()??;
    pre.extend(walk_end(&mut s, f, plan, p_env, Some(m0))?.pre);
    pre.extend(data.pre.clone());
    assert_all(&mut s, &pre, "", &[]);
    let m_in = s.declare("m_in", Sort::Mem);
    let start = start_words(f, &params, c.module().vars.len());
    let mut run = Runner::new(c, &start, data.mem.clone())?;
    run.range(&mut s, 0, plan.fwd[0].lo)?;
    run.skip_brackets(&mut s, plan.fwd[0].lo, plan.fwd[k].lo, &plan.fwd[..k])?;
    let fbr = plan.fwd[k];
    run.check_zero(fbr.src)?;
    run.side.mem = Some(Mem {
        array: m_in.clone(),
        size: data.mem.size.clone(),
    });
    run.range(&mut s, fbr.lo, fbr.hi + 1)?;
    let r_mid = run.side.mem.as_ref()?.array.clone();
    run.env.insert(fbr.dst, lit(32, 0));
    run.side.put([fbr.dst], &[machine::live()]);
    run.skip_brackets(&mut s, fbr.hi + 1, plan.copies_start, &plan.fwd[k + 1..])?;
    run.skip_copies(plan.copies_start, plan.copies_end)?;
    let j = plan.stores.len() - 1 - k;
    run.skip_brackets(&mut s, plan.copies_end, plan.bwd[j].lo, &plan.bwd[..j])?;
    let bbr = plan.bwd[j];
    run.check_zero(bbr.src)?;
    run.side.mem = Some(Mem {
        array: r_mid,
        size: data.mem.size.clone(),
    });
    let (bwd_stops, _) = machine::first(&run.range(&mut s, bbr.lo, bbr.hi + 1)?);
    let goals = [
        not(&bwd_stops),
        eq(run.env.get(&bbr.dst)?, &lit(32, 0)),
        eq(&run.side.park(bbr.dst), &machine::live()),
        eq(&run.side.mem.as_ref()?.array, &m_in),
    ];
    let premises = s.clone();
    s.assert_named("unstore_step_fails", &not(&and(&goals)));
    Some(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Lift,
        name: format!("{name} (unstore {k})"),
        query: two_checks(&premises, &s),
        inputs: params,
        refine: None,
    })
}

fn copy_header(dst: &mut Script, src: &Script) {
    for line in src.text().lines() {
        if let Some(c) = line.strip_prefix("; ") {
            dst.comment(c);
        } else if line.starts_with("(declare-const") {
            break;
        }
    }
}

fn lift_end(
    f: &Func,
    c: &Checked,
    io: &Io,
    plan: &Plan,
    whole_s: &Script,
) -> Option<(String, Vec<String>)> {
    let mut s = Script::new();
    copy_header(&mut s, whole_s);
    let data = make_data(&mut s, f)?;
    let (p_env, mut pre, params) = llvm_walk::params(&mut s, f, "p").ok()?;
    let mut top_in = Vec::new();
    let (r_end, m_end, assumed) = data.top(&mut s, "end_", &mut top_in);
    let end_walk = walk_end(&mut s, f, plan, p_env, m_end)?;
    let (_, rets, _) = end_walk.rets.first()?;
    let start = start_words(f, &params, c.module().vars.len());
    let mut run = Runner::new(c, &start, data.mem.clone())?;
    let mut events = run.range(&mut s, 0, plan.fwd[0].lo)?;
    let r0 = run.side.mem.clone()?;
    events.extend(run.skip_brackets(&mut s, plan.fwd[0].lo, plan.copies_start, &plan.fwd)?);
    run.side.mem = Some(r_end.clone());
    events.extend(run.range(&mut s, plan.copies_start, plan.copies_end)?);
    let r_copied = run.side.mem.as_ref()?.array.clone();
    let bwd_end = plan.bwd[plan.bwd.len() - 1].hi + 1;
    events.extend(run.skip_brackets(&mut s, plan.copies_end, bwd_end, &plan.bwd)?);
    run.side.mem = Some(r0);
    events.extend(run.range(&mut s, bwd_end, run.body.len())?);
    let r_final = run.side.mem.as_ref()?.array.clone();
    let tail_vals = c.module().main.blocks[0].tail.values();
    let store: Vec<String> = tail_vals
        .iter()
        .map(|v| run.env.get(&v).cloned())
        .collect::<Option<_>>()?;
    pre.extend(end_walk.pre);
    pre.extend(data.pre.clone());
    assert_all(&mut s, &pre, "pre_end_shadow_", &assumed);
    let premises = s.clone();
    let (stops, _) = machine::first(&events);
    let mut goal = vec![
        not(&stops),
        not(&or(&end_walk.beyond)),
        not(&or(&end_walk.panics)),
        not(&or(&end_walk.oob)),
        and(&[eq(&r_copied, &r_end.array), eq(&r_final, DATA)]),
    ];
    for (j, o) in io.outputs.iter().enumerate() {
        let word = eq(&store[*o], &zext(32 - f.rets[j], &rets[j].bits));
        goal.push(app("=>", &[&not(&rets[j].poison), &word]));
    }
    for (i, w) in store
        .iter()
        .enumerate()
        .filter(|(i, _)| !io.outputs.contains(i))
    {
        goal.push(eq(w, &start[i]));
    }
    Some((each_check(&premises, &s, &goal), params))
}

fn sim_end(
    f: &Func,
    l: &Lifted,
    c: &Checked,
    plan: &Plan,
    whole_s: &Script,
) -> Option<(String, Vec<String>)> {
    let mut s = Script::new();
    copy_header(&mut s, whole_s);
    let data = make_data(&mut s, f)?;
    let (p_env, mut pre, mut inputs) = llvm_walk::params(&mut s, f, "c_p").ok()?;
    let (r_end, m_end, assumed) = data.top(&mut s, "end_", &mut inputs);
    let end_walk = walk_end(&mut s, f, plan, p_env, m_end)?;
    let (_, rets, _) = end_walk.rets.first()?;
    let start = start_words(f, &inputs[..f.params.len()], c.module().vars.len());
    let mut run = Runner::new(c, &start, data.mem.clone())?;
    let mut events = run.range(&mut s, 0, plan.fwd[0].lo)?;
    events.extend(run.skip_brackets(&mut s, plan.fwd[0].lo, plan.copies_start, &plan.fwd)?);
    run.side.mem = Some(r_end.clone());
    events.extend(run.range(&mut s, plan.copies_start, plan.copies_end)?);
    let r_copied = run.side.mem.as_ref()?.array.clone();
    let comp_vals = plan.halves.compute.blocks[0].tail.values();
    let ws: Vec<String> = comp_vals
        .iter()
        .map(|v| run.env.get(&v).cloned())
        .collect::<Option<_>>()?;
    let (stops, _) = machine::first(&events);
    let assumed_term = and(&assumed);
    let mut seg_claims = vec![
        not(&stops),
        not(&or(&end_walk.oob)),
        not(&or(&end_walk.panics)),
        eq(&r_copied, &r_end.array),
    ];
    for (o, v) in l.outputs.iter().zip(rets) {
        seg_claims.push(or(&[
            v.poison.clone(),
            eq(&ws[*o], &zext(32 - v.w, &v.bits)),
        ]));
    }
    let mut claims: Vec<String> = seg_claims
        .into_iter()
        .map(|cl| app("=>", &[&assumed_term, &cl]))
        .collect();
    let mut runs = vec![assumed_term];
    let cut = lift_split::pieces(&plan.halves);
    if let Some(inverse) = &plan.halves.uncompute {
        let (forward, inverse, labels) = match &cut {
            Some((fc, fu, ls)) => (fc, fu, ls.clone()),
            None => (&plan.halves.undone, inverse, plan.halves.labels.clone()),
        };
        let mirror = Mirror {
            forward,
            inverse,
            labels,
            machine: true,
        };
        let m = mirrored(&mut s, &mirror, "m").ok()?;
        runs.extend(m.runs);
        claims.extend(m.claims);
        inputs.extend(m.inputs);
    }
    pre.extend(end_walk.pre);
    pre.extend(data.pre);
    if !f.slices.is_empty() {
        pre.sort_by_key(|(n, _)| !n.contains("slice_"));
    }
    assert_all(&mut s, &pre, "", &[]);
    let mut premises = s.clone();
    premises.assert_named("every_segment_can_run", &and(&runs));
    Some((each_check(&premises, &s, &claims), inputs))
}
