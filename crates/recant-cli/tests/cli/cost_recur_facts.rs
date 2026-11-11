//! Value facts, guard exhaustion, and loop-path splitting across a self
//! call (#430, #476; `recant_mir::cost::chains`, `recant_mir::cost::worst_dir`).

use crate::cost::root;
use crate::cost_loops::fixture;
use crate::cost_recur::run;
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::Costed;
use recant_mir::cost::{statements, worst_in};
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
/// it, in one block), so its fork gets no frozen-fork fact. Activation
/// `2^32` must meet `k == 0` (`skip`), so the seven-update arm runs at
/// depth at most `2^32 - 2`: `r` is `4 · (2^32 - 2) + 7` each way.
#[test]
fn a_fork_on_a_written_variable_gets_no_fact() {
    let c = fixture("arm_written");
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], 4 * (A - 2) + 7, "{dir:?}: {r:?}");
    }
    for (dir, start) in [(Dir::Forward, [2, 0, 0]), (Dir::Backward, [2, 5, 0])] {
        let (n, e, done) = run(&c, dir, &start, 6);
        assert!(done && n == 2 && e.0[0] == 11, "{dir:?}: {n} {e:?}");
        assert!(e.0[0] > 7, "{dir:?}: the fact holds");
    }
    budget_is_exact(&c);
}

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

/// Guard exhaustion (#476): on `loop_rec`, activation `A` must take
/// `k == 0` (`skip`), so `r` is `13 · (2^32 - 1)` exact (stopped runs of
/// `n <= A - 1` activations take at most `13 · (A - 2) + 11 < 13 · (A - 1)`).
/// When stopping in `k != 0` takes `H_avoid = 20 > T = 13`, the `(A - 2) ·
/// T_to + H_avoid` candidate wins (`13 · (A - 2) + 20`) and is met by runs.
#[test]
fn a_run_that_stops_deep_is_bounded_too() {
    let c = fixture("loop_rec");
    for (fuel, want) in [(5, 2), (7, 4)] {
        let (n, e, done) = run(&c, Dir::Forward, &[5, 0, 0], fuel);
        assert!(!done && n == want, "fuel {fuel}: {n}");
        let outer = n as u64 - 1;
        assert_eq!(e.0[0], 12 * outer + 9, "fuel {fuel}: {e:?}");
        assert!(e.0[0] <= 13 * (A - 1), "fuel {fuel}: {e:?}");
    }
    let w = c.costs.procs[0].clone().expect("bounded");
    assert_eq!(w.0[0], 13 * (A - 1), "{w:?}");
    budget_is_exact(&c);

    // A variant where k == 1 takes a 20-update arm that stops at an assertion (`if 0`),
    // so H_avoid = 21 > T = 13 and `(A - 2) * 12 + 21` (or `T_to = 12`) is load-bearing!
    let stop_heavy = "k a

procedure r
  if k == 0 then
    skip
  else
    k -= 1;
    if k == 0 then
      a += 1; a += 1; a += 1; a += 1; a += 1;
      a += 1; a += 1; a += 1; a += 1; a += 1;
      if 0 then
        skip
      else
        skip
      fi 1
    else
      call r
    fi k == 0;
    k += 1
  fi k == 0

procedure main
  call r
";
    let p = recant_syntax::parse(stop_heavy).expect("parses");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    let cs = Costed::new("stop_heavy".to_string(), m, None);
    let ws = worst_in(&cs.module, &cs.costs, Some(0), Dir::Forward).expect("bounded");
    // T_to = 1 (k -= 1), T = 2 (k -= 1, k += 1), H_avoid = 11 (k -= 1 + 10 updates, stops at fi 1),
    // H_done in full = 2? No, `if 0 ... fi 1` has `admitted` cutting `else` at `fi 1` (`succ` empty!),
    // so Done(m) sees 11 and Through(m) = 2 => 2 * (A - 2) + 11!
    assert_eq!(ws.0[0], 2 * (A - 2) + 11, "{ws:?}");
    for j in [1u32, 4] {
        // From k = j: j - 1 outer activations stay inside `call r` (1 update each: k -= 1)
        // and activation j (k = 1 -> k -= 1 makes k == 0) runs 1 + 10 = 11 updates then stops at `fi 1`!
        let (n, e, done) = run(&cs, Dir::Forward, &[j, 0], j + 4);
        assert!(!done && n == j as usize, "{j}: {n}");
        assert_eq!(e.0[0], u64::from(j - 1) + 11, "{j}: {e:?}");
    }
    budget_is_exact(&cs);
}

/// loop_call (#430, #476): the 1-pass loop splits into `Through` (`2`
/// updates) for outer activations and `Done` (`5` updates) for a deepest
/// activation at `k != 0` (`A - 2` outer activations), giving
/// `2 · (2^32 - 2) + 5` instead of `5 · 2^32`. Replacing `if b == 0` with
/// `if k != 1` (same non-frozen loop shape) attains `2 · (j - 1) + 5` on
/// every `j >= 1` forward and backward.
#[test]
fn a_loop_that_holds_the_self_call_stays_on_the_last_path() {
    let c = fixture("loop_call");
    let want = 2 * (A - 2) + 5;
    for dir in [Dir::Forward, Dir::Backward] {
        let r = worst_in(&c.module, &c.costs, Some(0), dir).expect("bounded");
        assert_eq!(r.0[0], want, "{dir:?}: {r:?}");
    }
    for j in [1u32, 3] {
        let (n, e, done) = run(&c, Dir::Forward, &[j, 0, 0, 0], 2 * j + 4);
        assert!(done && n == j as usize + 1, "{j}: {n}");
        assert_eq!(e.0[0], 2 * u64::from(j) + 2, "{j}: {e:?}");
    }
    let (n, e, done) = run(&c, Dir::Forward, &[1, 0, 1, 0], 6);
    assert!(done && n == 1 && e.0[0] == 5, "{n} {e:?}");
    budget_is_exact(&c);
    // Active statements on the worst run (excluding base-case's 2 off-run updates) + 2 = want + 2.
    let fig_sum: u64 = statements(&c.module, &c.costs, Some(0))
        .into_iter()
        .map(|(_, e)| e.expect("bounded").0[0])
        .sum();
    assert_eq!(fig_sum, want + 2);

    // Witness with post-loop `a += 1`, attaining `3 * (j - 1) + 6` (`3 * (A - 2) + 6` at `j = A - 1`):
    let id = "crates/recant-cli/tests/cost/loop_call.rc";
    let src = std::fs::read_to_string(root().join(id)).expect("readable");
    let witness_src = "k a i

procedure r
  if k == 0 then
    skip
  else
    from i == 0 do
      if k == 1 then
        a += 1;
        a += 1;
        a += 1;
        a += 1;
        a += 1
      else
        k -= 1;
        call r;
        k += 1
      fi k == 1
    loop
      skip
    until i == 0;
    a += 1
  fi k == 0

procedure main
  call r
";
    assert!(!src.is_empty());
    let pw = recant_syntax::parse(witness_src).expect("parses");
    let mw = recant_mir::lower::lower(&pw).expect("lowers");
    let cw = Costed::new("loop_call_witness".to_string(), mw, None);
    for dir in [Dir::Forward, Dir::Backward] {
        let rw = worst_in(&cw.module, &cw.costs, Some(0), dir).expect("bounded");
        assert_eq!(rw.0[0], 3 * (A - 2) + 6, "{dir:?}: {rw:?}");
    }
    for j in [1u32, 3, 9] {
        for (dir, a0) in [(Dir::Forward, 0u32), (Dir::Backward, j + 5)] {
            let (nw, ew, dw) = run(&cw, dir, &[j, a0, 0], 2 * j + 4);
            assert!(dw && nw == j as usize, "{j} {dir:?}: {nw}");
            assert_eq!(ew.0[0], 3 * u64::from(j - 1) + 6, "{j} {dir:?}: {ew:?}");
        }
    }
    budget_is_exact(&cw);
}
