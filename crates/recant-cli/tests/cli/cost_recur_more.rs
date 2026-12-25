//! The recursion rule (#417; `recant_mir::cost`, The recursion rule) on
//! the review's programs (crates/recant-cli/tests/cost/rec_*.rc): each
//! direction its own counter, a chain whose count passes 2^64 − 1, a self
//! call beside a longer cycle, and an R-MIR call that passes the counter
//! out of its slot; and a budget on a procedure the rule bounds, refused
//! exactly when the worst case is over it, with the statements' figures
//! adding up to the worst case.

use crate::cost::{measure, root};
use crate::cost_loops::fixture;
use crate::cost_recur::{refused, run};
use recant_cli::energy_budget::{check, parse as budgets};
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::{Events, Refused, Unbounded, statements, worst_in};
use recant_mir::interp::{Site, State};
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

fn costed_src(name: &str, src: &str) -> Costed {
    let p = recant_syntax::parse(src).expect("parses");
    let m = recant_mir::lower::lower(&p).expect("lowers");
    Costed::new(name.to_string(), m, None)
}

fn load_example(id: &str) -> Costed {
    native(id, &root().join(id))
        .expect("readable")
        .expect("compiles")
}

fn proc_idx(c: &Costed, prefix: &str) -> usize {
    let tag = format!("{prefix}___");
    c.module
        .procs
        .iter()
        .position(|p| p.name == prefix || p.name.starts_with(&tag))
        .expect(prefix)
}

#[test]
fn negated_equality_bounds_walk_and_rejects_inverted_guards() {
    let fns = load_example("spec/lang/examples/scoped/recursive_fns.rc");
    for name in ["walk", "tri"] {
        let idx = proc_idx(&fns, name);
        let w = &fns.costs.procs[idx];
        assert!(w.is_ok(), "{name}: {w:?}");
        for dir in [Dir::Forward, Dir::Backward] {
            assert!(
                worst_in(&fns.module, &fns.costs, Some(idx), dir).is_ok(),
                "{name} {dir:?}"
            );
        }
    }
    let base_heavy = "k a\n\nprocedure r\n  if k != 0 then\n    k -= 1;\n    call r;\n    k += 1\n  else\n    a += 1;\n    a += 1;\n    a += 1;\n    a += 1\n  fi k != 0\n\nprocedure main\n  call r\n";
    let cb = costed_src("neg_base_heavy", base_heavy);
    let want = 2 * ((1u64 << 32) - 1) + 4;
    for dir in [Dir::Forward, Dir::Backward] {
        let w = worst_in(&cb.module, &cb.costs, Some(0), dir).expect("bounded");
        assert_eq!(w.0[0], want, "{dir:?}: {w:?}");
    }
    for (dir, start) in [(Dir::Forward, [3, 0]), (Dir::Backward, [3, 4])] {
        let (n, e, done) = run(&cb, dir, &start, 6);
        assert!(done && n == 4 && e.0[0] == 10, "{dir:?}: {n} {e:?}");
    }
    let inverted = "k a\n\nprocedure r\n  if k != 0 then\n    skip\n  else\n    k -= 1;\n    call r;\n    k += 1\n  fi k != 0\n\nprocedure main\n  call r\n";
    let cinv = costed_src("neg_inverted", inverted);
    refused(&cinv, "neg_inverted", Refused::Guard);
    let both_arms = "k a\n\nprocedure r\n  if k != 0 then\n    k -= 1;\n    call r;\n    k += 1\n  else\n    k -= 1;\n    call r;\n    k += 1\n  fi k != 0\n\nprocedure main\n  call r\n";
    let cboth = costed_src("neg_both_arms", both_arms);
    refused(&cboth, "neg_both_arms", Refused::Guard);
    for fuel in [8, 16] {
        let (n, _, done) = run(&cboth, Dir::Forward, &[0, 0], fuel);
        assert!(!done && n == fuel as usize - 1, "{n} at fuel {fuel}");
    }
}

#[test]
fn window_guards_bound_framed_examples_and_tighten_sum() {
    let frames = load_example("spec/lang/examples/scoped/recursive_frames.rc");
    let sum = proc_idx(&frames, "sum");
    let w_sum = frames.costs.procs[sum].clone().expect("sum bounded");
    let w_sum_fwd = Events([448, 0, 320, 0, 128, 1283, 0]);
    assert_eq!(w_sum, Events([451, 0, 323, 0, 129, 1289, 0]));
    assert_eq!(
        worst_in(&frames.module, &frames.costs, Some(sum), Dir::Forward),
        Ok(w_sum_fwd)
    );
    assert_eq!(
        worst_in(&frames.module, &frames.costs, Some(sum), Dir::Backward),
        Ok(w_sum)
    );
    for (n_in, expect_done) in [(64u32, true), (65, false)] {
        let mut words = vec![0u32; frames.module.vars.len() + 64];
        words[0] = n_in;
        let state = State::flat(frames.module.vars.len(), &words).expect("store");
        let m = measure(&frames, Dir::Forward, state, 70, 4);
        assert_eq!(m.end.is_some(), expect_done, "sum n={n_in}");
        let acts: Vec<Events> = m
            .activations
            .iter()
            .filter_map(|(p, e)| (*p == Some(sum)).then_some(*e))
            .collect();
        for e in &acts {
            assert!(e.within(w_sum), "sum n={n_in}: {e:?} vs {w_sum:?}");
        }
        if expect_done {
            assert_eq!(acts.len(), 130);
            assert!(
                acts.contains(&w_sum_fwd),
                "sum n=64 attains 65 completing activations"
            );
        }
    }

    let params = load_example("spec/lang/examples/scoped/recursive_params.rc");
    let tri = proc_idx(&params, "tri");
    let w_tri = params.costs.procs[tri].clone().expect("tri bounded");
    assert_eq!((w_tri.0[0], w_tri.0[4]), (451, 129), "{w_tri:?}");
    for (dir, want) in [(Dir::Forward, (448, 128)), (Dir::Backward, (451, 129))] {
        let w = worst_in(&params.module, &params.costs, Some(tri), dir).expect("tri dir");
        assert_eq!((w.0[0], w.0[4]), want, "{dir:?}: {w:?}");
    }
    for (n_in, expect_done) in [(64u32, true), (65, false)] {
        let mut words = vec![0u32; params.module.vars.len() + 64];
        words[0] = n_in;
        let state = State::flat(params.module.vars.len(), &words).expect("store");
        let m = measure(&params, Dir::Forward, state, 70, 4);
        assert_eq!(m.end.is_some(), expect_done, "tri n={n_in}");
        let acts: Vec<Events> = m
            .activations
            .iter()
            .filter_map(|(p, e)| (*p == Some(tri)).then_some(*e))
            .collect();
        for e in &acts {
            assert!(e.within(w_tri), "tri n={n_in}: {e:?} vs {w_tri:?}");
        }
        if expect_done {
            assert_eq!(acts.len(), 130);
            assert!(
                acts.iter().any(|e| e.0[0] == 448 && e.0[4] == 128),
                "tri n=64 attains 65 activations"
            );
        }
    }

    let slices = load_example("spec/lang/examples/scoped/slice_fns.rc");
    let rank = proc_idx(&slices, "rank");
    let w_rank = slices.costs.procs[rank].clone().expect("rank bounded");
    let w_main = slices.costs.main.clone().expect("slice_fns main bounded");
    assert_eq!(w_rank.0[4], 165, "{w_rank:?}");
    for p in [Some(rank), None] {
        for dir in [Dir::Forward, Dir::Backward] {
            assert!(
                worst_in(&slices.module, &slices.costs, p, dir).is_ok(),
                "slice_fns {p:?} {dir:?}"
            );
        }
    }
    let mut words = vec![0u32; slices.module.vars.len() + 72];
    words[0] = 8;
    words[4] = 8;
    for (i, v) in [1, 3, 5, 7, 9, 11, 13, 15].into_iter().enumerate() {
        words[slices.module.vars.len() + i] = v;
    }
    let state = State::flat(slices.module.vars.len(), &words).expect("store");
    let m = measure(&slices, Dir::Forward, state, 8, 4);
    assert!(m.end.is_some());
    let main_ev = m.activations.last().expect("main").1;
    assert!(main_ev.within(w_main), "{main_ev:?} vs {w_main:?}");
}

#[test]
fn window_guard_stopped_last_activation_stays_sound() {
    let src = "n k a\n\nprocedure r\n  if n == 0 then\n    skip\n  else\n    a += 1; a += 1; a += 1; a += 1; a += 1;\n    a += 1; a += 1; a += 1; a += 1; a += 1;\n    n -= 1;\n    assert k < 4;\n    k += 1;\n    call r;\n    k -= 1;\n    assert k < 4;\n    n += 1\n  fi n == 0\n\nprocedure main\n  call r\n";
    let c = costed_src("win_stop_last", src);
    let fwd = worst_in(&c.module, &c.costs, Some(0), Dir::Forward).expect("fwd");
    let bwd = worst_in(&c.module, &c.costs, Some(0), Dir::Backward).expect("bwd");
    assert_eq!(fwd.0[0], 63, "{fwd:?}");
    assert_eq!(bwd.0[0], 57, "{bwd:?}");
    let (n, e, done) = run(&c, Dir::Forward, &[10, 0, 0], 10);
    assert!(!done && n == 5 && e.0[0] == 59, "{n} {e:?}");
    assert!(e.within(fwd), "{e:?} vs {fwd:?}");
}

#[test]
fn window_guard_near_misses_wrap_and_zero_step_are_refused() {
    let wrap = "k a\n\nprocedure r\n  if k < 4294967295 then\n    k += 2;\n    call r;\n    k -= 2\n  else\n    skip\n  fi k < 4294967295\n\nprocedure main\n  call r\n";
    let zero = "k a\n\nprocedure r\n  if k < 10 then\n    a += 1;\n    call r\n  else\n    skip\n  fi k < 10\n\nprocedure main\n  call r\n";
    let wrong_arm = "k a\n\nprocedure r\n  if k < 10 then\n    skip\n  else\n    k += 16;\n    call r;\n    k -= 16\n  fi k < 10\n\nprocedure main\n  call r\n";
    for (name, src, start, why) in [
        ("win_wrap", wrap, [4_294_967_294u32, 0], Refused::Step),
        ("win_zero", zero, [0, 0], Refused::Step),
        ("win_wrong_arm", wrong_arm, [10, 0], Refused::Guard),
    ] {
        let c = costed_src(name, src);
        refused(&c, name, why);
        for fuel in [8, 16] {
            let (n, _, done) = run(&c, Dir::Forward, &start, fuel);
            assert!(!done && n == fuel as usize - 1, "{name}: {n}/{fuel}");
        }
    }
    let dec = "k a\n\nprocedure r\n  if k < 10 then\n    k -= 3;\n    call r;\n    k += 3\n  else\n    skip\n  fi k < 10\n\nprocedure main\n  call r\n";
    let cdec = costed_src("win_dec", dec);
    for dir in [Dir::Forward, Dir::Backward] {
        let w = worst_in(&cdec.module, &cdec.costs, Some(0), dir).expect("bounded");
        assert_eq!(w.0[0], 8, "{dir:?}: {w:?}");
        let (n, e, done) = run(&cdec, dir, &[9, 0], 8);
        assert!(done && n == 5 && e.0[0] == 8, "{dir:?}: {n} {e:?}");
    }
}
