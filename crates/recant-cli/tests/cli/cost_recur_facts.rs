//! Value facts across a self call (#430; `recant_mir::cost::chains`,
//! `recant_mir::cost::worst_dir`): a fork on a variable that no statement
//! of a recursive procedure touches goes the same way in every activation
//! of its chain, and the chain's last activation makes no self call. The
//! exact case is arm_heavy (`cost_recur_tight`); here are its arms
//! swapped (the chain goes by the fork's false label), its near miss
//! arm_written.rc (b written and undone around the self call, in one
//! block: no fact), loop_rec's runs that stop in their deepest
//! activation, which the form of the runs that end does not bound, and
//! loop_call.rc, whose last activation may pass a loop that holds the
//! self call.

use crate::cost_loops::fixture;
use crate::cost_recur::run;
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::Costed;
use recant_mir::cost::worst_in;
use recant_mir::ir::Dir;

/// The chain's bound: 2^32 activations.
const A: u64 = 1 << 32;

/// A budget on `r` of `c` at its data worst case passes, and one less is
/// refused.
fn budget_is_exact(c: &Costed) {
    let w = c.costs.procs[0].clone().expect("bounded").0[0];
    for (limit, over) in [(w, false), (w - 1, true)] {
        let text = format!("{id} r data<={limit}\n", id = c.id);
        let b = budgets(&text, "b").expect("a budget");
        let notes = check(c, &b).expect("checked");
        assert_eq!(notes.len(), usize::from(over), "{} {limit}", c.id);
    }
}

/// arm_written: `b` is written (set for the self call and undone after
/// it, in one block), so its fork gets no fact: `r` is `4 · (2^32 − 1) +
/// 7` each way. A run from k = 2, b = 0 makes two activations and takes
/// 11 updates: the inner one takes the heavy arm. The fact would bound it
/// by 7, so a run refutes the fact on a written variable.
#[test]
fn a_fork_on_a_written_variable_gets_no_fact() {
    let c = fixture("arm_written");
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], 4 * (A - 1) + 7, "{dir:?}: {r:?}");
    }
    for (dir, start) in [(Dir::Forward, [2, 0, 0]), (Dir::Backward, [2, 5, 0])] {
        let (n, e, done) = run(&c, dir, &start, 6);
        assert!(done && n == 2 && e.0[0] == 11, "{dir:?}: {n} {e:?}");
        // the fact's bound: the most of (2 − 1) · 4 + 0 and 7
        assert!(e.0[0] > 7, "{dir:?}: the fact holds");
    }
    budget_is_exact(&c);
}

/// arm_heavy with its arms swapped: the chain goes on by the fork's false
/// label, so each way of the fork counts (a fact that kept only the true
/// label would give 7).
const SWAPPED: &str = "k a b

procedure r
  if k == 0 then
    skip
  else
    k -= 1;
    if b == 0 then
      a += 1;
      a += 1;
      a += 1;
      a += 1;
      a += 1
    else
      call r
    fi b == 0;
    k += 1
  fi k == 0

procedure main
  call r
";

/// SWAPPED: `2 · (2^32 − 1)` each way, as arm_heavy. Runs meet it: from k
/// = j, b = 1, j + 1 activations and 2 · j updates, the form with `A = j
/// + 1` exactly; with b = 0, one activation of seven.
#[test]
fn a_frozen_fork_by_its_false_label() {
    let p = recant_syntax::parse(SWAPPED).expect("parses");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    let c = Costed::new("swapped arms".to_string(), m, None);
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], 2 * (A - 1), "{dir:?}: {r:?}");
    }
    for j in [1u32, 3, 9] {
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 1], j + 3);
        assert!(done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], 2 * u64::from(j), "{j}: {e:?}");
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 0], j + 3);
        assert!(done && n == 1 && e.0[0] == 7, "{j}: {n} {e:?}");
    }
}

/// loop_rec: a run that stops in its deepest activation takes `12` in
/// each outer activation (to its self call) and up to `11` in the last.
/// From k = 5 the runs that fuel stops make n = 2 and 4 activations and
/// take `12 · (n − 1) + 9` updates: more than `13 · (n − 1)`, the most
/// of a run of n activations that ends (the base case is skip). So the
/// worst case must bound a stopped run on its own: `(A − 1) · T_to +
/// H_avoid`, `13 · (2^32 − 1) + 11` (`recant_mir::cost::worst_dir`).
#[test]
fn a_run_that_stops_deep_is_bounded_too() {
    let c = fixture("loop_rec");
    for (fuel, want) in [(5, 2), (7, 4)] {
        let (n, e, done) = run(&c, Dir::Forward, &[5, 0, 0], fuel);
        assert!(!done && n == want, "fuel {fuel}: {n}");
        let outer = n as u64 - 1;
        assert_eq!(e.0[0], 12 * outer + 9, "fuel {fuel}: {e:?}");
        assert!(e.0[0] > 13 * outer, "fuel {fuel}: the ended form holds");
        assert!(e.0[0] <= 13 * outer + 11, "fuel {fuel}: {e:?}");
    }
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 13 * (A - 1) + 11, "{w:?}");
    budget_is_exact(&c);
}

/// loop_call: the self call is one arm of a fork in a loop of one pass,
/// five updates the other (b is touched, so no fact). The last activation
/// of a chain makes no self call but may pass the loop by its other arm,
/// so its path keeps the loop's node: `r` is `5 · 2^32` (the loop counted
/// whole, its heavier arm, in each activation). Runs: from k = j, b = 0,
/// j + 1 activations and 2 · j + 2 updates; from k = 1, b = 1, one
/// activation of five.
#[test]
fn a_loop_that_holds_the_self_call_stays_on_the_last_path() {
    let c = fixture("loop_call");
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], 5 * A, "{dir:?}: {r:?}");
    }
    for j in [1u32, 3] {
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 0, 0], 2 * j + 4);
        assert!(done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], 2 * u64::from(j) + 2, "{j}: {e:?}");
    }
    let (n, e, done) = run(&c, Dir::Forward, &[1, 0, 1, 0], 6);
    assert!(done && n == 1 && e.0[0] == 5, "{n} {e:?}");
    budget_is_exact(&c);
}
