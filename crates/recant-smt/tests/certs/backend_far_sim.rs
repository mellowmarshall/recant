//! The far forms through the simulation forms, and their cost on a long
//! arm (#396).
//!
//! A 34,000-statement far-form memory program took more than 5 GB in
//! `backend-sim` before the solver (#386 review). Measured on short arms:
//! the forward claim paired each R-MIR stop of a block with every PISA-T
//! stop of its kind, and each stop's guard listed the negation of every
//! earlier one, so the query grew as the square of the arm (400
//! statements: 28 MB); backward, one path started at each stop, and past
//! `pisa::MAX_PATHS` (256) of them the run was refused. Now a
//! statement's stop is paired with the stops in its own code alone, the
//! guards are named, and a start that has not stepped is not counted as a
//! path: both queries grow as the arm (about 1 KB and 1.5 KB a
//! statement).
//!
//! `recant_backend::compile_far` emits a label in the far form though its
//! near pair fits, so a far entry (`main_h2`) and a far jump (`main_n1`)
//! run through both simulation forms in a program of a few hundred
//! statements.

use crate::backend_far_join::program;
use crate::backend_memory_near::{changed, lines, outcome, refuted};
use crate::backend_memory_sim_near::parsed;
use recant_backend::{Compiled, compile_far, compile_mem};
use recant_mir::ir::Module;
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert::{backend as whole, backend_backward};
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{
    backend, backend_back, backend_backward as sim_backward, backend_backward_words, backend_words,
};

/// `if a == 0 then b += 1 else c += 1 (n times) fi b == 1`.
fn long_arm(n: usize) -> Module {
    let fill = vec!["c += 1"; n].join("; ");
    parsed(&program("b += 1", &fill))
}

/// The long arm with its arms swapped (label 1 then has the long arm).
pub fn long_then(n: usize) -> Module {
    let fill = vec!["c += 1"; n].join("; ");
    parsed(&program(&fill, "b += 1"))
}

/// `c` compiled with `msize` words and the label `far` (its `P_sL`) in the
/// far form; `near` must be its near pair's label.
pub fn far(c: &Checked, msize: u32, far: &str, near: &str) -> Compiled {
    let p = compile_far(c, msize, &[far.to_string()].into_iter().collect()).expect("compiles");
    assert!(p.program.labels.contains_key(near), "no {near}");
    p
}

/// The bytes of the simulation queries of `c` compiled with `msize` 1:
/// `backend-sim`, `backend-back-sim` and the backward form (#418).
fn sizes(c: &Checked) -> (usize, usize, usize) {
    let p = compile_mem(c, 1).expect("compiles");
    let f = backend(c, &p, "arm").expect("built").query.len();
    let b = backend_back(c, &p, "arm").expect("built").query.len();
    let r = sim_backward(c, &p, "arm").expect("built").query.len();
    (f, b, r)
}

/// The simulation queries of a memory program grow as its arm: twice the
/// statements, at most 2.5 times the bytes (main: 3.96 times forward, and
/// no backward query past 256 stops). Light: about 0.05 s.
#[test]
fn a_long_arm_s_simulation_queries_grow_as_the_arm() {
    let (m1, m2) = (long_arm(150), long_arm(300));
    let (f1, b1, r1) = sizes(&wf::check(&m1).expect("checked"));
    let (f2, b2, r2) = sizes(&wf::check(&m2).expect("checked"));
    let grows = |a: usize, b: usize| b as f64 / a as f64;
    assert!(grows(f1, f2) < 2.5, "forward {f1} -> {f2}");
    assert!(grows(b1, b2) < 2.5, "backward {b1} -> {b2}");
    assert!(grows(r1, r2) < 2.5, "the backward form {r1} -> {r2}");
    // past 256 stops the backward query is built
    assert!(b2 > 0);
}

/// A far entry and a far jump, with memory and park flags (`msize` 1) and
/// of words alone (`msize` 0), prove both simulation forms and the
/// backward form (#418), with effects and lemmas and by its words (#427);
/// with `msize` 1, the whole-run `backend` forward and backward too. The then arm's
/// `ADDI r2, 1` made `ADDI r2, 2` (b is 2 at the join) is refuted by the
/// simulation's words.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn far_forms_run_through_the_simulation_forms() {
    let cases = [
        (long_arm(300), "main_s2", "main_h2", "far entry"),
        (long_then(300), "main_s1", "main_n1", "far jump"),
    ];
    for (m, s, near, name) in &cases {
        let c = &wf::check(m).expect("checked");
        for msize in [0, 1] {
            let p = far(c, msize, s, near);
            let what = format!("{name}, msize {msize}");
            // the backward form with effects and lemmas and its words form,
            // with memory and of words alone (#427)
            let sim = [
                backend(c, &p, &what),
                backend_back(c, &p, &what),
                sim_backward(c, &p, &what),
                backend_backward_words(c, &p, &what),
            ];
            for cert in sim {
                let cert = cert.expect("built");
                assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
            }
            if msize == 1 {
                let all = [whole(c, &p, &what), backend_backward(c, &p, &what)];
                for cert in all {
                    let cert = cert.expect("built");
                    assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
                }
            }
        }
    }
    let (m, s, near, _) = &cases[0];
    let c = &wf::check(m).expect("checked");
    let p = far(c, 1, s, near);
    let edit = changed(&p, &|a| lines(a, "ADDI r2, 1", "ADDI r2, 2"));
    refuted(&backend_words(c, &edit, "far entry, b += 2").expect("built"));
}
