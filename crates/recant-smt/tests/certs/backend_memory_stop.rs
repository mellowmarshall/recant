//! The state at a stop in the whole-run backend certificates (#345): where
//! the R-MIR run stops, the PISA-T run must stop at the trap for its code
//! with the state before the stopping statement (`backend_cert`'s claims,
//! `rmir::Run::sites`). Each near miss changes no stop code, only the
//! machine at the stop.
//!
//! - #334's near misses, refuted by the forward `backend`: `a += 1` moved
//!   above `wake b`, above `wake a`, above `a += b` with b parked, above a
//!   call whose callee stops; a frame variable's update moved above a
//!   stopping `wake` in a 30-variable layout; `v29 += 1` moved above
//!   `v29 += v0` (v0 parked), a stop in a statement that swaps v29's
//!   frame word out.
//! - Backward, refuted by `backend backward` while the forward claim still
//!   proves: `park b; a += 1` with `a += 1` moved below the `PARK` (a
//!   backward run meets the `PARK`, a `WAKE` of a live b, before it undoes
//!   `a += 1`), and the same with `park b` in a callee (a stop inside an
//!   `uncall`ed callee).
//! - Forward, `a += 1` moved above the whole call sequence of a call whose
//!   callee always stops (#334's own near miss exchanges two lines, so it
//!   also moves the call's link setup).
//! - A callee that stops after its first statement, called twice: the
//!   state at the stop is the callee's own; `a += 5` moved above the
//!   second call is refuted by `backend`.
//! - Backward, `a += 1; a += b; wake b` with the first two statements'
//!   code exchanged: refuted by `backend backward`, the forward claim
//!   proves.
//! - `backend-back`: a `BURN` that no `burn` statement made (a temporary
//!   holding 0, after `park b`): a backward `THorizon` counts only at a
//!   `burn` statement's own `BURN`.

use crate::backend_memory_near::{changed, outcome, refuted};
use crate::backend_memory_sim_near::{parsed, swapped};
use recant_backend::{Compiled, compile};
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert::{backend, backend_back, backend_backward};
use recant_smt::cert::Outcome;

/// The real program proves the three whole-run claims.
fn real(c: &Checked, p: &Compiled, what: &str) {
    let certs = [
        backend(c, p, what),
        backend_backward(c, p, what),
        backend_back(p, what),
    ];
    for cert in certs {
        let cert = cert.expect("built");
        assert_eq!(
            outcome(&cert),
            Outcome::Proved,
            "{}: the real code",
            cert.name
        );
    }
}

/// The code of `c`, and that code with the lines `a` and `b` exchanged.
fn moved(c: &Checked, a: &str, b: &str) -> (Compiled, Compiled) {
    let p = compile(c).expect("compiles");
    let n = changed(&p, &|x| swapped(x, a, b));
    (p, n)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_stop_state_near_misses_of_334_are_refuted_by_the_whole_run_backend() {
    for (src, a, b, what) in [
        (
            "a b\nprocedure main\n  wake b;\n  a += 1",
            "WAKE r2",
            "ADDI r1, 1",
            "above wake b",
        ),
        (
            "a b\nprocedure main\n  wake a;\n  a += 1",
            "WAKE r1",
            "ADDI r1, 1",
            "above wake a",
        ),
        (
            "a b\nprocedure main\n  park b;\n  a += b;\n  a += 1",
            "ADD r1, r2",
            "ADDI r1, 1",
            "above a += b, b parked",
        ),
        (
            "a b\nprocedure f\n  wake b\nprocedure main\n  call f;\n  a += 1",
            "ADDI r31, p0_entry - main_c0",
            "ADDI r1, 1",
            "above a call that stops",
        ),
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let (p, n) = moved(&c, a, b);
        real(&c, &p, what);
        refuted(&backend(&c, &n, &format!("near: {what}")).expect("built"));
    }
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    // a frame variable (v29, data word 9) updated above a stopping wake
    let src = format!(
        "{}\n\nprocedure main\n  wake v0;\n  v29 += 1;\n  v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let up = |a: &str| {
        let wake = "    WAKE r1\n";
        let upd = "    XORI r29, 9\n    EXCH r23, [r29]\n    ADDI r23, 1\n    EXCH r23, [r29]\n    XORI r29, 9\n";
        assert!(a.contains(wake) && a.contains(upd), "{a}");
        a.replace(upd, "").replace(wake, &format!("{upd}{wake}"))
    };
    real(&c, &p, "frame update above wake");
    refuted(&backend(&c, &changed(&p, &up), "near: frame update above wake").expect("built"));
    // the stop in a statement that swaps v29's frame word out
    let src = format!(
        "{}\n\nprocedure main\n  park v0;\n  v29 += v0;\n  v29 += 1;\n  v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let (p, n) = moved(&c, "ADD r23, r1", "ADDI r23, 1");
    real(&c, &p, "update above a swapped-out stop");
    refuted(&backend(&c, &n, "near: update above a swapped-out stop").expect("built"));
}

/// `a += 1` moved above the whole call sequence of `call f; a += 1`,
/// where f always stops: nothing else changes, so only the state at the
/// stop inside the callee (a callee's own sites, under the call's guard)
/// refutes it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn code_moved_above_a_call_whose_callee_stops_is_refuted_by_the_whole_run_backend() {
    let m = parsed("a b\nprocedure f\n  wake b\nprocedure main\n  call f;\n  a += 1");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let n = changed(&p, &above_call);
    real(&c, &p, "call f; a += 1");
    refuted(&backend(&c, &n, "near: above a call, moved alone").expect("built"));
}

/// `a += 1` (`ADDI r1, 1`, after `main_b0_s1:`) moved above the whole call
/// sequence at `main_b0:`.
fn above_call(a: &str) -> String {
    a.replace("main_b0_s1:\n    ADDI r1, 1\n", "main_b0_s1:\n")
        .replace("main_b0:\n", "main_b0:\n    ADDI r1, 1\n")
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn code_moved_below_a_backward_stop_is_refuted_by_the_backward_backend() {
    let below_park = |a: &str| swapped(a, "PARK r2", "ADDI r1, 1");
    let below_call = |a: &str| above_call(a);
    for (src, edit, what) in [
        (
            "a b\nprocedure main\n  park b;\n  a += 1",
            &below_park as &dyn Fn(&str) -> String,
            "below park b",
        ),
        (
            "a b\nprocedure f\n  park b\nprocedure main\n  call f;\n  a += 1",
            &below_call,
            "below a call whose undoing stops",
        ),
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p = compile(&c).expect("compiles");
        let n = changed(&p, edit);
        real(&c, &p, what);
        let name = format!("near: {what}");
        let fwd = backend(&c, &n, &name).expect("built");
        assert_eq!(outcome(&fwd), Outcome::Proved, "{what}: forward");
        refuted(&backend_backward(&c, &n, &name).expect("built"));
    }
}

/// A `BURN r4` (a temporary holding 0) put after `main_b0_s1:` of `park b;
/// a += 1`: the backward run from `HALT` stops with `THorizon` there,
/// though no `burn` statement ran.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_horizon_no_burn_made_is_refuted_by_the_whole_run_backend_back() {
    let m = parsed("a b\nprocedure main\n  park b;\n  a += 1");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let burn = |a: &str| a.replace("main_b0_s1:\n", "main_b0_s1:\n    BURN r4\n");
    real(&c, &p, "park b; a += 1");
    refuted(&backend_back(&changed(&p, &burn), "near: a BURN no burn made").expect("built"));
}

/// `f` stops after its first statement (`b += 1; if b == 2 then wake a
/// else skip fi b == 2`), called twice: the state at the stop is the
/// callee's own (b one more than at the call), not the caller's before the
/// call. `a += 5` moved above the second call is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_stop_after_a_callees_first_statement_holds_the_callees_state() {
    let m = parsed(
        "a b\nprocedure f\n  b += 1;\n  if b == 2 then\n    wake a\n  else\n    skip\n  fi b == 2\nprocedure main\n  call f;\n  a += 3;\n  call f;\n  a += 5",
    );
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let second = |a: &str| {
        a.replace("main_b0_s3:\n    ADDI r1, 5\n", "main_b0_s3:\n")
            .replace(
                "main_b0_s1:\n    ADDI r1, 3\n",
                "main_b0_s1:\n    ADDI r1, 3\n    ADDI r1, 5\n",
            )
    };
    real(&c, &p, "f stops after its first statement");
    refuted(&backend(&c, &changed(&p, &second), "near: above the second call").expect("built"));
}

/// `a += 1; a += b; wake b` with `ADDI r1, 1` and `ADD r1, r2` exchanged.
/// Forward, the stop at `wake b` sees the same `a`. Backward, the undone
/// `wake b` parks b and the undone `a += b` stops: the state before it, in
/// backward order, has `a` as at the start, but the machine has already
/// undone `a += 1`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_backward_stop_holds_the_state_before_its_statement_in_backward_order() {
    let m = parsed("a b\nprocedure main\n  a += 1;\n  a += b;\n  wake b");
    let c = wf::check(&m).expect("checked");
    let (p, n) = moved(&c, "ADDI r1, 1", "ADD r1, r2");
    real(&c, &p, "a += 1; a += b; wake b");
    let name = "near: a += 1 and a += b exchanged";
    assert_eq!(
        outcome(&backend(&c, &n, name).expect("built")),
        Outcome::Proved,
        "forward"
    );
    refuted(&backend_backward(&c, &n, name).expect("built"));
}
