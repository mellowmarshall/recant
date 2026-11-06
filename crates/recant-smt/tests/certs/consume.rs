//! The consuming contract (#263, `recant_lift::consume`) on the trusted
//! side: the whole ChaCha quarter round (`kernels::qr`) and the third
//! fixture's bijection (`outputs::swap_add`) are certified as `x → f(x)`
//! (the structural check, `lift-sim` and the whole-program `lift`
//! certificate); the fixture's near misses, lifted under the copy
//! contract, are certified under it; a wrong output map, a store with an
//! ancilla or an output variable, and a word held twice are refused; and
//! the consuming claim stated for a program that gives its inputs back is
//! refuted.

use crate::support::{demangled, ir, prove, z3};
use recant_lift::{Contract, Lifted};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_struct, sim_lift};

/// The third fixture's source (`crates/recant-lift-kernels/src/outputs.rs`).
const OUTPUTS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/outputs.rs"
);

/// Its IR, compiled once per test binary as the crate `outputs`.
fn outputs_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| ir::compile_crate(OUTPUTS, "outputs", 0))
}

/// The symbol of the Rust path `path` in `text`.
fn symbol(text: &str, path: &str) -> String {
    llvm_ir::defines(text)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

/// The LLVM reading and the lifted program of `path` in `text`, under
/// the contract the lifter chooses (`copy`: the copy contract always).
fn both(text: &str, path: &str, copy: bool) -> (Func, Lifted) {
    let sym = symbol(text, path);
    let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = match copy {
        true => recant_lift::lift_copy(text, &sym),
        false => recant_lift::lift(text, &sym),
    };
    (f, l.unwrap_or_else(|e| panic!("{path}: {e}")))
}

/// The three lift certificates of `l` against `f`.
fn certificates(f: &Func, l: &Lifted, what: &str) -> Vec<Certificate> {
    let c = l.checked().expect("checked");
    vec![
        lift_struct::certificate(f, l, what).unwrap_or_else(|e| panic!("{e}")),
        sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}")),
        cert_lift::lift(f, &c, &Io::of(l), what).unwrap_or_else(|e| panic!("{what}: {e}")),
    ]
}

/// The kernels and fixture functions of this file: path, IR, and the
/// contract the lifter must choose.
fn cases() -> Vec<(&'static str, &'static str, Contract)> {
    vec![
        ("kernels::qr", ir::ir(), Contract::Consume),
        ("outputs::swap_add", outputs_ir(), Contract::Consume),
        ("outputs::drop_bits", outputs_ir(), Contract::Copy),
        ("outputs::three_to_two", outputs_ir(), Contract::Copy),
        ("outputs::twice", outputs_ir(), Contract::Copy),
    ]
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn consuming_lifts_and_their_near_misses_are_certified() {
    let z3 = z3();
    for (path, text, contract) in cases() {
        let (f, l) = both(text, path, false);
        assert_eq!(l.contract, contract, "{path}");
        for c in certificates(&f, &l, path) {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{path}: {e}"));
            println!("{path} {:?}: {:?} in {:.2} s", c.claim, v.outcome, v.secs);
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{path} {:?}: {:?}",
                c.claim,
                v.outcome
            );
        }
    }
}

/// The consuming claim stated for the copy-lifted round (its inputs come
/// back, so they are not 0 at the end) is refuted, by `lift-sim` and by
/// the whole-program certificate.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_consuming_claim_of_a_copy_program_is_refuted() {
    let z3 = z3();
    let (f, mut l) = both(ir::ir(), "kernels::qr", true);
    l.contract = Contract::Consume;
    let c = l.checked().expect("checked");
    let whole = cert_lift::lift(&f, &c, &Io::of(&l), "qr copy as consume").expect("built");
    let sim = sim_lift::lift(&f, &l, "qr copy as consume").expect("built");
    for cert in [whole, sim] {
        let v = prove(&z3, &cert).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{:?}: {:?}",
            cert.claim,
            v.outcome
        );
    }
}

/// Near misses of the consuming contract in the structural check.
#[test]
fn near_misses_of_the_consuming_contract_are_refused() {
    let refused = |f: &Func, l: &Lifted, want: &str| {
        let e = lift_struct::check(f, l).expect_err("refused");
        assert!(e.contains(want), "{e}");
    };
    // the output map swapped
    let (f, l) = both(ir::ir(), "kernels::qr", false);
    lift_struct::check(&f, &l).expect("the round passes");
    let mut swapped = l.clone();
    swapped.outputs.swap(0, 1);
    refused(&f, &swapped, "is not read from");
    // a word held twice
    let mut twice = l.clone();
    twice.outputs[1] = 0;
    refused(&f, &twice, "is not read from");
    // the copy-lifted round stated consuming: its store has outputs
    let (f, mut copy) = both(ir::ir(), "kernels::qr", true);
    copy.contract = Contract::Consume;
    copy.outputs = vec![0, 1, 2, 3];
    assert!(lift_struct::check(&f, &copy).is_err());
    // three words to two (no ancilla, every update in place) stated
    // consuming, with its outputs' variables named as inputs
    let (f, mut three) = both(outputs_ir(), "outputs::three_to_two", true);
    three.contract = Contract::Consume;
    three.outputs = vec![0, 1];
    assert!(lift_struct::check(&f, &three).is_err());
    // the consuming swap_add stated as the copy contract
    let (f, mut swap) = both(outputs_ir(), "outputs::swap_add", false);
    swap.contract = Contract::Copy;
    refused(&f, &swap, "output");
}
