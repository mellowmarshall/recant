#![doc = "Hardware equivalence, gate counts and A-STA for reversible Transformer kernels."]

#[path = "rev_transformer/cases.rs"]
mod cases;

use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::AdiabaticCharLib;
use recant_netlist::asta_types::{AstaConfig, ClockPhaseRc, ExtractedRcNetwork, NetRc};
use recant_netlist::netlist;
use recant_netlist::optical::RevGate;
use recant_netlist::optical_synth::{synthesize_module, synthesize_netlist_forward};
use recant_netlist::r4lal::R4lalNetlist;
use recant_netlist::r4lal_lower::{lower_module_r4lal, lower_rev_circuit_r4lal};

fn check_energy(net: &R4lalNetlist) {
    let wire = NetRc {
        r_wire_ohm: 14.,
        c_wire_f: 5e-15,
        c_anti_f: 0.075e-15,
    };
    let estimate = ExtractedRcNetwork {
        net_rc: net.wires.iter().map(|w| (w.id, wire)).collect(),
        clock_phases: std::array::from_fn(|phase| ClockPhaseRc {
            phase,
            r_clk_ohm: 1.8,
            c_clk_f: 1e-12,
            tau_elmore_s: 60e-12,
            c_anti_f: 4e-15,
        }),
        mim_trim: None,
        gals_links: vec![],
        resonator: None,
        array_copies: 1,
    };
    let lib = AdiabaticCharLib::gf180_r4lal_2w();
    let cfg = AstaConfig::for_node(lib.node);
    let report = run_asta(net, &lib, &estimate, &cfg).unwrap();
    assert_eq!(report.corners.len(), 3);
    for corner in &report.corners {
        assert!(corner.dynamic_energy_j_per_cycle > 0.);
        assert!(corner.worst_hold_slack_s > 0.);
        assert!(corner.worst_recovery_slack_s > 0.);
    }
    let pj = report.resonant_q.total_energy_j_per_op * net.metrics.useful_logic_ops as f64 * 1e12;
    assert!(pj.is_finite() && pj > 0.);
    let violations: Vec<_> = report.violations.iter().map(|v| &v.kind).collect();
    println!(
        "{} GF180 analytical {:.3} pJ/cycle, passed={}, violations={violations:?}",
        net.name, pj, report.passed
    );
}

fn check(kernel: &cases::Kernel, width: usize) {
    let name = kernel.name;
    let m = recant_netlist::emit_rc::parse_module(&kernel.path, kernel.source).unwrap();
    let graph = netlist::generate(&m, width, &[]).unwrap();
    let direct = synthesize_module(&m, width, &[]).unwrap();
    let bennett = synthesize_netlist_forward(&graph).unwrap();
    let gates = direct.gate_counts.total();
    let output_bits = direct.store_bits()..2 * direct.store_bits();
    let copies = bennett
        .gates
        .iter()
        .filter(|g| match g {
            RevGate::Not { target } | RevGate::Cnot { target, .. } => output_bits.contains(target),
            _ => false,
        })
        .count();
    let copied = bennett.gate_counts.total();
    let uncompute = (copied - copies) / 2;
    assert_eq!(copies + 2 * uncompute, copied);
    assert!(gates < copied);
    assert_eq!(direct.gate_counts.oeo_absorb, 0);
    if name == "lifting_rotary_mixer" || name == "bitlinear_ternary_schoolbook" {
        assert_eq!(direct.scratch_bits, 0);
    }
    let net = lower_rev_circuit_r4lal(&direct, name).unwrap();
    let metrics = &net.metrics;
    println!(
        "{name} w={width} gates={gates} Bennett={copied} uncompute={uncompute} saved={:.2}% scratch={} dirty={} cells={} buffers={} FETs={}",
        100. * (1. - gates as f64 / copied as f64),
        direct.scratch_bits,
        net.dirty_scratch_bits,
        metrics.cell_count,
        metrics.buffer_count,
        metrics.transistor_count
    );
    assert!(net.zero_garbage);
    assert_eq!(net.dirty_scratch_bits, 0);
    let low = |words: &[u32]| words.iter().map(|w| w & net.mask()).collect::<Vec<_>>();
    let inputs: Vec<_> = kernel.inputs.iter().map(|v| low(v)).collect();
    graph.verify(&m, &inputs).unwrap();
    for (x, input) in kernel.inputs.iter().zip(&inputs) {
        let want = (kernel.reference)(x);
        let out = net.simulate(input).unwrap();
        assert_eq!(out, low(&want));
        assert_eq!(net.simulate_reverse(&out).unwrap(), *input);
    }
    check_energy(&net);
    let staged = lower_module_r4lal(&m, width, &[]).unwrap();
    assert!(staged.zero_garbage && staged.terminal_stage() < net.terminal_stage());
    assert!(staged.metrics.transistor_count < metrics.transistor_count);
    assert!(staged.metrics.useful_logic_ops <= metrics.useful_logic_ops);
    for input in &inputs {
        let out = staged.simulate(input).unwrap();
        assert_eq!(out, net.simulate(input).unwrap());
        assert_eq!(staged.simulate_reverse(&out).unwrap(), *input);
    }
    println!(
        "{name} w={width} staged: stages {} -> {}, cells {} -> {}, FETs {} -> {}",
        net.terminal_stage(),
        staged.terminal_stage(),
        metrics.cell_count,
        staged.metrics.cell_count,
        metrics.transistor_count,
        staged.metrics.transistor_count
    );
}

#[test]
fn reversible_transformer() {
    for kernel in cases::kernels() {
        let widths: &[usize] = match kernel.name {
            "lifting_rotary_mixer" | "bitlinear_ternary_schoolbook" => &[2, 3, 4, 8, 16],
            "branchless_relu_clamp4" | "rev_transformer_microblock4" => &[4],
            _ => &[16],
        };
        for &width in widths {
            check(&kernel, width);
        }
    }
}

#[test]
fn staged_useful_logic_ops_never_exceed_direct_across_all_widths() {
    for kernel in cases::kernels() {
        if !matches!(
            kernel.name,
            "lifting_rotary_mixer" | "bitlinear_ternary_schoolbook"
        ) {
            continue;
        }
        let m = recant_netlist::emit_rc::parse_module(&kernel.path, kernel.source).unwrap();
        for width in 1..=16 {
            let direct = synthesize_module(&m, width, &[]).unwrap();
            let direct_net = lower_rev_circuit_r4lal(&direct, kernel.name).unwrap();
            let staged = lower_module_r4lal(&m, width, &[]).unwrap();
            assert!(staged.zero_garbage && staged.dirty_scratch_bits == 0);
            assert!(
                staged.metrics.useful_logic_ops <= direct_net.metrics.useful_logic_ops,
                "{} w={width}: staged ops {} > direct ops {}",
                kernel.name,
                staged.metrics.useful_logic_ops,
                direct_net.metrics.useful_logic_ops
            );
            if width >= 2 {
                assert!(
                    staged.terminal_stage() < direct_net.terminal_stage(),
                    "{} w={width}: staged stages {} >= direct stages {}",
                    kernel.name,
                    staged.terminal_stage(),
                    direct_net.terminal_stage()
                );
                assert!(
                    staged.metrics.transistor_count < direct_net.metrics.transistor_count,
                    "{} w={width}: staged FETs {} >= direct FETs {}",
                    kernel.name,
                    staged.metrics.transistor_count,
                    direct_net.metrics.transistor_count
                );
            }
            for x in kernel.inputs.iter().take(32) {
                let low: Vec<u32> = x.iter().map(|w| w & staged.mask()).collect();
                let out = staged.simulate(&low).unwrap();
                assert_eq!(out, direct_net.simulate(&low).unwrap());
                assert_eq!(staged.simulate_reverse(&out).unwrap(), low);
            }
        }
    }
}
