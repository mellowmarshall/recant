#![doc = "Compiler, simulator and hardware checks of the integer reversible microblock."]

use recant_backend::exec::Outcome;
use recant_cli::stages;
use recant_emu::{encoding::decode, isa::Instr, machine::Dir};
use recant_mir::charge_audit::{ChargeClassification, audit};
use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::AdiabaticCharLib;
use recant_netlist::asta_types::{AstaConfig, ClockPhaseRc, ExtractedRcNetwork, NetRc};
use recant_netlist::netlist;
use recant_netlist::optical::RevGate;
use recant_netlist::optical_synth::{synthesize_module, synthesize_netlist_forward};
use recant_netlist::r4lal::R4lalNetlist;
use recant_netlist::r4lal_lower::lower_rev_circuit_r4lal;
use std::process::Command;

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

fn vectors(n: usize) -> Vec<Vec<u32>> {
    let edge = [
        0,
        1,
        126,
        127,
        128,
        129,
        0x7fff,
        0x8000,
        0xff7f,
        0xff80,
        0xff81,
        0xffff,
        0x7fff_ffff,
        0x8000_0000,
        u32::MAX,
    ];
    let mut rows = vec![];
    for a in edge {
        for b in edge {
            rows.push((0..n).map(|i| if i % 2 == 0 { a } else { b }).collect());
        }
    }
    let mut state = 0x158_2027u32;
    for _ in 0..512 {
        rows.push(
            (0..n)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state
                })
                .collect(),
        );
    }
    rows
}

fn relu(x: u32) -> u32 {
    (x as i16).max(0) as u32
}

fn clamp(x: u32) -> u32 {
    (x as i16).clamp(-128, 127) as u32
}

fn couple(x: &[u32]) -> Vec<u32> {
    let a = x[0].wrapping_add(x[2]).wrapping_sub(x[4]);
    let b = x[1].wrapping_add(x[3]).wrapping_sub(x[2]);
    vec![
        a,
        b,
        x[2].wrapping_add(clamp(a)),
        x[3].wrapping_add(relu(b)),
        x[4],
    ]
}

fn check(name: &str, width: usize, reference: fn(&[u32]) -> Vec<u32>) {
    let path = format!(
        "{}/../recant-netlist/kernels/transformer/{name}.rc",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = stages::read(&path).unwrap();
    let m = stages::module(&path, &source, false).unwrap();
    let audit = audit(&m);
    assert_eq!(audit.classification, ChargeClassification::ZeroBurn);
    assert_eq!(audit.op_ratios.burn_ops, 0);
    assert_eq!(audit.op_ratios.erased_bits, 0);
    assert_eq!(audit.op_ratios.worst_case_erased_bits, Some(0));
    let checked = recant_mir::wf::check(&m).unwrap();
    let compiled = recant_backend::compile(&checked).unwrap();
    assert!(
        compiled
            .program
            .machine
            .prog
            .iter()
            .all(|&w| !matches!(decode(w), Instr::Burn { .. }))
    );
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
    let cases = vectors(m.vars.len());
    let inputs: Vec<_> = cases.iter().map(|v| low(v)).collect();
    graph.verify(&m, &inputs).unwrap();
    for (x, input) in cases.iter().zip(&inputs) {
        let want = reference(x);
        let execute = |words, dir| compiled.run(compiled.load(words, dir), 100_000);
        assert_eq!(
            execute(x, Dir::Forward),
            Outcome::Done(want.clone()),
            "{name} {x:?}"
        );
        assert_eq!(execute(&want, Dir::Backward), Outcome::Done(x.clone()));
        let out = net.simulate(input).unwrap();
        assert_eq!(out, low(&want));
        assert_eq!(net.simulate_reverse(&out).unwrap(), *input);
    }
    if name == "branchless_relu_clamp" {
        for value in 0..=u16::MAX {
            let x = [u32::from(value), 0, 0];
            let result = reference(&x);
            let start = compiled.load(&x, Dir::Forward);
            assert_eq!(compiled.run(start, 100_000), Outcome::Done(result.clone()));
            let back = compiled.load(&result, Dir::Backward);
            assert_eq!(compiled.run(back, 100_000), Outcome::Done(x.to_vec()));
        }
    }
    let output = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args([
            "run",
            &path,
            "--engine",
            "both",
            "--zero-burn",
            "--round-trip",
        ])
        .arg("--store")
        .arg(
            cases
                .last()
                .unwrap()
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report = String::from_utf8_lossy(&output.stdout);
    assert_eq!(report.matches("roundtrip: ok").count(), 2, "{report}");
    assert!(report.contains("engines: match"), "{report}");
    check_energy(&net);
}

#[test]
fn reversible_transformer() {
    for w in [8, 16] {
        check("lifting_rotary_mixer", w, |x| {
            vec![x[1].wrapping_neg(), x[0]]
        });
        check("bitlinear_ternary_schoolbook", w, |x| {
            vec![
                x[0],
                x[1],
                x[2],
                x[3].wrapping_add(x[0]).wrapping_sub(x[2]),
                x[4].wrapping_add(x[1]).wrapping_sub(x[0]),
            ]
        });
    }
    check("branchless_relu_clamp", 16, |x| {
        vec![
            x[0],
            x[1].wrapping_add(relu(x[0])),
            x[2].wrapping_add(clamp(x[0])),
        ]
    });
    check("revnet_coupling_block", 16, couple);
    check("rev_transformer_microblock", 16, |x| {
        couple(&[x[0], x[1], x[3].wrapping_neg(), x[2], x[4]])
    });
}
