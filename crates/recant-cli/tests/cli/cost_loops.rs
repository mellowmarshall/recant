//! The loop rules of the worst case (#394; `recant_mir::cost`, The loop
//! rules) on measured runs of this test's own programs
//! (crates/recant-cli/tests/cost): each rule's bound met by a run, and a
//! near miss of each, a loop that the rule without one of its conditions
//! would bound, refuted by a run that passes the loop's top more often
//! than that bound. `cost::worst_cases_cover_every_example_run` checks
//! every run of these programs, both ways, against the worst cases.

use crate::cost::{measure, root};
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::{Events, Unbounded, worst_in};
use recant_mir::interp::State;
use recant_mir::ir::Dir;

/// The program `tests/cost/NAME.rc`.
pub(crate) fn fixture(name: &str) -> Costed {
    let id = format!("crates/recant-cli/tests/cost/{name}.rc");
    native(&id, &root().join(&id))
        .expect("readable")
        .unwrap_or_else(|| panic!("{id} compiles"))
}

/// `main`'s events on a forward run of `c` from `start` (fuel 4).
fn forward(c: &Costed, start: &[u32], budget: u32) -> Events {
    let s = State::flat(c.module.vars.len(), start).expect("a store");
    let m = measure(c, Dir::Forward, s, 4, budget);
    m.activations.last().expect("main").1
}

/// Each rule's bound, met by a run: the entry guard's order (16 passes,
/// the run stopped by the assertion), and both literal guards with the
/// step before the exit (5 passes) and after it (6). The run's data
/// operations are the worst case's; with both guards literal every class
/// is (the run leaves the loop, as the bound's last pass does).
#[test]
fn each_loop_bound_is_met_by_a_run() {
    for (name, start, budget, all) in [
        ("step_order", &[0, 0][..], 20, false),
        ("count_to", &[0, 0][..], 8, true),
        ("count_late", &[0, 0][..], 8, true),
        ("count_call", &[0, 0][..], 8, true),
    ] {
        let c = fixture(name);
        let w = c
            .costs
            .main
            .clone()
            .unwrap_or_else(|u| panic!("{name}: {u:?}"));
        let e = forward(&c, start, budget);
        assert!(e.within(w), "{name}: {e:?} over {w:?}");
        assert_eq!(e.0[0], w.0[0], "{name}: data");
        if all {
            assert_eq!(e, w, "{name}");
        }
    }
    // the passes: 2 updates a pass in step_order, 2 in count_to, 1 in
    // count_late (and its 5 steps), 2 in count_call (one in its callee)
    let data = |n| fixture(n).costs.main.map(|e| e.0[0]);
    assert_eq!(
        [
            data("step_order"),
            data("count_to"),
            data("count_late"),
            data("count_call")
        ],
        [Ok(32), Ok(10), Ok(11), Ok(10)]
    );
}

/// A near miss of each rule: a loop the rule without one of its
/// conditions would bound too low, and a run that passes its top more
/// often than that bound (`per` data operations a pass): the step the same
/// on every path (step_split: either arm's step bounds 2 or 4 passes; 5;
/// another counter bounds it at 2^32), an odd step for the exit guard
/// (step_even: 2 passes; 11; unbounded), an assertion over a variable
/// the loop keeps (step_moving: 2; 11; unbounded), and no other write of
/// the counter: a callee's (call_bump, uncall_bump: 2; 4; unbounded) and
/// a memory exchange's (step_exch: 2; 4; unbounded).
#[test]
fn each_near_miss_is_refuted_by_a_run() {
    for (name, start, per, wrong, passes) in [
        ("step_split", &[0, 0, 0][..], 3, 4, 5),
        ("step_even", &[0, 1, 0][..], 2, 2, 11),
        ("step_moving", &[0, 0][..], 2, 2, 11),
        ("call_bump", &[0, 0][..], 3, 2, 4),
        ("uncall_bump", &[0, 0][..], 3, 2, 4),
        ("step_exch", &[0, 0, 1][..], 2, 2, 4),
    ] {
        let c = fixture(name);
        let e = forward(&c, start, 10);
        assert_eq!(e.0[0], per * passes, "{name}: {e:?}");
        assert!(passes > wrong, "{name}");
        // the forward runs' own worst case: the backward one is no cover
        if let Ok(w) = worst_in(&c.module, &c.costs, None, Dir::Forward) {
            assert!(e.within(w) && w.0[0] >= per << 32, "{name}: {e:?} {w:?}");
        }
        match &c.costs.main {
            Ok(w) => assert!(name == "step_split" && w.0[0] >= per << 32, "{name}: {w:?}"),
            Err(u) => assert!(matches!(u, Unbounded::Loop { .. }), "{name}: {u:?}"),
        }
    }
}
