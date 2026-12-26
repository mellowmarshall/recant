#![doc = "End-to-end tests for 4-phase adiabatic 2LAL/S2LAL dual-rail CMOS lowering, verification, simulation, and export."]

use recant_netlist::adiabatic::{
    AdiabaticCell, AdiabaticCellKind, AdiabaticError, AdiabaticFamily, AdiabaticStage, CellId,
    ClockPhase, MAX_STAGES, RailId, WireId,
};
use recant_netlist::adiabatic_emit::{to_json, to_spice};
use recant_netlist::adiabatic_lower::{
    lower_kernel, lower_module, lower_netlist, lower_rev_circuit,
};
use recant_netlist::adiabatic_sim::{
    eval_backward, eval_backward_words, eval_forward, eval_forward_words, verify_against_module,
    verify_against_netlist,
};
use recant_netlist::adiabatic_verify::verify;
use recant_netlist::kernels::{
    ADDER, ADDER2, AND4, BCAST_MUX4, BUTTERFLY, BUTTERFLY_J, MUX4, ROT_TOFFOLI4, TOFFOLI4, XOR4,
};
use recant_netlist::netlist;
use recant_netlist::optical::{RevCircuit, RevGate};

fn parse_module(src: &str) -> recant_mir::ir::Module {
    let p = recant_syntax::parse_checked(src).unwrap();
    recant_mir::lower::lower(&p).unwrap()
}

fn rev1(vars: &[&str], scratch: usize, gates: Vec<RevGate>) -> RevCircuit {
    let names = vars.iter().map(|s| (*s).to_string()).collect();
    RevCircuit::from_gates(names, 1, vec![], scratch, gates).unwrap()
}

#[test]
fn all_primitive_gates_lower_verify_and_roundtrip_both_families() {
    for family in AdiabaticFamily::ALL {
        let not_net = lower_rev_circuit(
            &rev1(&["a"], 0, vec![RevGate::Not { target: 0 }]),
            family,
            "inv1",
        )
        .unwrap();
        let rep = verify(&not_net).unwrap();
        assert_eq!((rep.cells, rep.cell_counts.inv, rep.transistors), (1, 1, 0));
        assert_eq!(rep.phase_histogram, [0, 1, 0, 0]);
        for a in [false, true] {
            let fwd = eval_forward(&not_net, &[a]).unwrap();
            assert!(fwd.wire_values.iter().all(|v| v.q != v.qb));
            assert_eq!(fwd.output_bits, vec![!a]);
            assert_eq!(
                eval_backward(&not_net, &fwd.output_bits)
                    .unwrap()
                    .input_bits,
                vec![a]
            );
        }

        let swap_net = lower_rev_circuit(
            &rev1(&["a", "b"], 0, vec![RevGate::Swap { a: 0, b: 1 }]),
            family,
            "swap1",
        )
        .unwrap();
        assert_eq!(verify(&swap_net).unwrap().transistors, 0);
        for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let fwd = eval_forward_words(&swap_net, &[a, b]).unwrap();
            assert_eq!(fwd, vec![b, a]);
            assert_eq!(eval_backward_words(&swap_net, &fwd).unwrap(), vec![a, b]);
        }
        let swap_spice = to_spice(&swap_net);
        assert!(swap_spice.contains("V_thru_0_t in_1_t out_0_t 0"));
        assert!(swap_spice.contains("V_thru_1_t in_0_t out_1_t 0"));

        let tof_net = lower_rev_circuit(
            &rev1(
                &["c1", "c2", "t"],
                0,
                vec![RevGate::Toffoli {
                    control1: 0,
                    control2: 1,
                    target: 2,
                }],
            ),
            family,
            "tof1",
        )
        .unwrap();
        let rep = verify(&tof_net).unwrap();
        assert_eq!((rep.stages, rep.depth, rep.buffers), (3, 2, 5));
        assert_eq!((rep.cell_counts.and_or, rep.cell_counts.xor_xnor), (1, 1));
        let want_t = match family {
            AdiabaticFamily::Lal2 => 19 + 44 + 5 * 8,
            AdiabaticFamily::S2lal => 30 + 72 + 5 * 12,
        };
        assert_eq!(rep.transistors, want_t);
        assert_eq!(rep.phase_histogram, [0, 4, 3, 0]);
        for bits in 0..8u32 {
            let (c1, c2, t) = (bits & 1, (bits >> 1) & 1, (bits >> 2) & 1);
            let fwd = eval_forward_words(&tof_net, &[c1, c2, t]).unwrap();
            assert_eq!(fwd, vec![c1, c2, t ^ (c1 & c2)]);
            assert_eq!(
                eval_backward_words(&tof_net, &fwd).unwrap(),
                vec![c1, c2, t]
            );
        }

        let fred_net = lower_rev_circuit(
            &rev1(
                &["c", "a", "b"],
                0,
                vec![RevGate::Fredkin {
                    control: 0,
                    a: 1,
                    b: 2,
                }],
            ),
            family,
            "fred1",
        )
        .unwrap();
        let rep = verify(&fred_net).unwrap();
        assert_eq!((rep.stages, rep.cell_counts.fredkin), (2, 1));
        assert_eq!(
            rep.transistors,
            AdiabaticCellKind::Fredkin.transistor_count(family)
        );
        for bits in 0..8u32 {
            let (c, a, b) = (bits & 1, (bits >> 1) & 1, (bits >> 2) & 1);
            let fwd = eval_forward_words(&fred_net, &[c, a, b]).unwrap();
            assert_eq!(fwd, if c == 1 { vec![c, b, a] } else { vec![c, a, b] });
            assert_eq!(eval_backward_words(&fred_net, &fwd).unwrap(), vec![c, a, b]);
        }
    }
}

#[test]
fn all_builtin_kernels_match_netlist_and_rmir_via_both_lowerings() {
    let kernels = [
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
    for k in kernels {
        let (m, ref_net) = netlist::of_kernel(&k).unwrap();
        let vecs = if k.name == "butterfly4_j" {
            (k.vectors)()
        } else {
            (k.every)()
        };
        let (_, lal2_mod) = lower_kernel(&k, AdiabaticFamily::Lal2).unwrap();
        let (_, s2lal_mod) = lower_kernel(&k, AdiabaticFamily::S2lal).unwrap();
        let lal2_dag = lower_netlist(&ref_net, AdiabaticFamily::Lal2, k.name).unwrap();
        let s2lal_dag = lower_netlist(&ref_net, AdiabaticFamily::S2lal, k.name).unwrap();

        let (r_l2_m, r_s2_m) = (verify(&lal2_mod).unwrap(), verify(&s2lal_mod).unwrap());
        let (r_l2_d, r_s2_d) = (verify(&lal2_dag).unwrap(), verify(&s2lal_dag).unwrap());
        assert_eq!(
            (r_l2_m.stages, r_l2_m.phase_histogram),
            (r_s2_m.stages, r_s2_m.phase_histogram),
            "{}",
            k.name
        );
        assert!(r_s2_m.transistors > r_l2_m.transistors, "{}", k.name);
        assert_eq!(
            (r_l2_d.stages, r_l2_d.phase_histogram),
            (r_s2_d.stages, r_s2_d.phase_histogram),
            "{}",
            k.name
        );
        assert!(r_s2_d.transistors > r_l2_d.transistors, "{}", k.name);
        assert!(r_l2_m.all_outputs_reachable && r_l2_d.all_outputs_reachable);

        for candidate in [&lal2_mod, &s2lal_mod, &lal2_dag, &s2lal_dag] {
            verify_against_netlist(candidate, &ref_net, &vecs).unwrap();
            verify_against_module(candidate, &m, &vecs).unwrap();
        }
    }
    let (_, adder_net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    let adder_rep = verify(&adder_net).unwrap();
    assert!(adder_rep.depth >= 4 && adder_rep.phase_histogram.iter().all(|&c| c > 0));
}

#[test]
fn real_programs_chacha_sbox_or_and_calls_verify_bit_exact() {
    let chacha_src = "a b c d\n\nprocedure main\n  a += b;\n  d ^= a;\n  d rotl= 16;\n  c += d;\n  b ^= c;\n  b rotl= 12;\n  a += b;\n  d ^= a;\n  d rotl= 8;\n  c += d;\n  b ^= c;\n  b rotl= 7\n";
    let chacha_mod = parse_module(chacha_src);
    let chacha_ref = netlist::generate(&chacha_mod, 32, &[]).unwrap();
    let vecs = vec![
        vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567],
        vec![0xdead_beef, 0x0000_0001, 0xffff_ffff, 0x5555_aaaa],
    ];
    for family in AdiabaticFamily::ALL {
        let from_mod = lower_module(&chacha_mod, 32, &[], family).unwrap();
        let from_dag = lower_netlist(&chacha_ref, family, "chacha_qr").unwrap();
        let (rep_m, rep_d) = (verify(&from_mod).unwrap(), verify(&from_dag).unwrap());
        assert!(rep_m.phase_histogram.iter().all(|&c| c > 0) && rep_m.buffers > 0);
        assert!(rep_d.phase_histogram.iter().all(|&c| c > 0) && rep_d.buffers > 0);
        for candidate in [&from_mod, &from_dag] {
            verify_against_netlist(candidate, &chacha_ref, &vecs).unwrap();
            verify_against_module(candidate, &chacha_mod, &vecs).unwrap();
        }
        let out0 = eval_forward_words(&from_dag, &vecs[0]).unwrap();
        assert_eq!(
            out0,
            vec![0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]
        );
        assert_eq!(eval_backward_words(&from_dag, &out0).unwrap(), vecs[0]);
    }

    let sbox_src = "x y s\n\nprocedure mix\n  x ^= y & 5;\n  y += x;\n  x ^= 3\n\nprocedure main\n  call mix;\n  if s & 1 then\n    x <=> y\n  else\n    skip\n  fi s & 1\n";
    let sbox_mod = parse_module(sbox_src);
    let sbox_ref = netlist::generate(&sbox_mod, 4, &[]).unwrap();
    let sbox_vecs: Vec<Vec<u32>> = (0..512)
        .map(|v| vec![v & 15, (v >> 4) & 15, v >> 8])
        .collect();
    for family in AdiabaticFamily::ALL {
        let ad_mod = lower_module(&sbox_mod, 4, &[], family).unwrap();
        let rep = verify(&ad_mod).unwrap();
        assert!(rep.cell_counts.fredkin >= 4 && rep.cell_counts.and_or > 0);
        verify_against_netlist(&ad_mod, &sbox_ref, &sbox_vecs).unwrap();
        verify_against_module(&ad_mod, &sbox_mod, &sbox_vecs).unwrap();
    }

    let or_mod = parse_module("a b d\n\nprocedure main\n  d ^= a | b\n");
    let or_ref = netlist::generate(&or_mod, 4, &[2]).unwrap();
    let or_dag = lower_netlist(&or_ref, AdiabaticFamily::Lal2, "or4").unwrap();
    let or_rep = verify(&or_dag).unwrap();
    assert_eq!(or_rep.cell_counts.nand_nor, 4);
    assert!(or_rep.cell_counts.inv > 0);
    let or_vecs: Vec<Vec<u32>> = (0..256).map(|v| vec![v & 15, v >> 4, 0]).collect();
    verify_against_netlist(&or_dag, &or_ref, &or_vecs).unwrap();
    verify_against_module(&or_dag, &or_mod, &or_vecs).unwrap();

    let copy_ref =
        netlist::generate(&parse_module("a b\n\nprocedure main\n  b ^= a\n"), 4, &[1]).unwrap();
    let copy_dag = lower_netlist(&copy_ref, AdiabaticFamily::S2lal, "copy4").unwrap();
    assert!(verify(&copy_dag).unwrap().stages >= 2);
    let copy_vecs: Vec<Vec<u32>> = (0..16).map(|a| vec![a, 0]).collect();
    verify_against_netlist(&copy_dag, &copy_ref, &copy_vecs).unwrap();

    let fanout_net = lower_rev_circuit(
        &rev1(
            &["c", "x", "y", "z"],
            0,
            vec![
                RevGate::Cnot {
                    control: 0,
                    target: 1,
                },
                RevGate::Cnot {
                    control: 1,
                    target: 2,
                },
                RevGate::Cnot {
                    control: 0,
                    target: 2,
                },
                RevGate::Cnot {
                    control: 2,
                    target: 3,
                },
                RevGate::Cnot {
                    control: 0,
                    target: 3,
                },
            ],
        ),
        AdiabaticFamily::Lal2,
        "fanout",
    )
    .unwrap();
    let fanout_rep = verify(&fanout_net).unwrap();
    let c_wire = fanout_net.inputs[0];
    let stage1_c_bufs = fanout_net.stages[1]
        .cells
        .iter()
        .filter(|cell| cell.kind == AdiabaticCellKind::Buffer && cell.inputs == vec![c_wire])
        .count();
    assert_eq!(stage1_c_bufs, 1);
    assert!(fanout_rep.depth >= 4);
    for bits in 0..16u32 {
        let v = vec![bits & 1, (bits >> 1) & 1, (bits >> 2) & 1, (bits >> 3) & 1];
        let fwd = eval_forward_words(&fanout_net, &v).unwrap();
        assert_eq!(eval_backward_words(&fanout_net, &fwd).unwrap(), v);
    }
}

#[test]
fn fail_closed_on_burn_park_wake_bad_zeros_loops_and_garbage() {
    let burn_mod = parse_module("a b\n\nprocedure main\n  b += a;\n  burn a\n");
    assert_eq!(
        lower_module(&burn_mod, 4, &[], AdiabaticFamily::Lal2).unwrap_err(),
        AdiabaticError::UnsupportedFlag { op: "burn" }
    );
    let mut unburn_mod = burn_mod.clone();
    unburn_mod.main = recant_mir::invert::proc(&burn_mod.main);
    assert_eq!(
        lower_module(&unburn_mod, 4, &[], AdiabaticFamily::S2lal).unwrap_err(),
        AdiabaticError::UnsupportedFlag { op: "unburn" }
    );
    for src in [
        "a b\n\nprocedure main\n  park a;\n  b += 1;\n  wake a\n",
        "a b\n\nprocedure main\n  if a & 1 then\n    park b;\n    wake b\n  else\n    skip\n  fi a & 1\n",
    ] {
        assert_eq!(
            lower_module(&parse_module(src), 4, &[], AdiabaticFamily::Lal2).unwrap_err(),
            AdiabaticError::UnsupportedFlag { op: "park" }
        );
    }
    assert_eq!(
        lower_rev_circuit(
            &rev1(&["a"], 0, vec![RevGate::OeoAbsorb { target: 0 }]),
            AdiabaticFamily::Lal2,
            "oeo",
        )
        .unwrap_err(),
        AdiabaticError::UnsupportedFlag { op: "burn" }
    );

    let adder = parse_module("a b\n\nprocedure main\n  b += a\n");
    assert_eq!(
        lower_module(&adder, 0, &[], AdiabaticFamily::Lal2).unwrap_err(),
        AdiabaticError::InvalidWidth { width: 0 }
    );
    assert_eq!(
        lower_module(&adder, 33, &[], AdiabaticFamily::Lal2).unwrap_err(),
        AdiabaticError::InvalidWidth { width: 33 }
    );
    assert_eq!(
        lower_module(&adder, 4, &[0, 0], AdiabaticFamily::Lal2).unwrap_err(),
        AdiabaticError::DuplicateZeroVar { index: 0 }
    );
    assert_eq!(
        lower_module(&adder, 4, &[5], AdiabaticFamily::Lal2).unwrap_err(),
        AdiabaticError::ZeroVarOutOfRange {
            index: 5,
            var_count: 2
        }
    );

    let (_, and4_net) = lower_kernel(&AND4, AdiabaticFamily::Lal2).unwrap();
    assert!(matches!(
        eval_forward_words(&and4_net, &[1, 1, 1]).unwrap_err(),
        AdiabaticError::NonZeroAncillaInput { .. }
    ));
    assert!(eval_backward_words(&and4_net, &[15, 15, 0]).is_err());

    let mut non_rev = and4_net.clone();
    non_rev.zero_garbage = false;
    assert_eq!(
        eval_backward_words(&non_rev, &[0, 0, 0]).unwrap_err(),
        AdiabaticError::NonReversibleNetlist
    );

    let loop_mod = parse_module(
        "acc i\n\nprocedure main\n  from i == 0\n  do\n    acc += i;\n    i += 1\n  until i == 4\n",
    );
    let loop_ref = netlist::generate(&loop_mod, 32, &[1]).unwrap();
    let loop_vecs = vec![vec![0, 0], vec![7, 0], vec![0xffff_fffe, 0]];
    for family in AdiabaticFamily::ALL {
        let loop_ad = lower_module(&loop_mod, 32, &[1], family).unwrap();
        verify(&loop_ad).unwrap();
        verify_against_netlist(&loop_ad, &loop_ref, &loop_vecs).unwrap();
        verify_against_module(&loop_ad, &loop_mod, &loop_vecs).unwrap();
    }

    let mut scratch_circ = rev1(&["a"], 1, vec![RevGate::Not { target: 1 }]);
    let dirty_net = lower_rev_circuit(&scratch_circ, AdiabaticFamily::Lal2, "dirty").unwrap();
    verify(&dirty_net).unwrap();
    assert!(matches!(
        eval_forward(&dirty_net, &[false]).unwrap_err(),
        AdiabaticError::GarbageOnScratchOutput { .. }
    ));
    scratch_circ.gates.push(RevGate::Not { target: 1 });
    let clean_net = lower_rev_circuit(&scratch_circ, AdiabaticFamily::Lal2, "clean").unwrap();
    verify(&clean_net).unwrap();
    assert_eq!(
        eval_forward(&clean_net, &[true]).unwrap().output_bits,
        vec![true]
    );
}

#[test]
fn verifier_rejects_phase_skip_shorted_rails_duplicate_drivers_and_tampered_metrics() {
    let (_, base) = lower_kernel(&TOFFOLI4, AdiabaticFamily::Lal2).unwrap();
    verify(&base).unwrap();

    let mut skip_phase = base.clone();
    skip_phase.stages[2].cells[0].inputs[0] = base.inputs[0];
    assert!(matches!(
        verify(&skip_phase).unwrap_err(),
        AdiabaticError::PhaseAdjacencyViolation {
            cell_stage: 2,
            wire_stage: 0,
            ..
        }
    ));

    let mut bad_stage_phase = base.clone();
    bad_stage_phase.stages[1].phase = ClockPhase::Phi2;
    assert_eq!(
        verify(&bad_stage_phase).unwrap_err(),
        AdiabaticError::StagePhaseMismatch {
            stage: 1,
            expected: ClockPhase::Phi1,
            found: ClockPhase::Phi2,
        }
    );

    let mut stage0_cell = base.clone();
    stage0_cell.stages[0].cells.push(AdiabaticCell {
        id: CellId(99_999),
        kind: AdiabaticCellKind::Buffer,
        stage: 0,
        phase: ClockPhase::Phi0,
        inputs: vec![base.inputs[0]],
        outputs: vec![base.inputs[1]],
    });
    assert_eq!(
        verify(&stage0_cell).unwrap_err(),
        AdiabaticError::StageZeroHasCells { count: 1 }
    );

    let mut rail_short = base.clone();
    rail_short.wires[0].qb = rail_short.wires[0].q;
    assert_eq!(
        verify(&rail_short).unwrap_err(),
        AdiabaticError::RailShort {
            wire: WireId(0),
            rail: RailId(0)
        }
    );

    let mut dup_rail = base.clone();
    dup_rail.wires[1].q = dup_rail.wires[0].q;
    assert_eq!(
        verify(&dup_rail).unwrap_err(),
        AdiabaticError::DuplicateRail {
            rail: RailId(0),
            first_wire: WireId(0),
            second_wire: WireId(1),
        }
    );

    let mut dup_driver = base.clone();
    let target_out = dup_driver.stages[1].cells[0].outputs[0];
    dup_driver.stages[1].cells[1].outputs[0] = target_out;
    assert_eq!(
        verify(&dup_driver).unwrap_err(),
        AdiabaticError::DuplicateDriver { wire: target_out }
    );

    let mut wrong_terminal = base.clone();
    wrong_terminal.outputs[0] = base.inputs[0];
    assert_eq!(
        verify(&wrong_terminal).unwrap_err(),
        AdiabaticError::OutputNotAtTerminalStage {
            wire: base.inputs[0],
            stage: 0,
            terminal: base.terminal_stage(),
        }
    );

    let mut undriven = base.clone();
    let orphaned = undriven.stages[1].cells.pop().unwrap().outputs[0];
    assert_eq!(
        verify(&undriven).unwrap_err(),
        AdiabaticError::UndrivenWire {
            wire: orphaned,
            stage: 1
        }
    );

    let mut bad_transistors = base.clone();
    bad_transistors.metrics.transistor_count += 1;
    assert!(matches!(
        verify(&bad_transistors).unwrap_err(),
        AdiabaticError::MetricsMismatch {
            field: "transistor_count",
            ..
        }
    ));

    let mut bad_hist = base.clone();
    bad_hist.metrics.phase_histogram[1] += 1;
    assert!(matches!(
        verify(&bad_hist).unwrap_err(),
        AdiabaticError::MetricsMismatch {
            field: "phase_histogram[1]",
            ..
        }
    ));

    let mut too_many_stages = base.clone();
    while too_many_stages.stages.len() <= MAX_STAGES {
        let idx = too_many_stages.stages.len();
        too_many_stages.stages.push(AdiabaticStage {
            index: idx,
            phase: ClockPhase::from_stage(idx),
            cells: Vec::new(),
        });
    }
    assert_eq!(
        verify(&too_many_stages).unwrap_err(),
        AdiabaticError::LimitExceeded {
            kind: "stages",
            count: MAX_STAGES + 1,
            limit: MAX_STAGES,
        }
    );
}

#[test]
fn deterministic_spice_and_json_export_with_escaping() {
    for family in AdiabaticFamily::ALL {
        let (_, mut net) = lower_kernel(&TOFFOLI4, family).unwrap();
        let rep = verify(&net).unwrap();

        let spice = to_spice(&net);
        assert_eq!(spice, to_spice(&net));
        assert!(spice.contains(".subckt toffoli4 phi0 phi1 phi2 phi3 vdd vss in_0_t in_0_f"));
        assert!(spice.contains("out_11_t out_11_f\n"));
        assert!(spice.contains("phi1 vdd vss ") && spice.contains("phi2 vdd vss "));
        assert!(spice.contains(AdiabaticCellKind::AndOr.spice_cell_name(family)));
        assert!(spice.contains(AdiabaticCellKind::XorXnor.spice_cell_name(family)));
        assert!(spice.contains(AdiabaticCellKind::Buffer.spice_cell_name(family)));
        assert!(spice.ends_with(".ends toffoli4\n"));

        net.name = "4bit\"quoted\\line\n\t\x01".to_string();
        assert!(
            to_spice(&net).contains(".subckt s_4bit_quoted_line___ phi0 phi1 phi2 phi3 vdd vss")
        );

        let json = to_json(&net);
        assert_eq!(json, to_json(&net));
        assert!(json.contains("\"name\": \"4bit\\\"quoted\\\\line\\n\\t\\u0001\""));
        assert!(json.contains(&format!("\"family\": \"{}\"", family.as_str())));
        assert!(json.contains(&format!("\"stages\": {}", rep.stages)));
        assert!(json.contains(&format!("\"cells\": {}", rep.cells)));
        assert!(json.contains(&format!("\"buffers\": {}", rep.buffers)));
        assert!(json.contains(&format!("\"transistors\": {}", rep.transistors)));
        assert!(json.contains(&format!(
            "\"phase_histogram\": [{}, {}, {}, {}]",
            rep.phase_histogram[0],
            rep.phase_histogram[1],
            rep.phase_histogram[2],
            rep.phase_histogram[3]
        )));
        assert!(json.contains("\"zero_garbage\": true"));
        assert!(json.contains(&format!("\"wires\": {}", rep.wires)));
        assert!(json.contains("\"inputs\": 12") && json.contains("\"outputs\": 12"));
    }
}
