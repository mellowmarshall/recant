//! The optimizer's costing by procedure (`recant_opt::cost::Costed`,
//! issue #185) against a whole compile: on every candidate that either
//! pass costs, on the real programs and the suite, the cost of the
//! candidate against the module it rewrites, with only the changed
//! procedure compiled again, is the cost of compiling the whole candidate
//! (`recant_backend::compile`). Its well-formedness check on the changed
//! blocks (`Costed::check`, issue #189) gives the whole check's verdict
//! and result (`wf::check`).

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

/// What the passes' candidates were costed against, and how many. As in
/// the passes, the base after a kept candidate is that candidate's own
/// `Costed` (from the recount), not a new one.
#[derive(Default)]
struct Seen {
    base: Option<(Module, Costed)>,
    /// The candidates costed against the base.
    costed: Vec<(Module, Costed)>,
    candidates: usize,
    /// The base's sizes, for the path each candidate takes.
    sizes: Option<Sizes>,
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

impl Seen {
    /// `cand`'s cost against `cur`, by procedure and by a whole compile.
    fn check(&mut self, name: &str, cur: &Module, cand: &Module) {
        if self.base.as_ref().is_none_or(|(m, _)| m != cur) {
            let kept = self.costed.drain(..).find(|(m, _)| m == cur);
            let c = match kept {
                Some((_, c)) => c,
                None => cost::costed(cur).expect("a pass rewrites a well-formed module"),
            };
            assert_eq!(Some(c.cost), whole(cur), "{name}: the module");
            self.base = Some((cur.clone(), c));
            self.costed.clear();
            self.sizes = Sizes::of(&wf::check(cur).expect("well formed")).ok();
        }
        let (_, base) = self.base.as_ref().expect("set");
        let at = place(cur, cand);
        let (checked, path) = base.check(cand, at);
        let full = wf::check(cand);
        let n = self.candidates;
        assert_eq!(
            checked.is_ok(),
            full.is_ok(),
            "{name}: candidate {n}: {path:?}"
        );
        if let (Ok(a), Ok(b)) = (&checked, &full) {
            let infos = |c: &wf::Checked| c.procs().map(|p| p.1.clone()).collect::<Vec<_>>();
            assert!(infos(a) == infos(b), "{name}: candidate {n}: the infos");
        }
        self.wf_refused += full.is_err() as usize;
        match path {
            wf::Path::Local(_) => self.wf_local += 1,
            wf::Path::Whole(why) => self.wf_whole.push(why),
        }
        let by_proc = base.changed(&std::sync::Arc::new(cand.clone()), at);
        let proc = at.index();
        match self.sizes.as_ref().map(|s| s.local(cand, proc)) {
            Some(Ok(_)) => self.local += 1,
            Some(Err(why)) => self.whole.push(why),
            None => {}
        }
        assert_eq!(
            by_proc.as_ref().map(|c| c.cost),
            whole(cand),
            "{name}: candidate {}",
            self.candidates
        );
        if let Some(c) = by_proc {
            self.costed.push((cand.clone(), c));
        }
        self.candidates += 1;
    }
}

/// Both passes in the pipeline's order, every candidate checked.
fn both(name: &str, m: &Module, seen: &mut Seen) {
    let (a, _) = updates::optimize_with(m, &mut |cur, c| seen.check(name, cur, c));
    pass::optimize_with(&a, &mut |cur, c| seen.check(name, cur, &c.module));
}

/// The real programs (the spilled ones among them). Tier 2: each
/// candidate is compiled whole for the reference (about 15 s); the
/// backend's `tests/size.rs` is the Tier 1 check of the same kind.
#[test]
#[ignore = "tier2"]
fn tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_real_programs() {
    let _budget = recant_meter::budget!();
    let mut seen = Seen::default();
    for p in real_programs() {
        both(&p.name, &p.module, &mut seen);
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
