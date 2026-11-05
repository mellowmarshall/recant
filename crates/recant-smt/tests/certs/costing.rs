//! The optimizer's costing by procedure (`recant_opt::cost::Costed`,
//! issue #185) against a whole compile: on every candidate that either
//! pass costs, on the real programs and the suite, the cost of the
//! candidate against the module it rewrites, with only the changed
//! procedure compiled again, is the cost of compiling the whole candidate
//! (`recant_backend::compile`).

use crate::support::{accepted, real_programs};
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

/// What the passes' candidates were costed against, and how many.
#[derive(Default)]
struct Seen {
    base: Option<(Module, Costed)>,
    candidates: usize,
}

impl Seen {
    /// `cand`'s cost against `cur`, by procedure and by a whole compile.
    fn check(&mut self, name: &str, cur: &Module, cand: &Module) {
        if self.base.as_ref().is_none_or(|(m, _)| m != cur) {
            let c = cost::costed(cur).expect("a pass rewrites a well-formed module");
            assert_eq!(Some(c.cost), whole(cur), "{name}: the module");
            self.base = Some((cur.clone(), c));
        }
        let (_, base) = self.base.as_ref().expect("set");
        let by_proc = base.changed(cand, place(cur, cand)).map(|c| c.cost);
        assert_eq!(
            by_proc,
            whole(cand),
            "{name}: candidate {}",
            self.candidates
        );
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
        "costing: {} candidates of the real programs",
        seen.candidates
    );
    assert!(seen.candidates > 0);
}

/// The suite's lifted programs, but `modexp16`: its reference, a whole
/// compile of each candidate, is the costing #185 replaced (11 s a compile
/// in a debug build). Its decisions are the e-graph's and the linear
/// pass's on the same rule as every other program's.
#[test]
#[ignore = "tier2"]
fn tier2_the_cost_by_procedure_is_the_whole_compiles_on_the_suite() {
    let _budget = recant_meter::budget!();
    let mut seen = Seen::default();
    for x in accepted()
        .iter()
        .filter(|x| x.algo.path != "suite::arith::modexp16")
    {
        both(x.algo.path, &x.lifted.module, &mut seen);
    }
    println!("costing: {} candidates of the suite", seen.candidates);
    assert!(seen.candidates > 0);
}
