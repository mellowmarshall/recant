//! The recursion rule of the worst case (#417; `recant_mir::cost`, The
//! recursion rule) on measured runs: its bound met by runs of this test's
//! own program (crates/recant-cli/tests/cost/rec_down.rc), a near miss of
//! each of its conditions refuted by a run and refused for that condition,
//! and the two recursive examples: `fib` bounded forward and refused
//! backward for its guard, `rec_in_loop`'s `r` bounded both ways by its preservation summary
//! (`cost_recur_more` has the review's programs and the budgets).

use crate::cost::{measure, root};
use crate::cost_loops::fixture;
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::{Events, Refused, Unbounded, statements, worst_in};
use recant_mir::interp::State;
use recant_mir::ir::Dir;

/// A run of `c` in direction `dir` from `start` with fuel `fuel`: the
/// activations of procedure 0 or 1 (the recursive one, `r` or `down`
/// or `fib`, by name), `main`'s events, and whether it finished.
fn run(c: &Costed, dir: Dir, start: &[u32], fuel: u32) -> (usize, Events, bool) {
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
    for (name, src, start, why) in [
        (
            "rec_even",
            "k a\nprocedure r\n  if k == 0 then skip else k -= 2147483648; call r; k += 2147483648 fi k == 0\nprocedure main\n  call r\n",
            [1, 0],
            Refused::Step,
        ),
        (
            "rec_arm",
            "k a\nprocedure r\n  if k == 0 then k -= 1; call r; k += 1 else k -= 1; call r; k += 1 fi k == 0\nprocedure main\n  call r\n",
            [0, 0],
            Refused::Guard,
        ),
        (
            "rec_split",
            "k a\nprocedure r\n  if k == 0 then skip else if (k & 1) == 0 then k -= 1 else k -= 3 fi (k & 1) == 1; call r fi k == 0\nprocedure main\n  call r\n",
            [1, 0],
            Refused::Step,
        ),
        (
            "rec_flip",
            "k a\nprocedure r\n  if k == 0 then skip else if (k & 1) == 0 then k -= 1 else k += 1 fi (k & 1) == 1; call r fi k == 0\nprocedure main\n  call r\n",
            [2, 0],
            Refused::Step,
        ),
        (
            "rec_bump",
            "k a\nprocedure bump\n  k += 1\nprocedure r\n  if k == 0 then skip else k -= 1; call bump; call r fi k == 0\nprocedure main\n  call r\n",
            [5, 0],
            Refused::Step,
        ),
        (
            "rec_uncall",
            "k a\nprocedure r\n  if k == 0 then skip else k -= 1; uncall r; k -= 1 fi a == 0\nprocedure main\n  call r\n",
            [5, 1],
            Refused::Uncall,
        ),
        (
            "rec_moving",
            "k a\nprocedure r\n  if k == a then skip else k -= 1; a -= 1; call r; a += 1; k += 1 fi k == a\nprocedure main\n  call r\n",
            [5, 0],
            Refused::Guard,
        ),
        (
            "rec_steps",
            "k a\nprocedure r\n  if k == 0 then skip else if a == 0 then k -= 1; call r else k -= 2; call r fi a == 0 fi k == 0\nprocedure main\n  call r\n",
            [1, 1],
            Refused::Step,
        ),
        (
            "rec_swap_guard",
            "k a\nprocedure r\n  k <=> a; if k == 0 then skip else k <=> a; k -= 1; call r; k += 1; k <=> a fi k == 0; k <=> a\nprocedure main\n  call r\n",
            [1, 5],
            Refused::Step,
        ),
    ] {
        let c = costed_src(name, src);
        refused(&c, name, why);
        for fuel in [8, 16] {
            let (n, _, done) = run(&c, Dir::Forward, &start, fuel);
            assert!(!done && n == fuel as usize - 1, "{name}: {n} at {fuel}");
        }
    }
    let twice = "k a\nprocedure r\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    call r;\n    call r;\n    k += 1\n  fi k == 0\nprocedure main\n  call r\n";
    let c = costed_src("rec_twice", twice);
    refused(&c, "rec_twice", Refused::Tree);
    for j in [3u32, 5] {
        let (n, _, done) = run(&c, Dir::Forward, &[j, 0], j + 3);
        assert!(done && n == (2 << j) - 1, "rec_twice from {j}: {n}");
    }
}

/// `r` of `c` has no worst case: forward for `why`, and backward for a
/// condition of the rule too.
fn refused(c: &Costed, name: &str, why: Refused) {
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
/// ends. `rec_in_loop`'s `r` (#476) restores `d` and `k` on every
/// returning activation, bounding both its 2-level forward run (`4 · 2^32
/// + 1` updates) and its deep backward chain at `n = 0` (`9 · 2^32 − 4`
///   updates).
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
    let main = fwd.plus(Events([0, 0, 0, 0, 0, 2, 0]));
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
    let a: u64 = 1 << 32;
    let fwd = worst_in(&c.module, &c.costs, Some(0), Dir::Forward).expect("bounded forward");
    let bwd = worst_in(&c.module, &c.costs, Some(0), Dir::Backward).expect("bounded backward");
    assert_eq!(fwd, Events([4 * a + 1, 0, a + 1, 0, 0, 6 * a + 3, 0]));
    assert_eq!(bwd, Events([9 * a - 4, 0, 3 * a - 1, 0, 0, 10 * a, 0]));
    assert_eq!(c.costs.procs[0], Ok(bwd));
    assert_eq!(c.costs.main, Ok(bwd.plus(Events([0, 0, 0, 0, 0, 2, 0]))));
    for (p, proc) in [(Some(0), "r"), (None, "main")] {
        let w = c.costs.of(p).clone().expect("bounded");
        for (k, class) in [(0, "data"), (2, "fanouts"), (5, "control")] {
            for (limit, over) in [(w.0[k], false), (w.0[k] - 1, true)] {
                let text = format!("{id} {proc} {class}<={limit}\n");
                let notes = check(&c, &budgets(&text, "b").expect("budget")).expect("checked");
                assert_eq!(notes.len(), usize::from(over), "{proc} {class}<={limit}");
            }
        }
    }
    let data_sum: u64 = statements(&c.module, &c.costs, Some(0))
        .into_iter()
        .map(|(_, e)| e.expect("bounded").0[0])
        .sum();
    assert_eq!(data_sum, bwd.0[0]);
}

fn costed_src(name: &str, src: &str) -> Costed {
    let p = recant_syntax::parse(src).expect("parses");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    Costed::new(name.to_string(), m, None)
}

/// `rec_in_loop` with a 4-pass step (`0x4000_0000`) attains its exact
/// forward bound (`17` updates at `[1, 0, 0, 0]`) and executes its deep
/// backward chain (`[j, 0, 0, 0]` for `j >= 2` takes `2 · j + 20` updates,
/// `30 > 17` at `j = 5`, refuting a forward-only bound); and near misses
/// of slot preservation (`base_bumps_k`) and inner-entry stopping
/// (`call_before_step`) are refused and refuted by runs.
#[test]
fn rec_in_loop_runs_and_near_misses() {
    let id = "spec/lang/examples/rec_in_loop.rc";
    let src = std::fs::read_to_string(root().join(id)).expect("readable");
    let step4 = src.replace("k += 1;", "k += 1073741824;");
    let c4 = costed_src("rec_in_loop_step4", &step4);
    let a: u64 = 1 << 32;
    let fwd = worst_in(&c4.module, &c4.costs, Some(0), Dir::Forward).expect("fwd");
    let bwd = worst_in(&c4.module, &c4.costs, Some(0), Dir::Backward).expect("bwd");
    assert_eq!(fwd.0[0], 17);
    assert_eq!(bwd.0[0], 5 * (a - 2) + 22);
    let (n, e, done) = run(&c4, Dir::Forward, &[1, 0, 0, 0], 8);
    assert!(done && n == 5 && e.0[0] == 17, "{n} {e:?}");
    let (n2, e2, done2) = run(&c4, Dir::Forward, &[2, 0, 3, 0], 8);
    assert!(!done2 && n2 == 2 && e2.0[0] <= 4, "{n2} {e2:?}");
    for j in [2u32, 5, 9] {
        let (nb, eb, done_b) = run(&c4, Dir::Backward, &[j, 0, 0, 0], 2 * j + 4);
        assert!(!done_b && nb == j as usize + 5, "{j}: {nb} {eb:?}");
        assert_eq!(eb.0[0], 2 * u64::from(j) + 20, "{j}: {eb:?}");
    }
    // At j = 5 backward takes 30 updates > 17 (the forward worst case).
    assert!(run(&c4, Dir::Backward, &[5, 0, 0, 0], 14).1.0[0] > fwd.0[0]);

    // Near miss 1: both arms shift k by +0x4000_0000 on return (outs[exit] = Rel(None, 0x4000_0000) != 0).
    let bad_k = step4
        .replace(
            "  if d == 0 then
    skip",
            "  if d == 0 then
    k += 1073741824",
        )
        .replace(
            "k += 1073741824;
      a += k;",
            "k += 2147483648;
      a += k;",
        )
        .replace(
            "k -= n",
            "k -= n;
    k += 1073741824",
        );
    let ck = costed_src("rec_in_loop_bad_k", &bad_k);
    assert!(matches!(ck.costs.procs[0], Err(Unbounded::Loop { .. })));
    // Step 0x8000_0000 alone has order 2 (<= 10 updates), but +0x4000_0000 per return makes 4 passes (22 updates).
    let (nk, ek, dk) = run(&ck, Dir::Forward, &[1, 0, 0, 0], 8);
    assert!(dk && nk == 5 && ek.0[0] == 22, "{nk} {ek:?}");
    let unpin_k = step4.replace(
        "until k == n;
    k -= n",
        "until k == 2147483648",
    );
    let cu = costed_src("rec_in_loop_unpin_k", &unpin_k);
    assert!(matches!(cu.costs.procs[0], Err(Unbounded::Loop { .. })));

    // Near miss 2: call r runs BEFORE k += step (off_call == 0) with variable exit `until k == n`
    // (pass 1 not blocked from leaving): at n = step every level exits on pass 1, completing j + 1
    // activations and running the 11 post-loop updates in every outer activation (70 > 23 at j = 5).
    let var_exit_src = "d k n a

procedure r
  if d == 0 then
    skip
  else
    from k == 0 do
      d -= 1;
      call r;
      d += 1;
      k += 1073741824
    loop
      skip
    until k == n;
    k -= n;
    a += 1; a += 1; a += 1; a += 1; a += 1;
    a += 1; a += 1; a += 1; a += 1; a += 1
  fi d == 0

procedure main
  call r
";
    let ct = costed_src("rec_in_loop_var_exit", var_exit_src);
    refused(&ct, "rec_in_loop_var_exit", Refused::Tree);
    for j in [3u32, 5] {
        let (nt, et, dt) = run(&ct, Dir::Forward, &[j, 0, 1073741824, 0], 2 * j + 4);
        assert!(
            dt && nt == j as usize + 1 && et.0[0] == 14 * u64::from(j),
            "{j}: {nt} {et:?}"
        );
    }
}
