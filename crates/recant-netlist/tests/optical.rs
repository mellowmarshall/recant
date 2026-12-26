#![doc = "End-to-end tests for optical/photonic Clements MZI mesh synthesis and unitary simulation."]

use std::f64::consts::PI;
use std::path::Path;

use recant_netlist::emit_rc::{EmitOpts, load_module};
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BCAST_MUX4, BUTTERFLY, BUTTERFLY_J, MUX4, ROT_TOFFOLI4, TOFFOLI4, XOR4,
};
use recant_netlist::netlist;
use recant_netlist::optical::{
    CROSSING_LOSS_DB, ClementsMesh, MZI_LOSS_DB, MZI_PITCH_CM, RevCircuit, RevGate,
    WAVEGUIDE_LOSS_DB_PER_CM,
};
use recant_netlist::optical_emit::emit_optical_rc;
use recant_netlist::optical_sim::{
    Complex64, OpticalState, simulate_forward, simulate_reverse, verify_against_module,
    verify_against_netlist, verify_roundtrip,
};
use recant_netlist::optical_synth::{
    synthesize_kernel, synthesize_mesh, synthesize_module, synthesize_netlist_forward,
};

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn parse_module(src: &str) -> recant_mir::ir::Module {
    let p = recant_syntax::parse_checked(src).unwrap();
    recant_mir::lower::lower(&p).unwrap()
}

fn assert_loss_formula(mesh: &ClementsMesh) {
    let m = &mesh.metrics;
    assert_eq!(m.waveguide_count, m.data_waveguides + m.ancilla_waveguides);
    assert_eq!(m.phase_shifter_count, 2 * m.mzi_count);
    let want_prop = (m.optical_depth as f64) * MZI_PITCH_CM * WAVEGUIDE_LOSS_DB_PER_CM;
    let want_loss = (m.optical_depth as f64) * MZI_LOSS_DB
        + (m.crossing_count as f64) * CROSSING_LOSS_DB
        + want_prop;
    assert!((m.waveguide_propagation_db - want_prop).abs() < 1e-12);
    assert!((m.insertion_loss_db - want_loss).abs() < 1e-12);
}

#[test]
fn all_primitive_gates_match_exact_unitary_forward_and_reverse() {
    let not_circ = RevCircuit::from_gates(
        vec!["a".into()],
        1,
        vec![],
        0,
        vec![RevGate::Not { target: 0 }],
    )
    .unwrap();
    let not_mesh = ClementsMesh::from_circuit(&not_circ).unwrap();
    assert_eq!(not_mesh.metrics.mzi_count, 1);
    assert_eq!(not_mesh.metrics.optical_depth, 1);
    assert_eq!(not_mesh.metrics.crossing_count, 0);
    assert_eq!(not_mesh.columns[0].mzis[0].theta, PI);
    assert_loss_formula(&not_mesh);
    for a in 0..=1 {
        let (fwd, err) = verify_roundtrip(&not_mesh, &[a]).unwrap();
        assert_eq!(fwd, vec![a ^ 1]);
        assert!(err < 1e-12);
    }

    let swap_circ = RevCircuit::from_gates(
        vec!["a".into(), "b".into()],
        1,
        vec![],
        0,
        vec![RevGate::Swap { a: 0, b: 1 }],
    )
    .unwrap();
    let swap_mesh = ClementsMesh::from_circuit(&swap_circ).unwrap();
    assert_eq!(swap_mesh.metrics.mzi_count, 2);
    assert_eq!(swap_mesh.metrics.optical_depth, 1);
    assert_eq!(swap_mesh.metrics.crossing_count, 2);
    assert_loss_formula(&swap_mesh);
    for a in 0..=1 {
        for b in 0..=1 {
            let (fwd, err) = verify_roundtrip(&swap_mesh, &[a, b]).unwrap();
            assert_eq!(fwd, vec![b, a]);
            assert!(err < 1e-12);
        }
    }

    let cnot_circ = RevCircuit::from_gates(
        vec!["c".into(), "t".into()],
        1,
        vec![],
        0,
        vec![RevGate::Cnot {
            control: 0,
            target: 1,
        }],
    )
    .unwrap();
    let cnot_mesh = ClementsMesh::from_circuit(&cnot_circ).unwrap();
    assert_eq!(cnot_mesh.metrics.mzi_count, 1);
    assert_eq!(cnot_mesh.metrics.optical_depth, 1);
    assert_loss_formula(&cnot_mesh);
    for c in 0..=1 {
        for t in 0..=1 {
            let (fwd, err) = verify_roundtrip(&cnot_mesh, &[c, t]).unwrap();
            assert_eq!(fwd, vec![c, t ^ c]);
            assert!(err < 1e-12);
        }
    }

    let tof_circ = RevCircuit::from_gates(
        vec!["c1".into(), "c2".into(), "t".into()],
        1,
        vec![],
        0,
        vec![RevGate::Toffoli {
            control1: 0,
            control2: 1,
            target: 2,
        }],
    )
    .unwrap();
    let tof_mesh = ClementsMesh::from_circuit(&tof_circ).unwrap();
    assert_eq!(tof_mesh.metrics.mzi_count, 5);
    assert_eq!(tof_mesh.metrics.optical_depth, 4);
    assert_eq!(tof_mesh.metrics.phase_shifter_count, 10);
    assert_loss_formula(&tof_mesh);
    for c1 in 0..=1 {
        for c2 in 0..=1 {
            for t in 0..=1 {
                let (fwd, err) = verify_roundtrip(&tof_mesh, &[c1, c2, t]).unwrap();
                assert_eq!(fwd, vec![c1, c2, t ^ (c1 & c2)]);
                assert!(err < 1e-12);
            }
        }
    }

    let fred_circ = RevCircuit::from_gates(
        vec!["c".into(), "a".into(), "b".into()],
        1,
        vec![],
        0,
        vec![RevGate::Fredkin {
            control: 0,
            a: 1,
            b: 2,
        }],
    )
    .unwrap();
    let fred_mesh = ClementsMesh::from_circuit(&fred_circ).unwrap();
    assert_eq!(fred_mesh.metrics.mzi_count, 2);
    assert_eq!(fred_mesh.metrics.optical_depth, 1);
    assert_eq!(fred_mesh.metrics.crossing_count, 2);
    assert_loss_formula(&fred_mesh);
    for c in 0..=1 {
        for a in 0..=1 {
            for b in 0..=1 {
                let (fwd, err) = verify_roundtrip(&fred_mesh, &[c, a, b]).unwrap();
                let want = if c == 1 { vec![c, b, a] } else { vec![c, a, b] };
                assert_eq!(fwd, want);
                assert!(err < 1e-12);
            }
        }
    }
}

#[test]
fn corrupted_mzi_phase_angle_breaks_interference_and_fails_simulation() {
    let tof_circ = RevCircuit::from_gates(
        vec!["c1".into(), "c2".into(), "t".into()],
        1,
        vec![],
        0,
        vec![RevGate::Toffoli {
            control1: 0,
            control2: 1,
            target: 2,
        }],
    )
    .unwrap();
    let mut bad_mesh = ClementsMesh::from_circuit(&tof_circ).unwrap();
    bad_mesh.columns[0].mzis[0].theta += 0.35;
    let err = simulate_forward(&bad_mesh, &[0, 1, 0]).unwrap_err();
    assert!(
        err.contains("not in a clean dual-rail basis state"),
        "unexpected error: {err}"
    );
}

#[test]
fn all_builtin_kernels_match_netlist_and_rmir_forward_and_reverse() {
    let all = [
        ADDER,
        ADDER2,
        AND4,
        XOR4,
        MUX4,
        TOFFOLI4,
        BCAST_MUX4,
        ROT_TOFFOLI4,
        BUTTERFLY,
        BUTTERFLY_J,
    ];
    for k in all {
        let (m, mesh) = synthesize_kernel(&k).unwrap();
        let (_, net) = netlist::of_kernel(&k).unwrap();
        assert!(mesh.is_zero_garbage(), "{}", k.name);
        assert!(mesh.metrics.mzi_count > 0, "{}", k.name);
        assert!(mesh.metrics.optical_depth > 0, "{}", k.name);
        assert!(mesh.metrics.insertion_loss_db > 0.0, "{}", k.name);
        assert_loss_formula(&mesh);
        let vecs = if k.name == "butterfly4_j" {
            (k.vectors)()
        } else {
            (k.every)()
        };
        let err = verify_against_netlist(&mesh, &net, &m, &vecs).unwrap();
        assert!(err < 1e-12, "{}: amp err {err}", k.name);
    }
    let (_, adder_mesh) = synthesize_kernel(&ADDER).unwrap();
    assert_eq!(adder_mesh.metrics.ancilla_waveguides, 0);
    assert_eq!(adder_mesh.metrics.waveguide_count, 16);

    let (_, tof_mesh) = synthesize_kernel(&TOFFOLI4).unwrap();
    assert_eq!(tof_mesh.metrics.ancilla_waveguides, 0);
    assert_eq!(tof_mesh.metrics.mzi_count, 20);
    assert_eq!(tof_mesh.metrics.optical_depth, 4);

    let (_, mux_mesh) = synthesize_kernel(&MUX4).unwrap();
    assert_eq!(mux_mesh.metrics.gate_counts.fredkin, 16);
    assert!(mux_mesh.metrics.crossing_count > 0);
}

#[test]
fn reversible_sbox_permutation_and_fredkin_swap_match_rmir() {
    let src = "x y s\n\nprocedure main\n  x ^= y & 5;\n  y += x;\n  x ^= 3;\n  if s & 1 then\n    x <=> y\n  else\n    skip\n  fi s & 1\n";
    let m = parse_module(src);
    let mesh = synthesize_mesh(&m, 4, &[]).unwrap();
    assert!(mesh.is_zero_garbage());
    assert!(mesh.metrics.gate_counts.fredkin >= 4);
    assert!(mesh.metrics.gate_counts.toffoli > 0);
    assert_loss_formula(&mesh);
    let mut vectors = Vec::new();
    for s in 0..=1 {
        for x in 0..16 {
            for y in 0..16 {
                vectors.push(vec![x, y, s]);
            }
        }
    }
    let net = netlist::generate(&m, 4, &[]).unwrap();
    let err = verify_against_netlist(&mesh, &net, &m, &vectors).unwrap();
    assert!(err < 1e-12);
}

#[test]
fn real_32bit_examples_verify_against_rmir_and_netlist() {
    let root = repo_root();
    let cases: &[(&str, &[&str], usize)] = &[
        ("spec/lang/examples/chacha_quarter_round.rc", &[], 1),
        ("spec/lang/examples/call_swap.rc", &[], 1),
        ("spec/lang/examples/scoped/chacha_qr_proc.rc", &["out"], 2),
        ("spec/lang/examples/scoped/bitonic8.rc", &["hist"], 5),
        (
            "spec/lang/examples/scoped/siphash_round.rc",
            &["r", "r_1"],
            2,
        ),
        ("spec/lang/examples/scoped/popcount.rc", &["i"], 2),
        (
            "spec/lang/examples/scoped/param_swap_rot.rc",
            &["t", "r", "w"],
            2,
        ),
        ("spec/lang/ed2027/range_totals.rc", &["i", "j"], 2),
        (
            "spec/lang/ed2027/static_budgets.rc",
            &["r", "k", "i", "i_1"],
            2,
        ),
    ];
    for &(rel, zero, want_verified) in cases {
        let path = root.join(rel);
        let opts = EmitOpts {
            path: path.clone(),
            width: 32,
            zero: zero.iter().map(|s| (*s).to_string()).collect(),
            top: None,
            out: None,
            verify: true,
        };
        let out = emit_optical_rc(&opts).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(out.verified_vectors, want_verified, "{rel}");
        assert!(out.reverse_verified, "{rel}");
        assert!(out.mesh.is_zero_garbage(), "{rel}");
        assert!(out.max_roundtrip_amp_err < 1e-12, "{rel}");
        assert!(out.mesh.metrics.mzi_count > 0, "{rel}");
        assert!(out.mesh.metrics.optical_depth > 0, "{rel}");
        assert!(out.mesh.metrics.insertion_loss_db > 0.0, "{rel}");
        assert_loss_formula(&out.mesh);
        if rel.ends_with("chacha_quarter_round.rc") {
            assert_eq!(out.mesh.metrics.ancilla_waveguides, 0);
            assert!(out.mesh.metrics.crossing_count > 0);
        }
        if rel.ends_with("bitonic8.rc") {
            assert!(out.mesh.metrics.gate_counts.fredkin >= 24 * 32);
        }
    }
    let (_, m_qr) = load_module(&root.join("spec/lang/examples/chacha_quarter_round.rc")).unwrap();
    let net_qr = netlist::generate(&m_qr, 32, &[]).unwrap();
    let mesh_qr = synthesize_mesh(&m_qr, 32, &[]).unwrap();
    let run_qr = vec![vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567]];
    let err = verify_against_netlist(&mesh_qr, &net_qr, &m_qr, &run_qr).unwrap();
    assert!(err < 1e-12);
}

#[test]
fn burn_kernel_reports_explicit_oeo_absorption_and_refuses_unitary_reverse() {
    let src = "a b\n\nprocedure main\n  b += a;\n  burn a\n";
    let m = parse_module(src);
    let mesh = synthesize_mesh(&m, 4, &[]).unwrap();
    assert!(!mesh.is_zero_garbage());
    assert_eq!(mesh.metrics.oeo_absorptions, 4);
    assert_eq!(mesh.metrics.garbage_bits, 4);
    assert_eq!(mesh.metrics.gate_counts.oeo_absorb, 4);
    assert_loss_formula(&mesh);
    let vectors: Vec<Vec<u32>> = (0..16)
        .flat_map(|a| (0..16).map(move |b| vec![a, b]))
        .collect();
    verify_against_module(&mesh, &m, &vectors).unwrap();
    let rev_err = simulate_reverse(&mesh, &[0, 5]).unwrap_err();
    assert!(rev_err.contains("O-E-O absorption"), "{rev_err}");
}

#[test]
fn standalone_netlist_forward_bennett_lowering_matches_netlist() {
    for k in [ADDER, MUX4, TOFFOLI4] {
        let (_, net) = netlist::of_kernel(&k).unwrap();
        let circuit = synthesize_netlist_forward(&net).unwrap();
        let mesh = ClementsMesh::from_circuit(&circuit).unwrap();
        assert!(mesh.is_zero_garbage(), "{}", k.name);
        assert_loss_formula(&mesh);
        for vec in (k.vectors)() {
            let vals = net.values(&vec);
            let want_mid = net.words(&net.mid, &vals);
            let mut full_in = vec.clone();
            full_in.resize(net.vars.len() * 2, 0);
            let (got, err) = verify_roundtrip(&mesh, &full_in).unwrap();
            assert!(err < 1e-12, "{}", k.name);
            assert_eq!(&got[..net.vars.len()], vec.as_slice(), "{}", k.name);
            assert_eq!(&got[net.vars.len()..], want_mid.as_slice(), "{}", k.name);
        }
    }
}

#[test]
fn park_flags_duplicate_zero_vars_nan_and_rail_ordering_fail_closed() {
    let park_only = parse_module("a b\n\nprocedure main\n  park a;\n  b += 1;\n  wake a\n");
    let err = synthesize_mesh(&park_only, 4, &[]).unwrap_err();
    assert!(err.contains("park flags are not expanded"), "{err}");

    let park_branch = parse_module(
        "a b\n\nprocedure main\n  if a & 1 then\n    park b;\n    wake b\n  else\n    skip\n  fi a & 1\n",
    );
    let err = synthesize_mesh(&park_branch, 4, &[]).unwrap_err();
    assert!(err.contains("park flags are not expanded"), "{err}");

    let burn_and_park = parse_module("a b\n\nprocedure main\n  park a;\n  wake a;\n  burn b\n");
    let err = synthesize_mesh(&burn_and_park, 4, &[]).unwrap_err();
    assert!(err.contains("park flags are not expanded"), "{err}");

    let dup_circ =
        RevCircuit::from_gates(vec!["a".into(), "b".into()], 4, vec![0, 0], 0, vec![]).unwrap_err();
    assert!(dup_circ.contains("duplicate zero variable"), "{dup_circ}");

    let oob_circ = RevCircuit::from_gates(vec!["a".into()], 4, vec![2], 0, vec![]).unwrap_err();
    assert!(oob_circ.contains("out of range"), "{oob_circ}");

    let adder = parse_module("a b\n\nprocedure main\n  b += a\n");
    let dup_mod = synthesize_module(&adder, 4, &[0, 0]).unwrap_err();
    assert!(dup_mod.contains("duplicate zero variable"), "{dup_mod}");
    let dup_mesh = synthesize_mesh(&adder, 4, &[1, 1]).unwrap_err();
    assert!(dup_mesh.contains("duplicate zero variable"), "{dup_mesh}");
    let oob_mesh = synthesize_mesh(&adder, 4, &[5]).unwrap_err();
    assert!(oob_mesh.contains("out of range"), "{oob_mesh}");

    let rev_swap = RevCircuit::from_gates(
        vec!["c".into(), "a".into(), "b".into()],
        1,
        vec![],
        0,
        vec![
            RevGate::Swap { a: 2, b: 1 },
            RevGate::Fredkin {
                control: 0,
                a: 2,
                b: 1,
            },
        ],
    )
    .unwrap();
    let rev_mesh = ClementsMesh::from_circuit(&rev_swap).unwrap();
    for col in &rev_mesh.columns {
        for mzi in &col.mzis {
            assert!(
                mzi.rail_a < mzi.rail_b,
                "expected rail_a < rail_b, got ({}, {})",
                mzi.rail_a,
                mzi.rail_b
            );
        }
    }
    let (fwd, err) = verify_roundtrip(&rev_mesh, &[1, 1, 0]).unwrap();
    assert_eq!(fwd, vec![1, 1, 0]);
    assert!(err < 1e-12);

    let mut nan_state = OpticalState::encode_store(&rev_mesh, &[0, 0, 0]).unwrap();
    nan_state.amps[0] = Complex64::new(f64::NAN, 0.0);
    let nan_decode = nan_state.decode_store(&rev_mesh).unwrap_err();
    assert!(
        nan_decode.contains("optical power conservation violated"),
        "{nan_decode}"
    );
    let mut nan_mesh = rev_mesh.clone();
    nan_mesh.columns[0].mzis[0].theta = f64::NAN;
    assert!(verify_roundtrip(&nan_mesh, &[0, 0, 0]).is_err());
}
