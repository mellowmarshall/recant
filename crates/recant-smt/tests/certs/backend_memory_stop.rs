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
        "{}\n\nprocedure main\n  wake v0;\n  v29 += 1\n",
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
        "{}\n\nprocedure main\n  park v0;\n  v29 += v0;\n  v29 += 1\n",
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
