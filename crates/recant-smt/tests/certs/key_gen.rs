//! A constant `i32` call argument (#970) on its real program, the RV32IM
//! IR of the whole `recant-workloads` library's `poly1305::key_gen`,
//! whose call of `chacha20::block_words` passes counter `0`: both readers
//! take the argument and inline it apart (`recant_lift::inline`,
//! `recant_smt::llvm_inline`, no code shared) to the same text, the near
//! misses are refused by name by both, and the certificates are
//! deterministic. On live Z3 `lift-struct`, `lift-mem` and `lift-sim`
//! prove, and the lifted program of the IR with counter `1` is refused
//! against the real IR's reading by `lift-struct` and refuted by
//! `lift-sim`. The whole-run `lift` is
//! refused by name: `rounds`' loop stays a loop (as for
//! `chacha20::block`).
//! A call of `-1` and `42` for parameters `%x` and `%x1` inlines alike.

#[allow(dead_code)]
#[path = "../../../recant-lift/tests/support/key_gen_ir.rs"]
pub(crate) mod key_gen_ir;

#[cfg(feature = "opt-in")]
use crate::support::z3;
#[cfg(feature = "opt-in")]
use key_gen_ir::COUNTER;
#[cfg(feature = "opt-in")]
use recant_lift::Lifted;
#[cfg(feature = "opt-in")]
use recant_smt::cert::{self, Certificate, Outcome};
#[cfg(feature = "opt-in")]
use recant_smt::cert_cache::Cache;
#[cfg(feature = "opt-in")]
use recant_smt::cert_lift::{self, Io};
#[cfg(feature = "opt-in")]
use recant_smt::llvm_ir::{self, Func};
#[cfg(feature = "opt-in")]
use recant_smt::{lift_mem, lift_struct, sim_lift, solver};

#[cfg(feature = "opt-in")]
const NAME: &str = "poly1305::key_gen";

#[cfg(feature = "opt-in")]
fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The two inliners' text of `sym` in `ir`: the same, or both refusals.
#[cfg(feature = "opt-in")]
fn inlined(ir: &str, sym: &str) -> (Result<Vec<String>, String>, Result<Vec<String>, String>) {
    let lifter = recant_lift::inlined(ir, sym).map_err(|(n, e)| format!("line {n}: {e}"));
    (lifter, recant_smt::llvm_inline::inlined(ir, sym))
}

/// The checker's reading and the lifted program of `key_gen` in `ir`.
#[cfg(feature = "opt-in")]
fn both(ir: &str) -> (Func, Lifted) {
    let sym = key_gen_ir::key_gen(ir);
    let f = llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("lifter: {e}"));
    (f, l)
}

/// `lift-struct`, `lift-mem` and `lift-sim` of `l` against `f`.
#[cfg(feature = "opt-in")]
fn certificates(f: &Func, l: &Lifted, name: &str) -> Vec<(&'static str, Certificate)> {
    vec![
        (
            "lift-struct",
            lift_struct::certificate(f, l, name).expect("lift-struct"),
        ),
        ("lift-mem", lift_mem::wrapper(f, l, name).expect("lift-mem")),
        ("lift-sim", sim_lift::lift(f, l, name).expect("lift-sim")),
    ]
}

/// The whole-run `lift` of `l` against `f`: refused, as for
/// `chacha20::block`, since `rounds`' loop stays a loop (`lift-sim` is
/// the certificate of a run with a loop).
#[cfg(feature = "opt-in")]
fn whole_run_is_refused(f: &Func, l: &Lifted) {
    let c = l.checked().expect("checked");
    let e = cert_lift::lift(f, &c, &Io::of(l), NAME).expect_err("a loop");
    let e = format!("{e:?}");
    assert!(
        e.contains("a cycle (a loop) that no cut point breaks"),
        "{e}"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_key_gen_inlines_alike_and_reads_in_both_readers() {
    let ir = ir();
    let sym = key_gen_ir::key_gen(ir);
    let call = key_gen_ir::body(ir, &sym)
        .lines()
        .filter(|l| l.contains(COUNTER))
        .count();
    assert_eq!(call, 1, "one call passes counter 0");
    for s in [sym, key_gen_ir::block_words(ir)] {
        let (lifter, checker) = inlined(ir, &s);
        assert_eq!(lifter, checker, "{s}");
        let text = checker.expect("inlines");
        assert!(!text.iter().any(|l| l.contains("call void @_R")), "{s}");
    }
    let (f, l) = both(ir);
    assert_eq!(f.rets, vec![32; 8], "eight result words");
    assert_eq!(l.outputs.len(), 8);
    whole_run_is_refused(&f, &l);
    let (a, b) = (certificates(&f, &l, NAME), certificates(&f, &l, NAME));
    for ((_, x), (_, y)) in a.iter().zip(&b) {
        assert_eq!(
            x.query, y.query,
            "{:?} {} is deterministic",
            x.claim, x.name
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_key_gen_near_misses_are_refused_by_name_by_both_readers() {
    let ir = ir();
    let sym = key_gen_ir::key_gen(ir);
    for nm in key_gen_ir::near_misses(ir) {
        let e = llvm_ir::read(&nm.ir, &sym).expect_err(nm.what);
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
        let (lifter, checker) = inlined(&nm.ir, &sym);
        for e in [lifter.expect_err(nm.what), checker.expect_err(nm.what)] {
            assert!(e.contains(nm.names), "{} (inliner): {e}", nm.what);
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_a_call_of_minus_one_and_42_for_x_and_x1_inlines_alike() {
    let ir = key_gen_ir::edge_ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let sym = key_gen_ir::symbol(ir, "const_args", "edge", "caller");
    let (lifter, checker) = inlined(ir, &sym);
    assert_eq!(lifter, checker);
    let text = checker.expect("inlines").join("\n");
    assert!(text.contains("%inl.0._0.i3 = sub i32 42, -1"), "{text}");
    assert!(!text.contains("%x"), "no parameter name is left");
    llvm_ir::read(ir, &sym).unwrap_or_else(|e| panic!("checker: {e}"));
}

#[cfg(feature = "opt-in")]
fn live(c: &Certificate) -> cert::Verdict {
    let cache = Cache::standard();
    cert::prove_in(&z3(), &cache, c, solver::ATTEMPT_RLIMIT).expect("the solver runs")
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_key_gen_certificates_prove_with_z3() {
    let (f, l) = both(ir());
    for (label, c) in certificates(&f, &l, NAME) {
        let v = live(&c);
        println!(
            "{NAME} {label} {}: {:?} in {:.3} s, rlimit {}",
            c.name, v.outcome, v.secs, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "{label}: {:?}",
            v.outcome
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_a_counter_mutant_is_refuted_with_z3() {
    let ir = ir();
    let (f, _) = both(ir);
    let mutant = key_gen_ir::edit(ir, &key_gen_ir::key_gen(ir), COUNTER, |l| {
        l.replacen(COUNTER, "i32 noundef 1,", 1)
    });
    let (_, one) = both(&mutant);
    whole_run_is_refused(&f, &one);
    let e = lift_struct::certificate(&f, &one, "counter 1").expect_err("lift-struct refuses");
    println!("{NAME} counter 1 lift-struct: refused: {e}");
    assert!(e.contains("is not") && e.contains("its value"), "{e}");
    for (label, c) in [
        ("lift-mem", lift_mem::wrapper(&f, &one, "counter 1")),
        ("lift-sim", sim_lift::lift(&f, &one, "counter 1")),
    ] {
        let v = live(&c.expect("built"));
        let kind = match v.outcome {
            Outcome::Refuted(_) => "Refuted".to_string(),
            ref o => format!("{o:?}"),
        };
        println!(
            "{NAME} counter 1 {label}: {kind} in {:.3} s, rlimit {}",
            v.secs, v.rlimit
        );
        if label == "lift-sim" {
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{label}: {:?}",
                v.outcome
            );
        }
    }
}
