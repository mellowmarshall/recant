#![doc = "Retiming real Recant programs through dual-rail lowering and simulation."]

use recant_mir::ir::Module;
use recant_netlist::adiabatic::{AdiabaticFamily, AdiabaticNetlist};
use recant_netlist::adiabatic_lower::{lower_kernel, lower_module};
use recant_netlist::adiabatic_sim::{eval_backward_words, eval_forward_words};
use recant_netlist::adiabatic_verify::verify;
use recant_netlist::equiv::{self, verify_retiming};
use recant_netlist::kernels::{ADDER, BUTTERFLY_J, XOR4};
use recant_netlist::phase_balance::schedule_phase_balanced;
use recant_netlist::physical_spec::{PhysicalTarget::*, PhysicalTargetSpec, Waveform};
use recant_netlist::timing::analyze_adiabatic;

fn parse(src: &str) -> Module {
    recant_mir::lower::lower(&recant_syntax::parse_checked(src).unwrap()).unwrap()
}

fn check(net: &AdiabaticNetlist, spec: &PhysicalTargetSpec, vectors: &[Vec<u32>]) {
    let (out, report) = schedule_phase_balanced(net, spec).unwrap();
    println!("REPORT {}", report.to_json());
    let (a, b) = (&report.before, &report.after);
    assert!(report.functional_equivalence_verified && report.skew_passed);
    assert!(b.modulation_depth < a.modulation_depth, "{report:?}");
    assert!(b.std_dev_f < a.std_dev_f && report.variance_reduction_pct > 0.0);
    assert_eq!(b.buffers, out.metrics.buffer_count);
    assert_eq!(b.latency, out.terminal_stage());
    for (pipeline, hist) in [(net, a), (&out, b)] {
        let actual = analyze_adiabatic(pipeline).unwrap();
        assert_eq!(actual.phases.len(), hist.capacitance_f.len());
        for (p, &cap) in actual.phases.iter().zip(&hist.capacitance_f) {
            assert!((cap / spec.unit_gate_cap_f - p.total_fets as f64).abs() < 1e-8);
        }
    }
    verify_retiming(net, &out).unwrap();
    for input in vectors {
        let expected = eval_forward_words(net, input).unwrap();
        assert_eq!(eval_forward_words(&out, input).unwrap(), expected);
        assert_eq!(&eval_backward_words(&out, &expected).unwrap(), input);
    }
}

#[test]
fn real_kernels_reduce_modulation_and_variance() {
    let fir =
        parse("a b c d y\nprocedure main\n y += a; y += b << 1; y += c + (c << 1); y += d << 2\n");
    equiv::verify_module(&fir, 4, &[]).unwrap();
    for target in [
        Adiabatic2Lal4Phase,
        AdiabaticS2Lal8Phase,
        RtwoResonantMesh8Tap,
    ] {
        let spec = PhysicalTargetSpec::new(target);
        let family = spec.family().unwrap();
        for kernel in [ADDER, BUTTERFLY_J] {
            let (_, net) = lower_kernel(&kernel, family).unwrap();
            check(&net, &spec, &(kernel.vectors)());
        }
        let mut net = lower_module(&fir, 4, &[], family).unwrap();
        net.name = "fir4".into();
        check(
            &net,
            &spec,
            &[vec![1, 2, 3, 4, 0], vec![15, 14, 13, 12, 11]],
        );
    }
}

#[test]
fn collapsed_supply_is_retimed_deterministically() {
    let m = parse("a b\nprocedure main\n b ^= a\n");
    let net = lower_module(&m, 2, &[], AdiabaticFamily::Lal2).unwrap();
    assert_eq!(net.metrics.phase_histogram, [0, 4, 0, 0]);
    let s = PhysicalTargetSpec::new(Adiabatic2Lal4Phase);
    let (out, r) = schedule_phase_balanced(&net, &s).unwrap();
    assert_eq!(r.before.modulation_depth, 1.0);
    assert!(r.after.modulation_depth < 1.0 && r.added_alignment_buffers > 0);
    assert_eq!((out, r), schedule_phase_balanced(&net, &s).unwrap());
}

#[test]
fn rejects_changed_logic_with_valid_timing() {
    let (_, net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    let (mut out, _) =
        schedule_phase_balanced(&net, &PhysicalTargetSpec::new(Adiabatic2Lal4Phase)).unwrap();
    out.outputs.swap(0, 1);
    verify(&out).unwrap();
    assert!(verify_retiming(&net, &out).is_err());
}

#[test]
fn rejects_broken_adjacency() {
    let (_, mut net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    net.stages[2].cells[0].inputs[0] = net.inputs[0];
    assert!(matches!(
        verify(&net),
        Err(recant_netlist::adiabatic::AdiabaticError::PhaseAdjacencyViolation { .. })
    ));
    assert!(schedule_phase_balanced(&net, &PhysicalTargetSpec::new(Adiabatic2Lal4Phase)).is_err());
}

#[test]
fn targets_and_limits_fail_closed() {
    let (_, net) = lower_kernel(&ADDER, AdiabaticFamily::Lal2).unwrap();
    let preset = PhysicalTargetSpec::new(Adiabatic2Lal4Phase);
    assert_eq!(preset.phase_angles_deg().unwrap(), [0, 90, 180, 270]);
    let ring = PhysicalTargetSpec::new(RtwoResonantMesh8Tap);
    assert_eq!(
        ring.phase_angles_deg().unwrap(),
        [0, 45, 90, 135, 180, 225, 270, 315]
    );
    let passive = PhysicalTargetSpec::new(OpticalMziPassive);
    assert!(passive.phase_angles_deg().unwrap().is_empty());
    assert_eq!(passive.waveform, Waveform::PassiveOptical);
    for s in [
        PhysicalTargetSpec {
            phase_count: 0,
            ..preset
        },
        PhysicalTargetSpec {
            waveform: Waveform::PassiveOptical,
            ..preset
        },
        PhysicalTargetSpec {
            eval_fraction: 0.5,
            ..preset
        },
        PhysicalTargetSpec {
            recover_fraction: -0.1,
            ..preset
        },
        PhysicalTargetSpec {
            unit_gate_cap_f: f64::INFINITY,
            ..preset
        },
        PhysicalTargetSpec {
            max_skew_s: f64::NAN,
            ..preset
        },
        PhysicalTargetSpec {
            buffer_cap_f: 0.0,
            ..preset
        },
        PhysicalTargetSpec {
            max_phase_imbalance_ratio: 1.1,
            ..preset
        },
        PhysicalTargetSpec {
            max_crossing_loss_db: -1.0,
            ..passive
        },
        PhysicalTargetSpec {
            max_phase_shifter_loss_db: f64::NAN,
            ..passive
        },
        PhysicalTargetSpec {
            branch_predication_overhead: f64::NAN,
            ..ring
        },
    ] {
        assert!(s.validate().is_err(), "{s:?}");
        assert!(schedule_phase_balanced(&net, &s).is_err());
    }
    for s in [
        passive,
        PhysicalTargetSpec::new(AdiabaticS2Lal8Phase),
        PhysicalTargetSpec {
            max_skew_s: 0.0,
            ..preset
        },
        PhysicalTargetSpec {
            max_phase_cap_f: 1e-15,
            ..preset
        },
        PhysicalTargetSpec {
            max_phase_imbalance_ratio: 0.0,
            ..preset
        },
    ] {
        assert!(schedule_phase_balanced(&net, &s).is_err(), "{s:?}");
    }
}

#[test]
fn report_escapes_text_and_nonfinite_numbers() {
    let (_, mut net) = lower_kernel(&XOR4, AdiabaticFamily::Lal2).unwrap();
    net.name = "λ|\u{60}\r\n\\\"\0".into();
    let (_, mut r) =
        schedule_phase_balanced(&net, &PhysicalTargetSpec::new(Adiabatic2Lal4Phase)).unwrap();
    r.before.capacitance_f[0] = f64::NAN;
    r.variance_reduction_pct = f64::NEG_INFINITY;
    let json = r.to_json();
    println!("ESCAPED {json}");
    assert!(!json.chars().any(|c| c < ' '));
    assert!(json.contains(r#"\r\n\\\"\u0000"#));
    assert_eq!(json.matches("null").count(), 2);
    let md = r.to_markdown();
    assert!(md.starts_with("## Phase balance for λ&#124;&#96;  "));
    assert!(!md.contains(['\r', '\u{60}']));
}

#[test]
fn fft8_q15_top_with_saturation() {
    let source = include_str!("../../../spec/lang/examples/scoped/fft8_q15.rc");
    let top = source
        .split_once("procedure top")
        .unwrap()
        .1
        .split_once("procedure bottom")
        .unwrap()
        .0;
    let emit = source
        .split_once("procedure emit")
        .unwrap()
        .1
        .split_once("procedure top")
        .unwrap()
        .0;
    let constants = source
        .split_once("const K16")
        .unwrap()
        .1
        .split_once("const W0_RE")
        .unwrap()
        .0;
    let procedure = |body: &str| {
        parse(&format!(
            "const K16{constants}\nx0r ur p0r\nprocedure emit{body}\nprocedure top{top}\nprocedure main\n call top(x0r, ur, p0r)\n"
        ))
    };
    let reference = procedure(emit);
    let masks = emit
        .replace("(h < LO) * (LO - h)", "((0 - (h < LO)) & (LO - h))")
        .replace("(HI < h) * (HI - h)", "((0 - (HI < h)) & (HI - h))");
    let m = procedure(&masks);
    let zero: Vec<_> = (2..m.vars.len()).collect();
    let graph = recant_netlist::netlist::generate(&m, 32, &zero).unwrap();
    let mut vectors = Vec::new();
    for a in [0, 1, 32767, (-32768_i32) as u32, u32::MAX] {
        for u in [0, 0x80008000, u32::MAX] {
            let mut input = vec![0; m.vars.len()];
            input[0] = a;
            input[1] = u;
            vectors.push(input);
        }
    }
    graph.verify(&reference, &vectors).unwrap();
    for target in [
        Adiabatic2Lal4Phase,
        AdiabaticS2Lal8Phase,
        RtwoResonantMesh8Tap,
    ] {
        let spec = PhysicalTargetSpec::new(target);
        let net = recant_netlist::adiabatic_lower::lower_netlist(
            &graph,
            spec.family().unwrap(),
            "fft8_q15_top",
        )
        .unwrap();
        recant_netlist::adiabatic_sim::verify_against_module(&net, &reference, &vectors).unwrap();
        check(&net, &spec, &vectors);
    }
}

#[test]
fn unloaded_pipeline_and_custom_buffer_price() {
    let idle = parse("a b\nprocedure main\n a <=> b\n");
    let net = lower_module(&idle, 4, &[], AdiabaticFamily::Lal2).unwrap();
    let s = PhysicalTargetSpec::new(Adiabatic2Lal4Phase);
    let (unchanged, report) = schedule_phase_balanced(&net, &s).unwrap();
    assert_eq!(unchanged, net);
    assert_eq!(report.before, report.after);
    assert_eq!(report.after.capacitance_f, [0.0; 4]);
    assert_eq!(report.after.modulation_depth, 0.0);
    assert_eq!(report.after.std_dev_f, 0.0);
    assert_eq!(report.after.peak_to_mean, 0.0);
    assert_eq!(report.variance_reduction_pct, 0.0);

    let m = parse("a b\nprocedure main\n b ^= a\n");
    let net = lower_module(&m, 4, &[], AdiabaticFamily::Lal2).unwrap();
    let spec = PhysicalTargetSpec {
        buffer_cap_f: 3e-15,
        max_phase_imbalance_ratio: 0.2,
        ..s
    };
    let (_, report) = schedule_phase_balanced(&net, &spec).unwrap();
    assert_eq!(
        report.before.capacitance_f[1],
        176.0 * spec.unit_gate_cap_f + 4.0 * spec.buffer_cap_f
    );
    assert!(report.after.modulation_depth <= spec.max_phase_imbalance_ratio);
    assert_eq!(
        report.after.skew_s,
        (report
            .after
            .capacitance_f
            .iter()
            .copied()
            .fold(0.0, f64::max)
            - report
                .after
                .capacitance_f
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min))
            * spec.drive_resistance_ohm
    );
}

#[test]
fn multi_output_cells_and_bennett_scratch_survive_retiming() {
    use recant_netlist::adiabatic_lower::lower_rev_circuit;
    use recant_netlist::optical::{RevCircuit, RevGate};
    let copy = RevGate::Cnot {
        control: 0,
        target: 3,
    };
    let gate = RevGate::Fredkin {
        control: 3,
        a: 1,
        b: 2,
    };
    let circuit = RevCircuit::from_gates(
        vec!["c".into(), "a".into(), "b".into()],
        1,
        vec![],
        1,
        vec![copy, gate, copy],
    )
    .unwrap();
    let net = lower_rev_circuit(&circuit, AdiabaticFamily::Lal2, "controlled_swap").unwrap();
    let s = PhysicalTargetSpec::new(RtwoResonantMesh8Tap);
    let (mut out, report) = schedule_phase_balanced(&net, &s).unwrap();
    assert_eq!(report.after.capacitance_f.len(), 8);
    assert!(report.after.modulation_depth < 1.0);
    for i in 0..8 {
        let x = [i & 1, i >> 1 & 1, i >> 2];
        let mid = eval_forward_words(&net, &x).unwrap();
        assert_eq!(eval_forward_words(&out, &x).unwrap(), mid);
        assert_eq!(eval_backward_words(&out, &mid).unwrap(), x);
    }
    std::mem::swap(&mut out.outputs[0], &mut out.scratch_outputs[0]);
    verify(&out).unwrap();
    assert!(verify_retiming(&net, &out).is_err());
}
