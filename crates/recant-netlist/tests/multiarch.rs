//! R-MIR through every hardware target, with independent resource expectations.

#[allow(dead_code)]
#[path = "../../recant-cli/tests/common/cli_json.rs"]
mod json;

#[path = "multiarch/signoff.rs"]
mod signoff;

use json::Json;
use recant_mir::ir::Module;
use recant_netlist::equiv::{
    Coverage, EquivMismatch, OpticalEligibility, Target, verify_module, verify_seeded,
};
use recant_netlist::multiarch_report::{MultiArchReport, generate};
use std::num::NonZeroUsize;

fn compile(source: &str) -> Module {
    let program = recant_syntax::parse_checked(source).unwrap();
    recant_mir::lower::lower(&program).unwrap()
}

fn optical_json(report: &MultiArchReport) -> Json {
    json::parse(&report.to_json())
        .field("structural")
        .field("optical")
        .clone()
}

#[test]
fn swap_xor_and_inversion_are_optically_eligible() {
    let m = compile("x y\n\nprocedure main\n  x <=> y;\n  y ^= x;\n  x ^= 3\n");
    let v = verify_module(&m, 2, &[]).unwrap();
    let r = &v.report;
    assert_eq!(r.vectors, 16);
    assert_eq!(r.coverage, Coverage::Exhaustive);
    let c = r.gates.counts;
    assert_eq!((c.not, c.swap, c.cnot, c.total()), (2, 2, 2, 6));
    assert_eq!(r.gates.depth, 3);
    let OpticalEligibility::Eligible(mesh) = &r.optical else {
        panic!("expected affine mesh")
    };
    assert_eq!((mesh.modes, mesh.mzis, mesh.depth), (8, 8, 3));
    assert!(mesh.max_amp_error < 1e-12);
    assert!((1.0 - mesh.min_fidelity).abs() < 1e-12);
    let optical = optical_json(r);
    assert!(optical.field("eligible").as_bool());
    assert_eq!(optical.field("modes").as_i64(), 8);
    assert_eq!(optical.field("mzis").as_i64(), 8);
}

#[test]
fn exact_counts_for_parallel_cnots() {
    let m = compile("a b\n\nprocedure main\n  b ^= a\n");
    let v = verify_module(&m, 2, &[]).unwrap();
    let r = v.report;
    assert!(v.verilog.contains("module main ("));
    assert_eq!(r.gates.verilog_lines, v.verilog.lines().count());
    assert_eq!(r.gates.verilog_modules, 5);
    assert_eq!(
        (r.gates.counts.total(), r.gates.depth, r.gates.ancilla_wires),
        (2, 1, 0)
    );
    for (net, devices, nodes) in [(&r.lal2, 104, 16), (&r.s2lal, 168, 32)] {
        let v = net.verified;
        assert_eq!(
            (v.stages, v.depth, v.cells, v.buffers, v.wires),
            (2, 1, 4, 2, 8)
        );
        assert_eq!(v.transistors, devices);
        assert_eq!(v.phase_histogram, [0, 4, 0, 0]);
        assert!(net.phase_balance_verified());
        assert_eq!(net.switching_nodes, nodes);
        assert_eq!((net.spice_subcircuits, net.spice_instances), (1, 4));
    }
    let doc = json::parse(&r.to_json());
    let counts = doc.field("structural");
    assert_eq!(counts.field("gates").field("cnot").as_i64(), 2);
    for (family, devices) in [("2LAL_dual_rail", 104), ("S2LAL_quad_rail", 168)] {
        let v = counts.field(family);
        assert_eq!(v.field("transistors").as_i64(), devices);
        assert!(v.field("phase_balance_verified").as_bool());
    }
    let md = r.to_markdown();
    assert!(md.contains("| Transistors | — | 104 | 168 | — |"));
    assert!(md.contains("| Switching nodes (analytical proxy) | — | 16 | 32 | — |"));
    assert!(md.contains("| Eligible modes N / MZIs | — | — | — | 8 / 2 |"));
}

#[test]
fn nonlinear_arithmetic_keeps_both_cmos_checks() {
    let m = compile("a b\n\nprocedure main\n  b += a\n");
    let r = generate(&m, 4, &[]).unwrap();
    assert_eq!(r.vectors, 256);
    assert_eq!(r.gates.counts.toffoli, 6);
    assert!(r.lal2.phase_balance_verified() && r.s2lal.phase_balance_verified());
    assert!(r.lal2.verified.depth > 4);
    assert!(r.s2lal.verified.transistors > r.lal2.verified.transistors);
    let OpticalEligibility::Ineligible { reason } = &r.optical else {
        panic!("expected nonlinear exclusion")
    };
    assert!(reason.contains("Toffoli"));
    let optical = optical_json(&r);
    assert!(!optical.field("eligible").as_bool());
    assert_eq!(optical.field("reason").as_str(), reason);
    assert!(r.to_markdown().contains(reason));
}

#[test]
fn controlled_swap_is_nonlinear() {
    let m = compile(
        "s x y\n\nprocedure main\n  if s & 1 then\n    x <=> y\n  else\n    skip\n  fi s & 1\n",
    );
    let r = generate(&m, 2, &[]).unwrap();
    assert_eq!(r.vectors, 64);
    assert_eq!(r.gates.counts.fredkin, 2);
    assert!(
        matches!(r.optical, OpticalEligibility::Ineligible { reason } if reason.contains("Fredkin"))
    );
}

#[test]
fn rotation_and_call_replay_seeded_stores_with_zero_ancillas() {
    let m = compile(
        "x y z\n\nprocedure main\n  call mix;\n  x <=> z\n\nprocedure mix\n  x rotl= 7;\n  x ^= y\n",
    );
    let r = generate(&m, 32, &[2]).unwrap();
    assert_eq!(r.vectors, 64);
    let Coverage::Seeded(seed) = r.coverage else {
        panic!("expected seeded coverage")
    };
    let replay = verify_seeded(&m, 32, &[2], seed, NonZeroUsize::new(64).unwrap()).unwrap();
    assert_eq!(r, replay.report);
    assert_eq!(r.gates.ancilla_wires, 32);
    assert!(matches!(r.optical, OpticalEligibility::Eligible(_)));
    assert_eq!(r.to_json(), replay.report.to_json());
    assert_eq!(r.to_markdown(), replay.report.to_markdown());
    let doc = json::parse(&r.to_json());
    assert_eq!(doc.field("seed").as_str(), seed.to_string());
}

#[test]
fn scratch_is_counted_and_uncomputed() {
    let m = compile("a b d\n\nprocedure main\n  d ^= a ^ b\n");
    let r = generate(&m, 2, &[2]).unwrap();
    assert_eq!(r.gates.ancilla_wires, 4);
    assert_eq!(r.vectors, 16);
    assert!(r.lal2.verified.zero_garbage && r.s2lal.verified.zero_garbage);
    assert!(matches!(r.optical, OpticalEligibility::Eligible(mesh) if mesh.modes == 16));
}

#[test]
fn zero_free_bits_and_zero_depth_still_check_one_store() {
    let m = compile("a\n\nprocedure main\n  skip\n");
    let r = generate(&m, 32, &[0]).unwrap();
    assert_eq!(
        (r.vectors, r.gates.depth, r.gates.counts.total()),
        (1, 0, 0)
    );
    assert_eq!(r.lal2.verified.depth, 0);
    assert!(
        matches!(r.optical, OpticalEligibility::Eligible(mesh) if mesh.mzis == 0 && mesh.min_fidelity == 1.0)
    );
}

#[test]
fn irreversibility_and_unsupported_shapes_are_typed() {
    let burn = compile("a b\n\nprocedure main\n  b += a;\n  burn a\n");
    let mut unburn = burn.clone();
    unburn.main = recant_mir::invert::proc(&burn.main);
    for module in [&burn, &unburn] {
        assert!(
            matches!(verify_module(module, 4, &[]), Err(EquivMismatch::NonReversible {
            optical: OpticalEligibility::Ineligible { reason }
        }) if reason.contains("burn"))
        );
    }
    let m = compile("x\n\nprocedure main\n  x ^= 1\n");
    for (width, zero) in [(0, vec![]), (33, vec![]), (1, vec![1]), (2, vec![0, 0])] {
        assert!(matches!(
            verify_module(&m, width, &zero),
            Err(EquivMismatch::Lowering {
                target: Target::Gates,
                ..
            })
        ));
    }
}

#[test]
fn rfc8259_strings_and_nonfinite_metrics() {
    let m = compile("x\n\nprocedure main\n  x ^= 1\n");
    let mut r = generate(&m, 1, &[]).unwrap();
    r.name = (0..=31).map(char::from).collect();
    r.name.push_str("λ\"\\|<>&");
    let doc = json::parse(&r.to_json());
    assert_eq!(doc.field("name").as_str(), r.name);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let OpticalEligibility::Eligible(mesh) = &mut r.optical else {
            panic!("expected mesh")
        };
        mesh.min_fidelity = bad;
        mesh.max_amp_error = bad;
        let optical = optical_json(&r);
        assert!(optical.field("simulated_min_roundtrip_fidelity").is_null());
        assert!(optical.field("max_amplitude_error").is_null());
    }
    r.optical = OpticalEligibility::Ineligible {
        reason: r.name.clone(),
    };
    assert_eq!(optical_json(&r).field("reason").as_str(), r.name);
    assert!(r.to_markdown().contains("&#124;&lt;&gt;&amp;"));
}

#[test]
fn permutation_needs_only_wiring_in_cmos() {
    let m = compile("x y z\n\nprocedure main\n  x <=> y;\n  y <=> z\n");
    let r = generate(&m, 2, &[]).unwrap();
    assert_eq!(r.gates.counts.swap, 4);
    assert_eq!(r.gates.depth, 2);
    assert_eq!(r.vectors, 64);
    assert_eq!(r.lal2.verified.cells, 0);
    assert_eq!(r.s2lal.verified.cells, 0);
    assert!(matches!(r.optical, OpticalEligibility::Eligible(mesh)
        if (mesh.modes, mesh.mzis, mesh.depth) == (12, 8, 2)));
}
