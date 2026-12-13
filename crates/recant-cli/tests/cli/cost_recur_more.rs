//! The recursion rule (#417; `recant_mir::cost`, The recursion rule) on
//! the review's programs (crates/recant-cli/tests/cost/rec_*.rc): each
//! direction its own counter, a chain whose count passes 2^64 − 1, a self
//! call beside a longer cycle, and an R-MIR call that passes the counter
//! out of its slot; and a budget on a procedure the rule bounds, refused
//! exactly when the worst case is over it, with the statements' figures
//! adding up to the worst case.

use crate::cost_loops::fixture;
use crate::cost_recur::{refused, run};
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::Costed;
use recant_mir::cost::{Events, Refused, Unbounded, statements, worst_in};
use recant_mir::interp::Site;
use recant_mir::ir::Dir;

/// rec_roles: forward the guard is a == 0, backward k == 0, each with its
/// own counter, so `r` is bounded both ways at 2^32 activations, all but
/// the last through the self call (2 updates) and the last at the base
/// case (none, #430): `2 · (2^32 − 1)`. A forward run from a = 3 makes 4
/// and takes 6 updates, the form with 4 activations exactly; its
/// backward run back makes 4 too.
#[test]
fn each_direction_has_its_own_counter() {
    let c = fixture("rec_roles");
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 2 * ((1 << 32) - 1), "{w:?}");
    let (n, e, done) = run(&c, Dir::Forward, &[0, 3], 6);
    assert!(done && n == 4 && e.0[0] == 6, "{n} {e:?}");
    let (n, _, done) = run(&c, Dir::Backward, &[4294967293, 0], 6);
    assert!(done && n == 4, "{n}");
    for dir in [Dir::Forward, Dir::Backward] {
        assert!(
            worst_in(&c.module, &c.costs, Some(0), dir).is_ok(),
            "{dir:?}"
        );
    }
}

/// rec_loop_over: 2^32 activations, each with a loop of 2^32 passes,
/// pass 2^64 − 1 events: `Overflow` at the self call (line 20).
/// rec_mutual: r's self call beside the cycle through q stays recursion.
#[test]
fn a_chain_past_the_count_and_a_longer_cycle() {
    let c = fixture("rec_loop_over");
    let r = c.module.procs.iter().position(|p| p.name == "r");
    let u = c.costs.procs[r.expect("r")].clone().expect_err("unbounded");
    assert!(matches!(u, Unbounded::Overflow { .. }), "{u:?}");
    assert_eq!(c.place(r, u.site()), "line 20");
    let c = fixture("rec_mutual");
    let r = c.module.procs.iter().position(|p| p.name == "r");
    let u = c.costs.procs[r.expect("r")].clone().expect_err("unbounded");
    assert!(matches!(u, Unbounded::Recursion { .. }), "{u:?}");
}

/// A call that passes the counter out of its slot (the lowering and the
/// lifter never do; an R-MIR text can): r takes k one less and a one
/// more, and passes them swapped, so the callee's k is a + 1 and two
/// levels down the store is the same again. From k = 5, a = 0 the run
/// nests until its fuel ends; the rule refuses it, as the slot's
/// variable is written.
const SLOTS: &str = "vars k a

proc r
begin(%0, %1)
  if (%0 == 0) -> L0 L1 (%0, %1)
L0(%2, %3) <-
  -> L2(%2, %3)
L1(%6, %7) <-
  %8 := %6 -= 1
  %9 := %7 += 1
  (%10, %11) := call r(%9, %8)
  -> L3(%10, %11)
L2 L3 (%12, %13) <- if (%12 == 0)
  end(%12, %13)

proc main
begin(%0, %1)
  (%2, %3) := call r(%0, %1)
  end(%2, %3)
";

#[test]
fn a_counter_out_of_its_slot_is_refused() {
    let m = recant_mir::parse::parse(SLOTS).expect("R-MIR");
    let c = Costed::new("slots".to_string(), m, None);
    refused(&c, "slots", Refused::Step);
    for fuel in [8, 16] {
        let (n, _, done) = run(&c, Dir::Forward, &[5, 0], fuel);
        assert!(!done && n == fuel as usize - 1, "{n} at fuel {fuel}");
    }
}

/// A budget on rec_down's `down` and `main`, at the worst case and one
/// below it, in `data` and `control`: refused exactly below it. The
/// figures of `down`'s statements are their events in its worst run
/// (#424): `2^32 − 1` activations through the self call (blocks 0, 2
/// and 3: the guard, the else arm, the join) and a last one that makes
/// no self call (#430: blocks 0, 1 and 3, the base case, two updates
/// too). So the self call counts `2^32 − 1` times (its own `control`
/// only), and the figures add up to its worst case.
#[test]
fn a_recursion_budget_is_refused_exactly_over_the_worst_case() {
    let c = fixture("rec_down");
    for (p, proc) in [(Some(0), "down"), (None, "main")] {
        let w = c.costs.of(p).clone().expect("bounded");
        for k in [0, 5] {
            let class = ["data", "", "", "", "", "control"][k];
            for (limit, over) in [(w.0[k], false), (w.0[k] - 1, true)] {
                let text = format!("{} {proc} {class}<={limit}\n", c.id);
                let notes = check(&c, &budgets(&text, "b").expect("a budget")).expect("checked");
                assert_eq!(
                    notes.len(),
                    usize::from(over),
                    "{proc} {class}<={limit}: {notes:?}"
                );
            }
        }
    }
    let figures = statements(&c.module, &c.costs, Some(0));
    let path = figures
        .iter()
        .filter(|(s, _)| matches!(s, Site::Instr(b, _) | Site::Tail(b) if *b < 4))
        .fold(Events::default(), |a, (_, e)| {
            a.plus(e.clone().expect("bounded"))
        });
    assert_eq!(Ok(path), c.costs.procs[0], "{figures:?}");
    let call = figures.iter().find(|(s, _)| *s == Site::Instr(2, 1));
    assert_eq!(
        call.map(|c| c.1.clone()),
        Some(Ok(Events([0, 0, 0, 0, 0, (1 << 32) - 1, 0])))
    );
}
