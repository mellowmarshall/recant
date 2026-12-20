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
use crate::target32::target32_ir::KERNELS32;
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
    IR.get_or_init(|| ir::compile_crate_host(OUTPUTS, "outputs", 0))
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

/// The kernels IR for both the host (`x86_64`) and RV32IM (`KERNELS32`).
fn qr_irs() -> [(&'static str, &'static str); 2] {
    [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)]
}

/// The kernels and fixture functions of this file: target label, path, IR,
/// and the contract the lifter must choose.
fn cases() -> Vec<(&'static str, &'static str, &'static str, Contract)> {
    vec![
        ("x86_64", "kernels::qr", ir::ir_host(), Contract::Consume),
        ("rv32im", "kernels::qr", KERNELS32, Contract::Consume),
        (
            "x86_64",
            "outputs::swap_add",
            outputs_ir(),
            Contract::Consume,
        ),
        ("x86_64", "outputs::drop_bits", outputs_ir(), Contract::Copy),
        (
            "x86_64",
            "outputs::three_to_two",
            outputs_ir(),
            Contract::Copy,
        ),
        ("x86_64", "outputs::twice", outputs_ir(), Contract::Copy),
    ]
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn consuming_lifts_and_their_near_misses_are_certified() {
    let z3 = z3();
    for (tag, path, text, contract) in cases() {
        let label = format!("{path} ({tag})");
        let (f, l) = both(text, path, false);
        assert_eq!(l.contract, contract, "{label}");
        for c in certificates(&f, &l, &label) {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{label}: {e}"));
            println!("{label} {:?}: {:?} in {:.2} s", c.claim, v.outcome, v.secs);
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{label} {:?}: {:?}",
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
    for (tag, text) in qr_irs() {
        let label = format!("qr copy as consume ({tag})");
        let (f, mut l) = both(text, "kernels::qr", true);
        l.contract = Contract::Consume;
        let c = l.checked().expect("checked");
        let whole = cert_lift::lift(&f, &c, &Io::of(&l), &label).expect("built");
        let sim = sim_lift::lift(&f, &l, &label).expect("built");
        for cert in [whole, sim] {
            let v = prove(&z3, &cert).expect("ran");
            assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{label} {:?}: {:?}",
                cert.claim,
                v.outcome
            );
        }
    }
}

/// Near misses of the consuming contract in the structural check.
#[test]
fn near_misses_of_the_consuming_contract_are_refused() {
    let refused = |f: &Func, l: &Lifted, want: &str| {
        let e = lift_struct::check(f, l).expect_err("refused");
        assert!(e.contains(want), "{e}");
    };
    for (_tag, text) in qr_irs() {
        let (f, l) = both(text, "kernels::qr", false);
        lift_struct::check(&f, &l).expect("the round passes");
        let mut swapped = l.clone();
        swapped.outputs.swap(0, 1);
        refused(&f, &swapped, "is not read from");
        let mut twice = l.clone();
        twice.outputs[1] = 0;
        refused(&f, &twice, "is not read from");
        let (f, mut copy) = both(text, "kernels::qr", true);
        copy.contract = Contract::Consume;
        copy.outputs = vec![0, 1, 2, 3];
        assert!(lift_struct::check(&f, &copy).is_err());
    }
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

/// `l`, lifted under the copy contract with `k` result words, as its
/// compute half alone (`C`, with no copy and no uncompute half, the store
/// cut to the inputs) stated consuming with the output map `outputs`: a
/// program the lifter never emits, built to reach the checks after the
/// walk.
fn c_alone(l: &Lifted, outputs: Vec<usize>) -> Lifted {
    let mut c = l.clone();
    let k = l.outputs.len();
    let body = &mut c.program.procs[0].body;
    body.truncate((body.len() - k) / 2);
    c.program.vars.truncate(l.inputs.len());
    c.module = recant_mir::lower::lower(&c.program).expect("lowers");
    c.contract = Contract::Consume;
    c.outputs = outputs;
    c
}

/// The checks after the structural walk, each reached by its own near
/// miss: a word held twice, a store larger than the inputs, and a copy
/// program whose outputs are not the variables after the inputs in order.
#[test]
fn near_misses_after_the_walk_are_refused() {
    let refused = |f: &Func, l: &Lifted, want: &str| {
        let e = lift_struct::check(f, l).expect_err("refused");
        assert!(e.contains(want), "{want:?} not in {e:?}");
    };
    // `twice` as `C` alone (`a + b` updates `b` in place), `c` named for
    // words 1 and 2
    let (f, twice) = both(outputs_ir(), "outputs::twice", false);
    assert_eq!(twice.contract, Contract::Copy);
    refused(
        &f,
        &c_alone(&twice, vec![1, 2, 2]),
        "`in2_c` holds two result words",
    );
    for (_tag, text) in qr_irs() {
        let (f, qr) = both(text, "kernels::qr", false);
        let mut spare = qr.clone();
        let mut extra = spare.program.vars[0].clone();
        extra.text = "spare".to_string();
        spare.program.vars.push(extra);
        spare.module = recant_mir::lower::lower(&spare.program).expect("lowers");
        refused(&f, &spare, "store is 5 variables, not its 4 inputs");
    }
    // `drop_bits` (copy) with its two outputs swapped
    let (f, drop) = both(outputs_ir(), "outputs::drop_bits", false);
    let mut swapped = drop.clone();
    swapped.outputs = vec![3, 2];
    refused(&f, &swapped, "the outputs [3, 2] are not variables [2, 3]");
}

/// The output-map rule (`cert_lift::io_rule`) holds for both lift
/// certificates: the copy-lifted round stated consuming with eight
/// "outputs" (its four outputs, then its four inputs) is refused by
/// `lift-sim` as by the whole-program certificate and the structural
/// check (the review's probe: `lift-sim` proved it), and an output past
/// the store is refused, not a panic.
#[test]
fn output_maps_outside_the_rule_are_refused_by_both_certificates() {
    let cases = [
        (
            Contract::Consume,
            vec![4, 5, 6, 7, 0, 1, 2, 3],
            "-> 8 words",
        ),
        (
            Contract::Copy,
            vec![4, 5, 6, 99],
            "are not distinct among variables 4..8",
        ),
        (
            Contract::Consume,
            vec![0, 1, 2, 99],
            "are not distinct among variables 0..8",
        ),
        (Contract::Copy, vec![4, 5, 6, 6], "are not distinct"),
        (
            Contract::Copy,
            vec![0, 5, 6, 7],
            "are not distinct among variables 4..8",
        ),
    ];
    for (tag, text) in qr_irs() {
        let (f, qr) = both(text, "kernels::qr", true);
        for (contract, outputs, want) in &cases {
            let mut l = qr.clone();
            l.contract = *contract;
            l.outputs = outputs.clone();
            let c = l.checked().expect("checked");
            let sim = sim_lift::lift(&f, &l, "probe").expect_err("lift-sim refuses");
            let whole = cert_lift::lift(&f, &c, &Io::of(&l), "probe").expect_err("lift refuses");
            for e in [sim.to_string(), whole.to_string()] {
                assert!(e.contains(want), "{tag} {outputs:?}: {want:?} not in {e:?}");
            }
            assert!(lift_struct::check(&f, &l).is_err(), "{tag} {outputs:?}");
        }
    }
}
