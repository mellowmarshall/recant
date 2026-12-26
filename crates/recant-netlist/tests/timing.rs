//! Independent graph, pipeline and interferometer timing expectations.

use recant_netlist::adiabatic::{AdiabaticFamily, ClockPhase};
use recant_netlist::adiabatic_lower::lower_kernel;
use recant_netlist::gates::{Bit, Gate, Half, Node};
use recant_netlist::kernels::{ADDER, ADDER2, MUX4, XOR4};
use recant_netlist::netlist::{generate, of_kernel};
use recant_netlist::optical::{ClementsMesh, RevCircuit, RevGate};
use recant_netlist::timing::*;
use recant_spice::lal2_chain::Op;

fn wire(id: usize) -> Bit {
    Bit::Node { id, inv: false }
}

fn buffer(source: usize) -> Node {
    Node {
        gate: Gate::Op {
            op: Op::Buf,
            ins: vec![wire(source)],
        },
        half: Half::Forward,
    }
}

#[test]
fn critical_path_stops_at_outputs_and_respects_dependencies() {
    let (_, mut net) = of_kernel(&ADDER2).unwrap();
    let t = analyze_verilog(&net).unwrap();
    assert_eq!((t.critical_path_depth, t.gate_count), (4, 7));
    assert_eq!(t.wire_fanout, [5, 4, 3, 1, 2, 1, 1, 2, 1, 1, 1]);
    assert_eq!(
        t.fanout_histogram,
        [(1, 6), (2, 2), (3, 1), (4, 1), (5, 1)].into()
    );
    assert_eq!((t.max_fanout, t.mean_fanout), (5, 2.0));
    net.graph.nodes.truncate(4);
    net.graph
        .nodes
        .extend([buffer(5), buffer(6), buffer(0), buffer(4)]);
    net.end = net.start.clone();
    net.mid = net.start.clone();
    net.mid[0][0] = !wire(4);
    let t = analyze_verilog(&net).unwrap();
    assert_eq!((t.critical_path_depth, t.gate_count), (3, 4));
    assert_eq!(t.fanout_histogram[&0], 1);
}

#[test]
fn cycles_and_missing_wires_fail_even_outside_output_cones() {
    let (_, mut net) = of_kernel(&MUX4).unwrap();
    let i = net.graph.nodes.len();
    net.graph.nodes.push(buffer(i));
    assert_eq!(analyze_verilog(&net), Err(TimingError::CombinationalCycle));
    net.graph.nodes[i] = buffer(i + 1);
    assert!(matches!(
        analyze_verilog(&net),
        Err(TimingError::InvalidGraph(_))
    ));
    net.graph.nodes.push(buffer(i));
    assert_eq!(analyze_verilog(&net), Err(TimingError::CombinationalCycle));
    net.graph.nodes.truncate(i);
    net.end[1][1] = wire(usize::MAX);
    assert!(matches!(
        analyze_verilog(&net),
        Err(TimingError::InvalidGraph(_))
    ));
}

#[test]
fn constant_graph_has_no_gate_levels_or_fanout() {
    let m = XOR4.module().unwrap();
    let net = generate(&m, 4, &[0, 1, 2]).unwrap();
    let t = analyze_verilog(&net).unwrap();
    assert_eq!(
        (t.gate_count, t.critical_path_depth, t.max_fanout),
        (0, 0, 0)
    );
    assert!(t.fanout_histogram.is_empty());
    assert_eq!(t.mean_fanout, 0.0);
}

#[test]
fn phase_load_wraps_by_family_and_conserves_devices() {
    for (family, fets) in [
        (AdiabaticFamily::Lal2, vec![288, 553, 260, 301]),
        (
            AdiabaticFamily::S2lal,
            vec![216, 594, 168, 228, 240, 288, 240, 246],
        ),
    ] {
        let (_, mut net) = lower_kernel(&ADDER, family).unwrap();
        let load = analyze_adiabatic(&net).unwrap();
        assert_eq!(load.stage_depth, 9);
        assert_eq!(
            load.phases.iter().map(|p| p.total_fets).collect::<Vec<_>>(),
            fets
        );
        assert_eq!(
            load.phases.iter().map(|p| p.gate_count).sum::<u64>(),
            net.metrics.cell_count
        );
        assert_eq!(fets.iter().sum::<u64>(), net.metrics.transistor_count);
        assert!(load.empty_phases.is_empty());
        for (i, p) in load.phases.iter().enumerate() {
            assert_eq!(p.phase, format!("ph{}", i + 1));
        }
        net.stages[5].phase = ClockPhase::Phi0;
        assert!(matches!(
            analyze_adiabatic(&net),
            Err(TimingError::Adiabatic(_))
        ));
    }
}

#[test]
fn ratio_and_fet_budgets_are_inclusive() {
    let (_, net) = lower_kernel(&ADDER2, AdiabaticFamily::Lal2).unwrap();
    let load = analyze_adiabatic(&net).unwrap();
    assert_eq!((load.min_phase_load, load.max_phase_load), (68, 95));
    assert_eq!(load.imbalance_ratio, Some(95.0 / 68.0));
    let limits = |ratio, fets| PhaseLoadBudget {
        max_imbalance_ratio: Some(ratio),
        max_phase_fets: Some(fets),
    };
    assert!(load.violations(limits(95.0 / 68.0, 95)).is_empty());
    let reasons = load.violations(limits(1.3, 94));
    assert_eq!(reasons.len(), 2);
    assert!(reasons[0].contains("imbalance"));
    assert!(reasons[1].contains("ph2 load 95"));
    for invalid in [0.99, 0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(load.violations(limits(invalid, 95)).len(), 1);
    }
}

#[test]
fn empty_phases_cannot_satisfy_a_ratio_limit() {
    let (_, net) = lower_kernel(&ADDER2, AdiabaticFamily::S2lal).unwrap();
    let load = analyze_adiabatic(&net).unwrap();
    assert_eq!(load.empty_phases, ["ph1", "ph6", "ph7", "ph8"]);
    assert_eq!(load.min_phase_load, 0);
    assert_eq!(load.imbalance_ratio, None);
    assert!(load.violations(PhaseLoadBudget::default()).is_empty());
    let reasons = load.violations(PhaseLoadBudget {
        max_imbalance_ratio: Some(f64::MAX),
        max_phase_fets: None,
    });
    assert!(reasons[0].contains("undefined"));
}

fn mesh(gates: Vec<RevGate>) -> ClementsMesh {
    let circuit = RevCircuit::from_gates(vec!["x".into()], 3, vec![], 0, gates).unwrap();
    ClementsMesh::from_circuit(&circuit).unwrap()
}

#[test]
fn optical_parallel_columns_and_controls_are_distinct_from_paths() {
    let parallel = mesh(vec![
        RevGate::Not { target: 0 },
        RevGate::Not { target: 1 },
        RevGate::Cnot {
            control: 1,
            target: 2,
        },
    ]);
    let t = analyze_optical(&parallel).unwrap();
    assert_eq!((t.column_depth, t.max_path_stages), (2, 1));
    assert_eq!((t.mzi_count, t.beam_splitters, t.phase_shifters), (3, 6, 6));
    assert!((t.propagation_latency_s - 4.2 * 400e-6 / 299_792_458.0).abs() < 1e-25);
    assert!((t.tuning_energy_j - 0.045 * t.propagation_latency_s).abs() < 1e-26);
    let swap = |target| {
        mesh(vec![
            RevGate::Not { target: 0 },
            RevGate::Swap { a: 0, b: 1 },
            RevGate::Not { target },
        ])
    };
    assert_eq!(analyze_optical(&swap(0)).unwrap().max_path_stages, 2);
    assert_eq!(analyze_optical(&swap(1)).unwrap().max_path_stages, 3);
}

#[test]
fn absorption_restarts_optical_path_and_empty_mesh_is_finite() {
    let t = analyze_optical(&mesh(vec![])).unwrap();
    assert_eq!((t.column_depth, t.max_path_stages), (0, 0));
    assert_eq!((t.propagation_latency_s, t.tuning_energy_j), (0.0, 0.0));
    let mut m = mesh(vec![
        RevGate::Not { target: 0 },
        RevGate::OeoAbsorb { target: 0 },
        RevGate::Not { target: 0 },
    ]);
    let t = analyze_optical(&m).unwrap();
    assert_eq!((t.column_depth, t.max_path_stages), (2, 1));
    let cell = m.columns[0].mzis[0];
    m.columns[0].mzis.push(cell);
    assert!(matches!(analyze_optical(&m), Err(TimingError::Optical(_))));
    m.columns[0].mzis.pop();
    m.columns[0].mzis[0].theta = f64::NAN;
    assert!(analyze_optical(&m).is_err());
}
