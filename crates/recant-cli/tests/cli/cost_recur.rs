//! The recursion rule of the worst case (#417; `recant_mir::cost`, The
//! recursion rule) on measured runs: its bound met by runs of this test's
//! own program (crates/recant-cli/tests/cost/rec_down.rc), a near miss of
//! each of its conditions refuted by a run and refused for that condition,
//! and the two recursive examples: `fib` bounded forward and refused
//! backward for its guard, `rec_in_loop`'s `r` refused by its loop
//! (`cost_recur_more` has the review's programs and the budgets).

use crate::cost::{measure, root};
use crate::cost_loops::fixture;
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::{Events, Refused, Unbounded, worst_in};
use recant_mir::interp::State;
use recant_mir::ir::Dir;

/// A run of `c` in direction `dir` from `start` with fuel `fuel`: the
/// activations of procedure 0 or 1 (the recursive one, `r` or `down`
/// or `fib`, by name), `main`'s events, and whether it finished.
pub(crate) fn run(c: &Costed, dir: Dir, start: &[u32], fuel: u32) -> (usize, Events, bool) {
    let s = State::flat(c.module.vars.len(), start).expect("a store");
    let me = c
        .module
        .procs
        .iter()
        .position(|p| ["r", "down", "fib"].contains(&p.name.as_str()));
    let m = measure(c, dir, s, fuel, 4);
    let n = m.activations.iter().filter(|(p, _)| *p == me).count();
    (n, m.activations.last().expect("main").1, m.end.is_some())
}

/// The rule's bound, met by runs: `down` nests at most 2^32 activations
/// of at most two updates each (its two arms both take two). From k = j a
/// run makes j + 1 activations, each two updates, either way; so from
/// k = 2^32 - 1 (2^32 nested frames, which no test runs) a run takes the
/// whole bound.
#[test]
fn the_recursion_bound_is_met_by_runs() {
    let c = fixture("rec_down");
    let w = c.costs.main.clone().expect("bounded");
    assert_eq!(w.0[0], 2 << 32, "{w:?}");
    for j in [0u32, 3, 9] {
        for dir in [Dir::Forward, Dir::Backward] {
            let (n, e, done) = run(&c, dir, &[j, 0], j + 3);
            assert!(done, "{j} {dir:?}");
            assert_eq!(n, j as usize + 1, "{j} {dir:?}: activations");
            assert_eq!(e.0[0], 2 * (u64::from(j) + 1), "{j} {dir:?}: {e:?}");
            let own = worst_in(&c.module, &c.costs, None, dir).expect("bounded");
            assert!(e.within(own) && own.within(w), "{e:?} {own:?} {w:?}");
        }
    }
}

/// A near miss of each condition of the rule, refused forward for that
/// condition (and either way), and refuted by runs that nest until their
/// fuel ends (fuel f: f − 1 activations of `r`, at f = 8 and 16), so no
/// bound holds: an even step (rec_even: the step's order would allow 2),
/// a self call on the guard's true arm (rec_arm), a step that differs
/// between paths (rec_split; rec_flip, by −1 and +1), another callee's
/// write of the counter (rec_bump), an uncall of itself (rec_uncall), a
/// guard against a variable the self calls move (rec_moving), two self
/// calls with different steps (rec_steps), the counter swapped before
/// the guard (rec_swap_guard). And two self calls in one activation
/// (rec_twice): from k = j a run makes 2^(j + 1) − 1 activations (15
/// from k = 3), not the j + 1 of a chain.
#[test]
fn each_recursion_near_miss_is_refuted_by_a_run() {
    for (name, start, why) in [
        ("rec_even", [1, 0], Refused::Step),
        ("rec_arm", [0, 0], Refused::Guard),
        ("rec_split", [1, 0], Refused::Step),
        ("rec_flip", [2, 0], Refused::Step),
        ("rec_bump", [5, 0], Refused::Step),
        ("rec_uncall", [5, 1], Refused::Uncall),
        ("rec_moving", [5, 0], Refused::Guard),
        ("rec_steps", [1, 1], Refused::Step),
        ("rec_swap_guard", [1, 5], Refused::Step),
    ] {
        let c = fixture(name);
        refused(&c, name, why);
        for fuel in [8, 16] {
            let (n, _, done) = run(&c, Dir::Forward, &start, fuel);
            assert!(
                !done && n == fuel as usize - 1,
                "{name}: {n} at fuel {fuel}"
            );
        }
        assert!(run(&c, Dir::Forward, &start, 8).0 > 2, "{name}");
    }
    let c = fixture("rec_twice");
    refused(&c, "rec_twice", Refused::Tree);
    // 2^(j + 1) − 1 from k = j: from 2^32 − 1, past 2^64 (#424)
    for j in [3u32, 5, 7] {
        let (n, _, done) = run(&c, Dir::Forward, &[j, 0], j + 3);
        assert!(done && n == (2 << j) - 1, "rec_twice from {j}: {n}");
    }
}

/// `r` of `c` has no worst case: forward for `why`, and backward for a
/// condition of the rule too.
pub(crate) fn refused(c: &Costed, name: &str, why: Refused) {
    let r = c.module.procs.iter().position(|p| p.name == "r");
    let w = worst_in(&c.module, &c.costs, r, Dir::Forward);
    let want =
        |d| matches!(&w, Err(Unbounded::SelfCall { why: y, dir, .. }) if *y == why && *dir == d);
    assert!(want(Dir::Forward), "{name}: {w:?}");
    let b = worst_in(&c.module, &c.costs, r, Dir::Backward);
    assert!(
        matches!(b, Err(Unbounded::SelfCall { .. })),
        "{name} backward: {b:?}"
    );
    let all = r.map(|r| &c.costs.procs[r]);
    assert!(
        matches!(all, Some(Err(Unbounded::SelfCall { other: false, .. }))),
        "{name}: {all:?}"
    );
}

/// The two recursive examples. `fib` is bounded forward: n is one less at
/// its self call, past the guard n == 0, so at most 2^32 activations,
/// all but the last through the self call (3 updates) and the last at the
/// base case (2, #430): `3 · (2^32 − 1) + 2`; a run from n = 4 makes 5
/// and takes 14 updates, the form with 5 activations exactly. Backward it is refused
/// for its guard, and `energy.lock` keeps it unbounded with that reason:
/// an uncall's guard is `x1 == x2`, no counter against a literal; each
/// nested uncall sees (x2 − x1, x1), and from (1, 3) that pair is never
/// equal (not mod 8, so not mod 2^32): the run nests until its fuel
/// ends. `rec_in_loop`'s `r` steps d by one at its self call, past the
/// guard d == 0, either way, but its loop's counter k is written by that
/// call, so no loop rule bounds the loop (and with the loop at 2^32
/// passes, each with a self call, a run would be a tree of up to
/// (2^32)^(2^32) activations, not a chain).
#[test]
fn the_recursive_examples() {
    let id = "spec/lang/examples/fibonacci.rc";
    let c = native(id, &root().join(id))
        .expect("readable")
        .expect("compiles");
    let fib = Some(0);
    let fwd = worst_in(&c.module, &c.costs, fib, Dir::Forward).expect("bounded forward");
    assert_eq!(fwd.0[0], 3 * ((1 << 32) - 1) + 2, "{fwd:?}");
    let bwd = worst_in(&c.module, &c.costs, fib, Dir::Backward);
    let guard = Refused::Guard;
    let at = |d, other| matches!(&bwd, Err(Unbounded::SelfCall { dir, why, other: o, .. }) if *dir == d && *why == guard && *o == other);
    assert!(at(Dir::Backward, false), "{bwd:?}");
    let both = &c.costs.procs[0];
    let u = both.clone().expect_err("unbounded");
    assert!(
        matches!(
            u,
            Unbounded::SelfCall {
                dir: Dir::Backward,
                why: Refused::Guard,
                other: true,
                ..
            }
        ),
        "{u:?}"
    );
    assert!(
        u.reason(&c.module)
            .contains("bounded forward; backward (an uncall), no guard")
    );
    assert!(c.costs.main.is_err());
    let (n, e, done) = run(&c, Dir::Forward, &[0, 0, 4], 6);
    // main's own: its call and its end
    let main = fwd.plus(Events([0, 0, 0, 0, 0, 2]));
    assert!(done && n == 5 && e.within(main), "{n} {e:?} {main:?}");
    assert_eq!(e.0[0], 14, "{e:?}");
    for fuel in [16, 64] {
        let (n, _, done) = run(&c, Dir::Backward, &[1, 3, 0], fuel);
        assert!(
            !done && n == fuel as usize - 1,
            "fib backward: {n} at fuel {fuel}"
        );
    }
    let id = "spec/lang/examples/rec_in_loop.rc";
    let c = native(id, &root().join(id))
        .expect("readable")
        .expect("compiles");
    for dir in [Dir::Forward, Dir::Backward] {
        let w = worst_in(&c.module, &c.costs, Some(0), dir);
        assert!(matches!(w, Err(Unbounded::Loop { .. })), "{dir:?}: {w:?}");
    }
}
