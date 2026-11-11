//! Whole-run multi-loop pass-sum certificates (#470): prove each bit-length
//! step fact [`Step`] of [`Whole::steps`] across its one unrolled loop,
//! then prove from the steps that every path to `ret` takes at most
//! [`Whole::n`] passes in all across [`Whole::blocks`].

use super::{block, never_entered, prune_unreachable, returns};
use crate::cert::Certificate;
use crate::lift_marks;
use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Param, Phi, Range, Term};
use crate::llvm_summary;
use crate::llvm_unroll;
use recant_lift::Lifted;
use recant_lift::trips::{Step, Whole};
use std::collections::{BTreeMap, HashMap, HashSet};

const PASS_HI: u64 = 1 << 32;
type PassMap = HashMap<String, Arg>;

fn empty_blk(label: String, term: Term) -> Blk {
    let (phis, insts) = (Vec::new(), Vec::new());
    Blk {
        label,
        phis,
        insts,
        term,
    }
}

fn bin_kind(op: &str, a: Arg, b: Arg) -> Kind {
    let (op, flags) = (op.into(), Vec::new());
    Kind::Bin { op, flags, a, b }
}

fn icmp_kind(pred: &str, w: u32, a: Arg, b: Arg) -> Kind {
    let (pred, samesign) = (pred.into(), false);
    Kind::Icmp {
        pred,
        samesign,
        w,
        a,
        b,
    }
}

fn named(name: String, width: u32, kind: Kind) -> Ins {
    let name = Some(name);
    Ins { name, width, kind }
}

fn assume_ins(a: Arg) -> Ins {
    let (name, width, kind) = (None, 0, Kind::Assume(a));
    Ins { name, width, kind }
}

fn add64(name: String, a: Arg, b: Arg) -> Ins {
    named(name, 64, bin_kind("add", a, b))
}

fn pass_param(name: String, lo: u64) -> Param {
    let (width, noundef, range) = (64, true, Some(Range { lo, hi: PASS_HI }));
    Param {
        name,
        width,
        noundef,
        range,
    }
}

/// Certificate for step `k` of `whole.steps`: unrolling `step.unroll`
/// alone and assuming `whole.steps[k - 1]` when `step.from_prev` is set.
pub fn step_lemma(
    f: &Func,
    l: &Lifted,
    whole: &Whole,
    k: usize,
    name: &str,
) -> Result<Certificate, String> {
    let g = step_lemma_func(f, l, whole, k)?;
    let step = &whole.steps[k];
    let mut c = lift_marks::bound(&g, name)?;
    c.name = format!(
        "lift-trips-step {name} #{k} passes + len(%{}) + len(%{}) <= {} at %{}",
        step.a, step.b, step.c, step.at
    );
    Ok(c)
}

/// The instrumented acyclic function [`step_lemma`] checks.
pub fn step_lemma_func(f: &Func, l: &Lifted, whole: &Whole, k: usize) -> Result<Func, String> {
    let counts = validate(l, whole)?;
    let step = whole
        .steps
        .get(k)
        .ok_or_else(|| format!("no step {k} in whole-run statement"))?;
    let prev = match step.from_prev {
        true => Some(
            k.checked_sub(1)
                .and_then(|j| whole.steps.get(j))
                .ok_or_else(|| "step 0 cannot assume a previous step".to_string())?,
        ),
        false => None,
    };
    let mut g = llvm_unroll::by(f, &l.unrolled)?;
    cut_zeros(&mut g, &counts, false)?;
    g = llvm_unroll::unroll(&g, &step.unroll.0, step.unroll.1)?;
    returns(&mut g);
    let other = self_loops(&g, &counts)?;
    g = llvm_summary::summarized(&g);
    let unit: HashSet<String> = (0..step.unroll.1)
        .map(|j| llvm_unroll::label(&step.unroll.0, j))
        .collect();
    let assumed: Vec<&Step> = prev.into_iter().collect();
    let (p_in, _) = instrument_both(&mut g, &unit, &other, &assumed)?;

    let at = &step.at;
    let p_at = p_in
        .get(at)
        .cloned()
        .ok_or_else(|| format!("step block `%{at}` is not reached"))?;
    let (insts, holds) = step_test(&g, step, p_at)?;
    let (head, ok, fail) = (
        format!("step.check.{at}"),
        format!("step.ok.{at}"),
        format!("step.fail.{at}"),
    );
    for lbl in [&head, &ok, &fail] {
        if g.blocks.iter().any(|b| b.label == *lbl) {
            return Err(format!("block `%{lbl}` already exists"));
        }
    }
    let idx = block(&g, at)?;
    if idx == 0 {
        return Err(format!("step block `%{at}` is the entry block"));
    }
    let phis = std::mem::take(&mut g.blocks[idx].phis);
    redirect_into(&mut g, at, &head);
    let zeros = vec![Arg::Int(0); g.rets.len()];
    g.blocks.extend([
        Blk {
            label: head,
            phis,
            insts,
            term: Term::CondBr(Arg::Local(holds), ok.clone(), fail.clone()),
        },
        empty_blk(ok, Term::Ret(zeros)),
        empty_blk(fail, Term::Beyond),
    ]);
    prune_unreachable(&mut g);
    Ok(g)
}

/// Certificate that every run of `f` takes at most `whole.n` passes across
/// `whole.blocks`, assuming the proven step facts `whole.steps`.
pub fn whole_certificate(
    f: &Func,
    l: &Lifted,
    whole: &Whole,
    name: &str,
) -> Result<Certificate, String> {
    let g = whole_func(f, l, whole)?;
    let mut c = lift_marks::bound(&g, name)?;
    c.name = format!("lift-trips-whole {name} <= {}", whole.n);
    Ok(c)
}

/// The instrumented acyclic function [`whole_certificate`] checks.
pub fn whole_func(f: &Func, l: &Lifted, whole: &Whole) -> Result<Func, String> {
    let counts = validate(l, whole)?;
    let mut g = llvm_unroll::by(f, &l.unrolled)?;
    cut_zeros(&mut g, &counts, true)?;
    returns(&mut g);
    let other = self_loops(&g, &counts)?;
    g = llvm_summary::summarized(&g);
    let assumed: Vec<&Step> = whole.steps.iter().collect();
    let (_, p_out) = instrument_both(&mut g, &HashSet::new(), &other, &assumed)?;

    let zeros = vec![Arg::Int(0); g.rets.len()];
    let mut extra = Vec::new();
    for b in &mut g.blocks {
        let Term::Ret(_) = &b.term else { continue };
        let Some(p) = p_out.get(&b.label).cloned() else {
            continue;
        };
        let (cmp, holds) = (
            format!("whole.le.{}", b.label),
            format!("whole.holds.{}", b.label),
        );
        let (ok, fail) = (
            format!("whole.ok.{}", b.label),
            format!("whole.fail.{}", b.label),
        );
        b.insts.extend([
            named(cmp.clone(), 1, icmp_kind("ule", 64, p, Arg::Int(whole.n))),
            named(holds.clone(), 1, Kind::Freeze(Arg::Local(cmp))),
        ]);
        b.term = Term::CondBr(Arg::Local(holds), ok.clone(), fail.clone());
        extra.extend([
            empty_blk(ok, Term::Ret(zeros.clone())),
            empty_blk(fail, Term::Beyond),
        ]);
    }
    g.blocks.extend(extra);
    prune_unreachable(&mut g);
    Ok(g)
}

/// Validate `whole` against `l.trips` and return `block -> count`.
fn validate(l: &Lifted, whole: &Whole) -> Result<BTreeMap<String, u64>, String> {
    if whole.blocks.is_empty()
        || whole.blocks.len() != whole.counters.len()
        || whole.steps.is_empty()
    {
        return Err("whole-run statement has mismatched or empty blocks/steps".into());
    }
    let mut out = BTreeMap::new();
    for (blk, ctr) in whole.blocks.iter().zip(&whole.counters) {
        if out.contains_key(blk) {
            return Err(format!("duplicate loop `%{blk}` in whole-run statement"));
        }
        let trip = l
            .trips
            .iter()
            .find(|t| t.block == *blk && t.counter == *ctr)
            .ok_or_else(|| format!("loop `%{blk}` (counter {ctr}) is not in `trips`"))?;
        let c = trip
            .passes
            .as_ref()
            .map_err(|e| format!("loop `%{blk}` has no count: {e}"))?;
        if c.n >= PASS_HI {
            return Err(format!("loop `%{blk}` count {} reaches {PASS_HI}", c.n));
        }
        out.insert(blk.clone(), c.n);
    }
    for (k, s) in whole.steps.iter().enumerate() {
        if k == 0 && s.from_prev {
            return Err("step 0 cannot assume a previous step".into());
        }
        if !(1..=32).contains(&s.width) || !s.width.is_power_of_two() {
            return Err(format!("step {k} has unsupported width {}", s.width));
        }
        let want = u64::try_from(s.unroll.1).unwrap_or(u64::MAX);
        if s.unroll.1 == 0 || out.get(&s.unroll.0) != Some(&want) {
            return Err(format!(
                "step {k} unrolls `{}` {} times, not its stated count",
                s.unroll.0, s.unroll.1
            ));
        }
    }
    Ok(out)
}

/// Cut 0-pass loops via `never_entered`; if `assume_impossible`, mark their
/// cut edge impossible (`Assume(0)`), as each 0-pass loop's certificate proves.
fn cut_zeros(
    g: &mut Func,
    counts: &BTreeMap<String, u64>,
    assume_impossible: bool,
) -> Result<(), String> {
    let zeros = vec![Arg::Int(0); g.rets.len()];
    for (blk, n) in counts {
        if *n == 0 && g.blocks.iter().any(|b| b.label == *blk) {
            never_entered(g, blk)?;
            if assume_impossible {
                let beyond = format!("{blk}~beyond");
                if let Some(b) = g.blocks.iter_mut().find(|b| b.label == beyond) {
                    b.insts.push(assume_ins(Arg::Int(0)));
                    b.term = Term::Ret(zeros.clone());
                }
            }
        }
    }
    Ok(())
}

/// Every remaining self-loop in `g`, checked against `counts`.
fn self_loops(g: &Func, counts: &BTreeMap<String, u64>) -> Result<HashSet<String>, String> {
    let mut out = HashSet::new();
    for b in &g.blocks {
        let looped = match &b.term {
            Term::Br(t) => *t == b.label,
            Term::CondBr(_, t, e) => *t == b.label || *e == b.label,
            Term::Ret(_) | Term::Beyond => false,
        };
        if looped {
            if !counts.get(&b.label).is_some_and(|n| *n > 0) {
                return Err(format!("loop `%{}` is not in the whole-run cap", b.label));
            }
            out.insert(b.label.clone());
        }
    }
    Ok(out)
}

fn redirect_into(g: &mut Func, target: &str, replacement: &str) {
    for b in &mut g.blocks {
        match &mut b.term {
            Term::Br(t) if t == target => *t = replacement.to_string(),
            Term::CondBr(_, t, e) => {
                if t == target {
                    *t = replacement.to_string();
                }
                if e == target {
                    *e = replacement.to_string();
                }
            }
            _ => {}
        }
    }
}

/// Topological order of blocks reachable from `g.blocks[0]`.
fn topo_order(g: &Func) -> Result<Vec<String>, String> {
    let mut state: HashMap<&str, u8> = HashMap::new();
    let mut post = Vec::new();
    fn dfs<'a>(
        g: &'a Func,
        lbl: &'a str,
        state: &mut HashMap<&'a str, u8>,
        post: &mut Vec<String>,
    ) -> Result<(), String> {
        match state.get(lbl).copied() {
            Some(1) => return Err(format!("cycle through `%{lbl}`")),
            Some(2) => return Ok(()),
            _ => {}
        }
        state.insert(lbl, 1);
        let b = g
            .blocks
            .iter()
            .find(|b| b.label == lbl)
            .ok_or_else(|| format!("no block `%{lbl}`"))?;
        let next: Vec<&str> = match &b.term {
            Term::Br(t) => vec![t],
            Term::CondBr(_, t, e) => vec![t, e],
            Term::Ret(_) | Term::Beyond => vec![],
        };
        for t in next {
            dfs(g, t, state, post)?;
        }
        state.insert(lbl, 2);
        post.push(lbl.to_string());
        Ok(())
    }
    let first = g
        .blocks
        .first()
        .ok_or_else(|| "empty function".to_string())?;
    dfs(g, &first.label, &mut state, &mut post)?;
    post.reverse();
    Ok(post)
}

/// Instrument 64-bit `passes` across `g`; return `(p_in, p_out)` maps.
fn instrument_both(
    g: &mut Func,
    unit_ticks: &HashSet<String>,
    loop_ticks: &HashSet<String>,
    assumed: &[&Step],
) -> Result<(PassMap, PassMap), String> {
    let order = topo_order(g)?;
    let reached: HashSet<&str> = order.iter().map(String::as_str).collect();
    let mut resets: HashMap<&str, &Step> = HashMap::new();
    for s in assumed {
        if !reached.contains(s.at.as_str()) {
            return Err(format!("assumed block `%{}` is not reached", s.at));
        }
        if unit_ticks.contains(&s.at) || loop_ticks.contains(&s.at) {
            return Err(format!("assumed block `%{}` is a loop block", s.at));
        }
        if resets.insert(&s.at, s).is_some() {
            return Err(format!("duplicate assumption at `%{}`", s.at));
        }
    }
    let (mut p_in, mut p_out): (PassMap, PassMap) = Default::default();
    for (pos, lbl) in order.iter().enumerate() {
        let preds: Vec<String> = order[..pos]
            .iter()
            .filter(|q| {
                let qb = g.blocks.iter().find(|b| &b.label == *q).unwrap();
                match &qb.term {
                    Term::Br(t) => t == lbl,
                    Term::CondBr(_, t, e) => t == lbl || e == lbl,
                    Term::Ret(_) | Term::Beyond => false,
                }
            })
            .cloned()
            .collect();
        let idx = block(g, lbl)?;
        let entry_p = match preds.as_slice() {
            [] => Arg::Int(0),
            [one] => p_out[one].clone(),
            many => {
                let name = format!("passes.in.{lbl}");
                let incoming = many.iter().map(|q| (p_out[q].clone(), q.clone())).collect();
                g.blocks[idx].phis.push(Phi {
                    name: name.clone(),
                    width: 64,
                    incoming,
                });
                Arg::Local(name)
            }
        };
        p_in.insert(lbl.clone(), entry_p.clone());

        let cur = if let Some(s) = resets.get(lbl.as_str()) {
            let pname = format!("passes.at.{lbl}");
            g.params.push(pass_param(pname.clone(), 0));
            let (mut insts, holds) = step_test(g, s, Arg::Local(pname.clone()))?;
            insts.push(assume_ins(Arg::Local(holds)));
            insts.append(&mut g.blocks[idx].insts);
            g.blocks[idx].insts = insts;
            Arg::Local(pname)
        } else if unit_ticks.contains(lbl) {
            let after = format!("passes.after.{lbl}");
            g.blocks[idx]
                .insts
                .insert(0, add64(after.clone(), entry_p, Arg::Int(1)));
            Arg::Local(after)
        } else if loop_ticks.contains(lbl) {
            let (lname, after) = (format!("passes.loop.{lbl}"), format!("passes.after.{lbl}"));
            g.params.push(pass_param(lname.clone(), 1));
            g.blocks[idx]
                .insts
                .insert(0, add64(after.clone(), entry_p, Arg::Local(lname)));
            Arg::Local(after)
        } else {
            entry_p
        };
        p_out.insert(lbl.clone(), cur);
    }
    Ok((p_in, p_out))
}

/// Instructions testing `a != 0 && b != 0 && passes + len(a) + len(b) <= c`
/// (frozen), and the `i1` local holding the result.
fn step_test(g: &Func, s: &Step, passes: Arg) -> Result<(Vec<Ins>, String), String> {
    let width_of = |x: &str| {
        let param = g.params.iter().find(|p| p.name == x).map(|p| p.width);
        let phi = g
            .blocks
            .iter()
            .flat_map(|b| &b.phis)
            .find(|p| p.name == x)
            .map(|p| p.width);
        let ins = g
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|i| i.name.as_deref() == Some(x))
            .map(|i| i.width);
        param.or(phi).or(ins)
    };
    let w = s.width;
    if width_of(&s.a) != Some(w) || width_of(&s.b) != Some(w) {
        return Err(format!(
            "step at `%{}`: `%{}` and `%{}` do not both have width {w}",
            s.at, s.a, s.b
        ));
    }
    let tag = format!("step.{}", s.at);
    let n = |x: &str| format!("{tag}.{x}");
    let local = |x: &str| Arg::Local(x.to_string());
    let ins = |x: &str, width, kind| named(n(x), width, kind);
    let mut insts = Vec::new();
    let mut bit_len = |word: &str, pfx: &str| -> Arg {
        let (mut cur, mut msb, mut sh) = (local(word), Arg::Int(0), w / 2);
        while sh >= 1 {
            let (shr, hi, bit) = (
                format!("{pfx}.shr{sh}"),
                format!("{pfx}.hi{sh}"),
                format!("{pfx}.bit{sh}"),
            );
            let (sh_v, shr_v, hi_v) = (Arg::Int(u64::from(sh)), local(&n(&shr)), local(&n(&hi)));
            insts.push(ins(&shr, w, bin_kind("lshr", cur.clone(), sh_v.clone())));
            insts.push(ins(&hi, 1, icmp_kind("ne", w, shr_v.clone(), Arg::Int(0))));
            insts.push(ins(&bit, w, Kind::Select(hi_v.clone(), sh_v, Arg::Int(0))));
            msb = match msb {
                Arg::Int(0) => local(&n(&bit)),
                prev_msb => {
                    let or = format!("{pfx}.msb{sh}");
                    insts.push(ins(&or, w, bin_kind("or", prev_msb, local(&n(&bit)))));
                    local(&n(&or))
                }
            };
            if sh > 1 {
                let nxt = format!("{pfx}.cur{sh}");
                insts.push(ins(&nxt, w, Kind::Select(hi_v, shr_v, cur)));
                cur = local(&n(&nxt));
            }
            sh /= 2;
        }
        let (z, len) = (format!("{pfx}.msb64"), format!("{pfx}.len64"));
        let (op, flags, from, a) = ("zext".into(), Vec::new(), w, msb);
        insts.push(ins(&z, 64, Kind::Cast { op, flags, from, a }));
        insts.push(ins(&len, 64, bin_kind("add", local(&n(&z)), Arg::Int(1))));
        local(&n(&len))
    };

    let (la, lb) = (bit_len(&s.a, "a"), bit_len(&s.b, "b"));
    insts.extend([
        ins("a.nz", 1, icmp_kind("ne", w, local(&s.a), Arg::Int(0))),
        ins("b.nz", 1, icmp_kind("ne", w, local(&s.b), Arg::Int(0))),
        ins(
            "nz",
            1,
            bin_kind("and", local(&n("a.nz")), local(&n("b.nz"))),
        ),
        ins("ab", 64, bin_kind("add", la, lb)),
        ins("tot", 64, bin_kind("add", passes, local(&n("ab")))),
        ins(
            "le",
            1,
            icmp_kind("ule", 64, local(&n("tot")), Arg::Int(u64::from(s.c))),
        ),
        ins("ok", 1, bin_kind("and", local(&n("nz")), local(&n("le")))),
        ins("holds", 1, Kind::Freeze(local(&n("ok")))),
    ]);
    Ok((insts, n("holds")))
}
