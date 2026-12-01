//! Results written through `&mut` scalars (#51) on the trusted side: the
//! fixture `recant-lift-kernels/src/scalars.rs` compiled by rustc for
//! RV32IM (write-only out-parameters with `ret void` and beside a
//! returned word, read-modify-writes of `u32`, `u16`, `i16` and `u8`, two
//! `noalias` parameters at once). The checker reads each kernel on its
//! own (`recant_smt::llvm_mem`, `recant_smt::llvm_ptr_use`) and refuses
//! each one-line near miss by name; every kernel's `lift-struct`, whole-run
//! `lift`, `lift-mem`, `backend-back`, `backend-sim` and `backend-back-sim`
//! certificates, and the whole-run `backend` of each kernel without a
//! division, are built the same twice; the IR mutants, read by both, are
//! refused by `lift-struct` against the original's reading. On live Z3
//! every certificate proves from a cold cache that a guard removes when
//! the test ends, and the whole-run `lift` of a mutant against the
//! original's reading is refuted (the negative control).
//!
//! The whole-run forward `backend` of `divmod10` and `fletcher16_byte` is
//! left out: their divisions' PISA-T lowerings (#366) leave that one query
//! undecided at the attempt limit (`sat, unknown` at 100M), while its
//! simulation form `backend-sim` proves (0.47M and 14k).

#[path = "../../../recant-lift/tests/support/mut_scalars_ir.rs"]
mod mut_scalars_ir;

use crate::aes_round_expand::Cold;
use crate::support::{ir, z3};
use mut_scalars_ir::{KERNELS, MUTANTS, NEAR_MISSES, SOURCE, STEP_NEAR_MISSES, edit, sym};
use recant_backend::compile_mem;
use recant_lift::Lifted;
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_mem, lift_struct, sim_backend, solver};

/// The fixture's RV32IM IR, compiled once per test binary.
fn scalars_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate_default(SOURCE, "scalars", 0))
}

/// The checker's reading and the lifted program of `scalars::<name>` in `ir`.
fn both(ir: &str, name: &str) -> (Func, Lifted) {
    let s = sym(ir, name);
    let f = llvm_ir::read(ir, &s).unwrap_or_else(|e| panic!("checker: {name}: {e}"));
    let l = recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("lifter: {name}: {e}"));
    (f, l)
}

/// Each near miss is refused by the checker, naming the words given.
#[test]
fn mut_scalar_near_misses_are_refused_by_the_checker_by_name() {
    let ir = scalars_ir();
    for (what, name, change, names) in NEAR_MISSES {
        let bad = edit(ir, name, change);
        let msg = match llvm_ir::read(&bad, &sym(ir, name)) {
            Err(e) => e,
            Ok(_) => panic!("{what}: read"),
        };
        for n in names {
            assert!(msg.contains(n), "{what}: `{n}` in `{msg}`");
        }
    }
}

/// A `readonly` or `writeonly` parameter reached through a
/// `getelementptr` step is refused by the checker by name; the step alone
/// is read.
#[test]
fn promises_are_kept_through_steps_in_the_checker() {
    let ir = scalars_ir();
    for (name, step, promise, want) in STEP_NEAR_MISSES {
        let stepped = edit(ir, name, step);
        llvm_ir::read(&stepped, &sym(ir, name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        match llvm_ir::read(&edit(&stepped, name, promise), &sym(ir, name)) {
            Err(e) => assert!(e.contains(want), "`{want}` in `{e}`"),
            Ok(_) => panic!("{name}: read"),
        }
    }
}

/// The kernels with a division, whose whole-run `backend` is left out.
const DIVIDES: [&str; 2] = ["divmod10", "fletcher16_byte"];

/// The certificates of `scalars::<name>`, by kind: `lift-struct`, the
/// whole-run `lift`, `lift-mem`, and the wrapped program's `backend`
/// (not of [`DIVIDES`]), `backend-back`, `backend-sim` and
/// `backend-back-sim`.
fn certificates(ir: &str, name: &str) -> Vec<(&'static str, Certificate)> {
    let (f, l) = both(ir, name);
    let what = format!("scalars::{name}");
    let c = l.checked().expect("checked");
    let w = l.memory.as_ref().expect("the data memory");
    let wc = recant_mir::wf::check(&w.module).expect("checked");
    let p = compile_mem(&wc, w.msize()).expect("compiles");
    let fail = |e: String| -> Certificate { panic!("{what}: {e}") };
    let mut out = vec![
        (
            "lift-struct",
            lift_struct::certificate(&f, &l, &what).unwrap_or_else(|e| fail(e.to_string())),
        ),
        (
            "lift",
            cert_lift::lift(&f, &c, &Io::of(&l), &what).unwrap_or_else(|e| fail(format!("{e:?}"))),
        ),
        (
            "lift-mem",
            lift_mem::wrapper(&f, &l, &what).unwrap_or_else(|e| fail(format!("{e:?}"))),
        ),
        (
            "backend-back",
            backend_back(&p, &what).unwrap_or_else(|e| fail(e.to_string())),
        ),
        (
            "backend-sim",
            sim_backend::backend(&wc, &p, &what).unwrap_or_else(|e| fail(e.to_string())),
        ),
        (
            "backend-back-sim",
            sim_backend::backend_back(&wc, &p, &what).unwrap_or_else(|e| fail(e.to_string())),
        ),
    ];
    if !DIVIDES.contains(&name) {
        let b = backend(&wc, &p, &what).unwrap_or_else(|e| fail(e.to_string()));
        out.push(("backend", b));
    }
    out
}

/// Every kernel's certificates are built, twice to the same text: 40 in
/// all (seven each, six of each kernel that divides).
#[test]
fn mut_scalar_certificates_are_built_the_same_twice() {
    let ir = scalars_ir();
    let mut n = 0;
    for name in KERNELS {
        let (a, b) = (certificates(ir, name), certificates(ir, name));
        n += a.len();
        for ((k, x), (_, y)) in a.iter().zip(&b) {
            assert_eq!(x.query, y.query, "{name} {k}");
            assert_eq!(x.lemmas.len(), y.lemmas.len(), "{name} {k}");
        }
    }
    assert_eq!(n, 40);
}

/// Each IR mutant's lift, checked against the original's reading, is
/// refused by `lift-struct` (its program is not the reading's).
#[test]
fn mut_scalar_mutants_are_refused_by_lift_struct() {
    let ir = scalars_ir();
    for (name, change) in MUTANTS {
        let (f, _) = both(ir, name);
        let (_, bad) = both(&edit(ir, name, change), name);
        let what = format!("scalars::{name}");
        assert!(
            lift_struct::certificate(&f, &bad, &what).is_err(),
            "{name}: the mutant `{}` passed lift-struct",
            change.1
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn mut_scalar_certificates_prove_with_z3() {
    let ir = scalars_ir();
    let cold = Cold(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("mut-scalars-cache-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&cold.0);
    let cache = Cache::at(&cold.0, &solver::pin());
    let z3 = z3();
    let certs: Vec<(String, Certificate)> = KERNELS
        .iter()
        .flat_map(|name| {
            certificates(ir, name)
                .into_iter()
                .map(move |(kind, c)| (format!("scalars::{name} {kind}"), c))
        })
        .collect();
    let verdicts = recant_smt::cert_par::each(&certs, |(_, c)| {
        cert::prove_in(&z3, &cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
    });
    for ((what, c), v) in certs.iter().zip(&verdicts) {
        println!(
            "{what} ({} bytes, {} lemmas): {:?} in {:.3} s, rlimit {}",
            c.query.len(),
            c.lemmas.len(),
            v.outcome,
            v.secs,
            v.rlimit
        );
    }
    for ((what, _), v) in certs.iter().zip(&verdicts) {
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{what}: {:?}",
            v.outcome
        );
    }
    // the negative control: the whole-run `lift` of the mutant `n / 9`
    // against the reading of `n / 10`
    let (name, change) = MUTANTS[0];
    let (f, _) = both(ir, name);
    let (_, bad) = both(&edit(ir, name, change), name);
    let c = bad.checked().expect("checked");
    let w = cert_lift::lift(&f, &c, &Io::of(&bad), "scalars::divmod10 (mutant)")
        .unwrap_or_else(|e| panic!("{e:?}"));
    let v = cert::prove_in(&z3, &cache, &w, solver::ATTEMPT_RLIMIT).expect("the solver runs");
    println!(
        "scalars::divmod10 mutant lift: {:?} in {:.3} s, rlimit {}",
        v.outcome, v.secs, v.rlimit
    );
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}
