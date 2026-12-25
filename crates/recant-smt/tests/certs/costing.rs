//! The optimizer's costing by procedure (`recant_opt::cost::Costed`,
//! issue #185) against a whole compile: on every candidate that either
//! pass costs, on the real programs and the suite, the cost of the
//! candidate against the module it rewrites, with only the changed
//! procedure compiled again, is the cost of compiling the whole candidate
//! (`recant_backend::compile`). Its well-formedness check on the changed
//! blocks (`Costed::check`, issue #189) gives the whole check's verdict
//! and result (`wf::check`).

#[cfg(feature = "opt-in")]
use crate::support::accepted;
use crate::support::opt_programs::real_programs;
use recant_backend::size::{Sizes, Whole};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_opt::cost::{self, Cost, Costed};
use recant_opt::pass::{self, Place};
use recant_opt::updates;

/// The cost by a whole compile, as the backend counts it.
fn whole(m: &Module) -> Option<Cost> {
    let c = wf::check(m).ok()?;
    Some(Cost {
        rmir: cost::rmir(m),
        pisa: recant_backend::compile(&c)
            .ok()
            .map(|p| p.program.machine.prog.len()),
    })
}

/// The one procedure in which `b` differs from `a`.
fn place(a: &Module, b: &Module) -> Place {
    let differs: Vec<Place> = Place::all(a)
        .into_iter()
        .filter(|p| p.of(a) != p.of(b))
        .collect();
    assert_eq!(differs.len(), 1, "a candidate changes one procedure");
    assert_eq!(a.vars, b.vars, "a candidate keeps the variables");
    differs[0]
}

/// Counts of the candidates checked against their bases.
#[derive(Default)]
struct Seen {
    candidates: usize,
    /// The candidates the local recount gives, and the whole compiles by
    /// why ([`Whole`]).
    local: usize,
    whole: Vec<Whole>,
    /// The candidates checked on their changed blocks, and the whole
    /// checks by why ([`wf::Whole`]).
    wf_local: usize,
    wf_whole: Vec<wf::Whole>,
    /// The candidates that are not well formed.
    wf_refused: usize,
}

/// Both passes in the pipeline's order, every candidate checked (all groups
/// and candidates are verified in parallel while preserving exact kept-`Costed`
/// reuse from the passes, so total work is unchanged).
fn both(name: &str, m: &Module, seen: &mut Seen) {
    let mut groups: Vec<(Module, Vec<Module>)> = Vec::new();
    let mut push = |cur: &Module, cand: &Module| {
        if groups.last().is_none_or(|(b, _)| b != cur) {
            groups.push((cur.clone(), Vec::new()));
        }
        groups.last_mut().expect("group").1.push(cand.clone());
    };
    let (a, _) = updates::optimize_with(m, &mut |cur, c| push(cur, c));
    pass::optimize_with(&a, &mut |cur, c| push(cur, &c.module));
    if groups.is_empty() {
        return;
    }

    // Step through the chain of bases once using `Costed::changed` for kept
    // candidates, recording the precomputed `Costed` for each kept candidate
    // so the parallel verification pass reuses it without duplicate work.
    let mut bases: Vec<Costed> = Vec::with_capacity(groups.len());
    let mut kept_cands: Vec<Option<(usize, Option<Costed>)>> = vec![None; groups.len()];
    let mut start_ns: Vec<usize> = Vec::with_capacity(groups.len());
    let mut offset = seen.candidates;
    for (gi, (cur, cands)) in groups.iter().enumerate() {
        start_ns.push(offset);
        offset += cands.len();
        let base = if gi == 0 {
            cost::costed(cur).expect("a pass rewrites a well-formed module")
        } else if let Some((_, Some(saved))) = &kept_cands[gi - 1] {
            saved.clone()
        } else {
            cost::costed(cur).expect("a pass rewrites a well-formed module")
        };
        if let Some((next_cur, _)) = groups.get(gi + 1)
            && let Some(pos) = cands.iter().position(|c| c == next_cur)
        {
            let at = place(cur, next_cur);
            let next_base = base.changed(&std::sync::Arc::new(next_cur.clone()), at);
            kept_cands[gi] = Some((pos, next_base));
        }
        bases.push(base);
    }

    let indices: Vec<usize> = (0..groups.len()).collect();
    let group_results = recant_smt::cert_par::each(&indices, |&gi| {
        let (cur, cands) = &groups[gi];
        let base = &bases[gi];
        assert_eq!(Some(base.cost), whole(cur), "{name}: the module");
        let sizes = Sizes::of(&wf::check(cur).expect("well formed")).ok();
        let start_n = start_ns[gi];
        let kept = kept_cands[gi].as_ref();
        let indexed: Vec<(usize, usize, &Module)> = cands
            .iter()
            .enumerate()
            .map(|(k, c)| (k, start_n + k, c))
            .collect();
        recant_smt::cert_par::each(&indexed, |&(k, n, cand)| {
            let at = place(cur, cand);
            let (checked, path) = base.check(cand, at);
            let full = wf::check(cand);
            assert_eq!(
                checked.is_ok(),
                full.is_ok(),
                "{name}: candidate {n}: {path:?}"
            );
            if let (Ok(a), Ok(b)) = (&checked, &full) {
                let infos = |c: &wf::Checked| c.procs().map(|p| p.1.clone()).collect::<Vec<_>>();
                assert!(infos(a) == infos(b), "{name}: candidate {n}: the infos");
            }
            let by_proc_cost = match kept {
                Some((pos, saved)) if *pos == k => saved.as_ref().map(|c| c.cost),
                _ => base
                    .changed(&std::sync::Arc::new(cand.clone()), at)
                    .map(|c| c.cost),
            };
            let local_res = sizes.as_ref().map(|s| s.local(cand, at.index()));
            assert_eq!(by_proc_cost, whole(cand), "{name}: candidate {n}");
            (full.is_err(), path, local_res)
        })
    });
    for results in group_results {
        for (refused, path, local_res) in results {
            seen.wf_refused += refused as usize;
            match path {
                wf::Path::Local(_) => seen.wf_local += 1,
                wf::Path::Whole(why) => seen.wf_whole.push(why),
            }
            match local_res {
                Some(Ok(_)) => seen.local += 1,
                Some(Err(why)) => seen.whole.push(why),
                None => {}
            }
            seen.candidates += 1;
        }
    }
}

/// The real programs (the spilled ones among them). Tier 2: each
/// candidate is compiled whole for the reference (about 15 s); the
/// backend's `tests/size.rs` is the Tier 1 check of the same kind.
#[test]
#[ignore = "tier2"]
fn tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs() {
    let _budget = recant_meter_budgets::budget!();
    let mut programs = real_programs();
    // Start the largest modules (e.g. q16::wrap_angle) first to avoid tail drag.
    programs.sort_by_key(|p| {
        std::cmp::Reverse(
            p.module
                .main
                .blocks
                .iter()
                .map(|b| b.body.len())
                .sum::<usize>(),
        )
    });
    let per = recant_smt::cert_par::each(&programs, |p| {
        let mut s = Seen::default();
        both(&p.name, &p.module, &mut s);
        s
    });
    let mut seen = Seen::default();
    for s in per {
        seen.candidates += s.candidates;
        seen.local += s.local;
        seen.whole.extend(s.whole);
        seen.wf_local += s.wf_local;
        seen.wf_whole.extend(s.wf_whole);
        seen.wf_refused += s.wf_refused;
    }
    println!(
        "costing: {} candidates of the real programs, {} local, whole: {:?}; \
         checked on the changed blocks {}, whole: {:?}, not well formed {}",
        seen.candidates, seen.local, seen.whole, seen.wf_local, seen.wf_whole, seen.wf_refused
    );
    // most candidates are checked on their changed blocks
    assert!(
        seen.wf_local * 2 > seen.candidates,
        "{} checked locally",
        seen.wf_local
    );
    // most candidates take the local path (one block emitted again)
    assert!(seen.local * 2 > seen.candidates, "{} local", seen.local);
}

/// The suite's lifted programs, but `modexp16`: its reference, a whole
/// compile of each candidate, is the costing #185 replaced (11 s a compile
/// in a debug build). Its decisions are the e-graph's and the linear
/// pass's on the same rule as every other program's.
/// An audit, by hand: the whole compile of each candidate is the old
/// costing, so this takes minutes (the real programs' test is its Tier 2
/// check).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: the costing by procedure against a whole compile of every suite candidate"]
fn audit_the_cost_by_procedure_is_the_whole_compiles_on_the_suite() {
    let mut seen = Seen::default();
    for x in accepted()
        .iter()
        .filter(|x| x.algo.path != "suite::arith::modexp16")
    {
        both(x.algo.path, &x.lifted.module, &mut seen);
    }
    println!(
        "costing: {} candidates of the suite, {} local, whole: {:?}; \
         checked on the changed blocks {}, whole: {:?}, not well formed {}",
        seen.candidates, seen.local, seen.whole, seen.wf_local, seen.wf_whole, seen.wf_refused
    );
    assert!(
        seen.wf_local * 2 > seen.candidates,
        "{} checked locally",
        seen.wf_local
    );
    assert!(seen.local * 2 > seen.candidates, "{} local", seen.local);
}
