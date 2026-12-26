//! Tool-free checks of the two executable comparison formats.

use recant_netlist::adiabatic::{AdiabaticFamily, AdiabaticNetlist};
use recant_netlist::adiabatic_lower::{lower_kernel, lower_rev_circuit};
use recant_netlist::balanced_signoff::BalancedPair;
use recant_netlist::balanced_spice::{emit_balanced_spice, validate_balanced_spice};
use recant_netlist::balanced_verilog::{
    DifferentialBench, emit_balanced_verilog, validate_balanced_verilog,
};
use recant_netlist::kernels::ADDER;
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::phase_balance::{PhaseBalanceReport, schedule_phase_balanced};
use recant_netlist::physical_spec::{PhysicalTarget, PhysicalTarget::*, PhysicalTargetSpec};
use recant_netlist::spice_harness::SpiceHarnessConfig;

const CFG: SpiceHarnessConfig = SpiceHarnessConfig {
    vdd_v: 1.0,
    freq_hz: 1e6,
    cycles: 2,
    t_step_s: 1e-9,
};

fn adder() -> (AdiabaticNetlist, AdiabaticNetlist, PhaseBalanceReport) {
    target_adder(Adiabatic2Lal4Phase)
}

fn target_adder(
    target: PhysicalTarget,
) -> (AdiabaticNetlist, AdiabaticNetlist, PhaseBalanceReport) {
    let spec = PhysicalTargetSpec::new(target);
    let (_, base) = lower_kernel(&ADDER, spec.family().unwrap()).unwrap();
    let (bal, report) = schedule_phase_balanced(&base, &spec).unwrap();
    (base, bal, report)
}

fn corrupt(text: &str, pattern: &str, replacement: &str) -> String {
    let bad = text.replacen(pattern, replacement, 1);
    assert_ne!(bad, text, "test fixture lacks {pattern}");
    bad
}

#[test]
fn verilog_checks_clocks_cells_vectors_and_both_inverses() {
    let (base, bal, report) = adder();
    let pair = BalancedPair::new("module", &base, &bal, &report).unwrap();
    let bench = DifferentialBench::new(&pair, &[vec![1, 0], vec![15, 1]]).unwrap();
    bench.check_reference(&[vec![1, 1], vec![15, 0]]).unwrap();
    assert!(bench.check_reference(&[vec![1, 1]]).is_err());
    assert!(bench.check_reference(&[vec![1, 1], vec![15, 1]]).is_err());
    let code = emit_balanced_verilog(&bench).unwrap();
    validate_balanced_verilog(&bench, &code).unwrap();
    assert_eq!(code, emit_balanced_verilog(&bench).unwrap());
    assert_eq!(code.matches("\nmodule ").count(), 3);
    assert_eq!(code.matches("\nendmodule\n").count(), 3);
    for suffix in ["baseline", "balanced", "diff_tb"] {
        assert!(code.contains(&format!("module dut_module_{suffix}")));
    }
    assert!(code.contains("baseline_latency = 9;"));
    assert!(code.contains("balanced_latency = 12;"));
    assert!(code.contains("check_vector(0, 8'b00000001, 8'b00010001);"));
    assert!(code.contains("check_vector(1, 8'b00011111, 8'b00001111);"));
    assert!(code.contains("if (step == baseline_latency) sampled_base = out_base;"));
    assert!(code.contains("if (step == balanced_latency) sampled_bal = out_bal;"));
    assert!(code.contains("sampled_base !== sampled_bal"));
    assert!(code.contains("sampled_base !== golden || sampled_bal !== golden"));
    assert!(
        code.contains("undo_base(sampled_base) !== original || undo_bal(sampled_bal) !== original")
    );
    assert_eq!(code.matches("$fatal(1,").count(), 3);
    let task = code.split_once("task automatic check_vector;").unwrap().1;
    let declarations = task.split_once("    begin").unwrap().0;
    assert!(declarations.lines().any(|l| l.trim() == "integer step;"));
    assert_eq!(code.matches("integer step;").count(), 1);
    assert_eq!(
        code.matches("  `rc_lal2_buf(").count() as u64,
        report.before.buffers + report.after.buffers
    );
    let cell = code.lines().find(|l| l.contains("s1_c0,phi1,")).unwrap();
    for (from, to) in [
        ("input phi3,", "input phi0,"),
        ("input [7:0]", "input [8:0]"),
        ("output [7:0]", "output [6:0]"),
        ("endmodule", ""),
        ("s1_c0,phi1,", "s1_c0,phi2,"),
        ("s1_c0,phi1,w", "s1_c0,phi1,w9999"),
        ("  `rc_lal2_buf(", "  `rc_lal2_inv("),
        (cell, ""),
        ("baseline_latency = 9", "baseline_latency = 10"),
        ("balanced_latency = 12", "balanced_latency = 9"),
        ("step == balanced_latency", "step == baseline_latency"),
        ("check_vector(1,", "check_vector(0,"),
        ("8'b00010001", "8'b00010000"),
        ("sampled_base !== sampled_bal", "1'b0"),
        ("sampled_bal !== golden", "1'b0"),
        ("undo_bal(sampled_bal)", "original"),
        ("$fatal(1,", "$display("),
        ("r[0] =", "r[123] ="),
    ] {
        assert!(
            validate_balanced_verilog(&bench, &corrupt(&code, from, to)).is_err(),
            "{from}"
        );
    }
    assert!(
        validate_balanced_verilog(&bench, &format!("{code}module extra; endmodule\n")).is_err()
    );
    for bad in [vec![], vec![vec![1]], vec![vec![16, 1]]] {
        assert!(DifferentialBench::new(&pair, &bad).is_err());
    }
}

#[test]
fn spice_checks_isolated_rails_pwl_and_measurements() {
    let (base, bal, report) = adder();
    let pair = BalancedPair::new("9x/\n.END\n|", &base, &bal, &report).unwrap();
    let deck = emit_balanced_spice(&pair, CFG).unwrap();
    validate_balanced_spice(&pair, CFG, &deck).unwrap();
    assert_eq!(deck, emit_balanced_spice(&pair, CFG).unwrap());
    assert_eq!(deck.matches("\n.END\n").count(), 1);
    assert_eq!(deck.matches("\nVphi_").count(), 8);
    assert_eq!(deck.matches("\n.MEASURE TRAN ").count(), 26);
    assert!(deck.contains("Vphi_base_1 phi_base_1 0 PWL(0 0 2.5e-7 0 "));
    assert!(
        deck.contains("Vphi_bal_3 phi_bal_3 0 PWL(0 1e0 2.5e-7 1e0 5e-7 0 7.5e-7 0 1e-6 1e0) R=0")
    );
    assert!(deck.contains(".options method=gear maxord=1"));
    let stop = 5.0 * CFG.freq_hz.recip();
    for tag in ["base", "bal"] {
        for k in 0..4 {
            let name = format!("phi_{tag}_{k}");
            assert!(deck.contains(&format!(
                "e_{tag}_phi{k} INTEG PAR('-V({name})*I(V{name})') FROM=4e-6 TO={stop:e}"
            )));
            assert!(deck.contains(&format!(
                "ipk_{tag}_phi{k} MAX PAR('abs(I(V{name}))') FROM=4e-6 TO={stop:e}"
            )));
        }
        assert!(deck.contains(&format!(
            "e_{tag}_total PARAM='e_{tag}_phi0+e_{tag}_phi1+e_{tag}_phi2+e_{tag}_phi3'"
        )));
        assert!(deck.contains(&format!(
            "e_{tag}_imbalance PARAM='e_{tag}_max-e_{tag}_min'"
        )));
        assert!(deck.contains(&format!("e_{tag}_max/e_{tag}_min")));
    }
    let cell = deck.lines().find(|l| l.starts_with("X_s1_c0 ")).unwrap();
    for (from, to) in [
        (".ends ", ".ends wrong_"),
        ("phi0 phi1 phi2 phi3 vdd", "phi0 phi1 phi2 vdd"),
        ("X_s1_c0 in_", "X_s1_c0 floating_"),
        ("phi1 vdd vss lal2_", "phi2 vdd vss lal2_"),
        (" vdd vss lal2_buf", " vdd vss lal2_inv"),
        (cell, ""),
        ("Xbal phi_bal_0", "Xbal phi_base_0"),
        ("Vphi_base_2 ", "Vphi_base_0 "),
        ("maxord=1", "maxord=2"),
        ("V(vdd,clk)/1e0*", ""),
        ("5e-7 1e0", "2.5e-7 1e0"),
        ("1e-6 1e0) R=0", "1e-6 0) R=0"),
        ("1e-6 0) R=0", "1e-6 0 1e-6 0) R=0"),
        ("2.5e-7 0 ", "2.4e-7 0 "),
        ("2.5e-7 1e0", "NaN 1e0"),
        ("2.5e-7 1e0", "2.5e-7 inf"),
        ("0) R=0", "0) R=1"),
        ("-V(phi_base_0)", "V(phi_base_0)"),
        ("ipk_bal_phi1", "ipk_base_phi1"),
        ("e_bal_total", "e_base_total"),
        ("e_base_max-e_base_min", "0"),
        ("R_base_0_t base_out_0_t", "R_base_0_t floating"),
        (".TRAN 1e-9", ".TRAN 0"),
        (".END\n", ""),
    ] {
        assert!(
            validate_balanced_spice(&pair, CFG, &corrupt(&deck, from, to)).is_err(),
            "{from}"
        );
    }
}

#[test]
fn pwl_handoff_wraps_at_the_period_on_both_banks() {
    for target in [Adiabatic2Lal4Phase, AdiabaticS2Lal8Phase] {
        let (base, bal, report) = target_adder(target);
        let pair = BalancedPair::new("adder", &base, &bal, &report).unwrap();
        let cfg = SpiceHarnessConfig { vdd_v: 0.8, ..CFG };
        let deck = emit_balanced_spice(&pair, cfg).unwrap();
        validate_balanced_spice(&pair, cfg, &deck).unwrap();
        assert_eq!(deck.matches("V(vdd,clk)/8e-1*").count(), 3);
        let n = report.spec.phase_count;
        let slot = cfg.freq_hz.recip() / n as f64;
        for tag in ["base", "bal"] {
            let mut rails = Vec::new();
            for k in 0..n {
                let prefix = format!("Vphi_{tag}_{k} phi_{tag}_{k} 0 PWL(");
                let body = deck.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap();
                let coords: Vec<f64> = body
                    .strip_suffix(") R=0")
                    .unwrap()
                    .split_whitespace()
                    .map(|s| s.parse().unwrap())
                    .collect();
                let (pairs, remainder) = coords.as_chunks::<2>();
                assert!(remainder.is_empty());
                let points: Vec<_> = pairs.iter().map(|&[t, v]| (t, v)).collect();
                assert_eq!(points[0].0, 0.0);
                assert_eq!(points.last(), Some(&(cfg.freq_hz.recip(), points[0].1)));
                assert!(points.windows(2).all(|w| w[0].0 < w[1].0));
                rails.push(points);
            }
            for k in 0..n {
                let next = (k + 1) % n;
                let t = next as f64 * slot;
                let end = (next + 1) as f64 * slot;
                assert!(
                    rails[k]
                        .windows(2)
                        .any(|w| w == [(t, cfg.vdd_v), (end, cfg.vdd_v)])
                );
                assert!(
                    rails[next]
                        .windows(2)
                        .any(|w| w == [(t, 0.0), (end, cfg.vdd_v)])
                );
                let start = (k + 2) % n;
                assert!(rails[k].windows(2).any(|w| w
                    == [
                        (start as f64 * slot, cfg.vdd_v),
                        ((start + 1) as f64 * slot, 0.0)
                    ]));
            }
        }
    }
}

#[test]
fn reject_nonoverlapping_pulses_even_with_valid_repeat_and_lag() {
    let (base, bal, report) = adder();
    let pair = BalancedPair::new("adder", &base, &bal, &report).unwrap();
    let deck = emit_balanced_spice(&pair, CFG).unwrap();
    let original = "PWL(0 0 2.5e-7 1e0 5e-7 1e0 7.5e-7 0 1e-6 0) R=0";
    let short = "PWL(0 0 6.25e-8 1e0 1.25e-7 1e0 1.875e-7 0 1e-6 0) R=0";
    let bad = corrupt(&deck, original, short);
    assert!(validate_balanced_spice(&pair, CFG, &bad).is_err());
    let mut custom = report.spec;
    custom.eval_fraction /= 4.0;
    let (bal, report) = schedule_phase_balanced(&base, &custom).unwrap();
    assert!(BalancedPair::new("adder", &base, &bal, &report).is_err());
}

#[test]
fn rtwo_taps_start_at_their_minimum_one_slot_apart() {
    let (base, bal, report) = target_adder(RtwoResonantMesh8Tap);
    let pair = BalancedPair::new("adder", &base, &bal, &report).unwrap();
    let cfg = SpiceHarnessConfig {
        vdd_v: 0.8,
        freq_hz: 2e6,
        ..CFG
    };
    let deck = emit_balanced_spice(&pair, cfg).unwrap();
    validate_balanced_spice(&pair, cfg, &deck).unwrap();
    assert!(!deck.contains("PWL("));
    assert_eq!(deck.matches("V(vdd,clk)/8e-1*").count(), 3);
    for tag in ["base", "bal"] {
        for k in 0..8 {
            let angle = -90 - 45 * k;
            let tap = format!("Vphi_{tag}_{k} phi_{tag}_{k} 0 SIN(4e-1 4e-1 2e6 0 0 {angle})");
            assert!(deck.lines().any(|l| l == tap));
        }
    }
    for (from, to) in [
        ("0 0 -405)", "0 0 -360)"),
        ("0 0 -135)", "0 0 -45)"),
        ("2e6 0 0", "1e6 0 0"),
        ("2e6 0 0", "2e6 1 0"),
        ("2e6 0 0", "2e6 0 1"),
        ("SIN(4e-1", "SIN(NaN"),
        ("SIN(4e-1", "SIN(1"),
        ("4e-1 2e6", "1 2e6"),
        ("0 0 -90)", "0 0 -90 0)"),
        ("SIN(4e-1 4e-1 2e6 0 0 -90)", "PWL(0 0 5e-7 0) R=0"),
    ] {
        assert!(validate_balanced_spice(&pair, cfg, &corrupt(&deck, from, to)).is_err());
    }
}

#[test]
fn probes_follow_pipeline_fill_and_respect_longer_runs() {
    for (target, minimum) in [
        (Adiabatic2Lal4Phase, 5),
        (AdiabaticS2Lal8Phase, 4),
        (RtwoResonantMesh8Tap, 4),
    ] {
        let (base, bal, report) = target_adder(target);
        let pair = BalancedPair::new("adder", &base, &bal, &report).unwrap();
        for cycles in [1, 2, minimum, 10] {
            let cfg = SpiceHarnessConfig { cycles, ..CFG };
            let deck = emit_balanced_spice(&pair, cfg).unwrap();
            let period = cfg.freq_hz.recip();
            let stop = f64::from(cycles.max(minimum)) * period;
            let start = f64::from(cycles.max(minimum) - 1) * period;
            assert!(deck.contains(&format!(".TRAN 1e-9 {stop:e} 0 1e-9")));
            assert_eq!(
                deck.matches(&format!("FROM={start:e} TO={stop:e}")).count(),
                4 * report.spec.phase_count
            );
            validate_balanced_spice(&pair, cfg, &deck).unwrap();
            assert!(
                validate_balanced_spice(
                    &pair,
                    cfg,
                    &corrupt(&deck, &format!(".TRAN 1e-9 {stop:e}"), ".TRAN 1e-9 2e-6")
                )
                .is_err()
            );
        }
    }
}

#[test]
fn invalid_timing_and_stale_reports_fail_closed() {
    let (base, mut bal, report) = adder();
    let pair = BalancedPair::new("dut", &base, &bal, &report).unwrap();
    let deck = emit_balanced_spice(&pair, CFG).unwrap();
    let reject = |cfg| {
        assert!(emit_balanced_spice(&pair, cfg).is_err());
        assert!(validate_balanced_spice(&pair, cfg, &deck).is_err());
    };
    for x in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        reject(SpiceHarnessConfig { vdd_v: x, ..CFG });
        reject(SpiceHarnessConfig { freq_hz: x, ..CFG });
        reject(SpiceHarnessConfig { t_step_s: x, ..CFG });
    }
    reject(SpiceHarnessConfig { cycles: 0, ..CFG });
    reject(SpiceHarnessConfig {
        t_step_s: 1e-7,
        ..CFG
    });
    reject(SpiceHarnessConfig {
        freq_hz: f64::from_bits(1),
        ..CFG
    });
    reject(SpiceHarnessConfig {
        freq_hz: 1e-305,
        cycles: u32::MAX,
        ..CFG
    });
    let overflow_after_fill = SpiceHarnessConfig {
        freq_hz: 2e-308,
        ..CFG
    };
    overflow_after_fill.validate().unwrap();
    reject(overflow_after_fill);
    for phases in [0, 3, 8, 9, usize::MAX] {
        let mut bad = report.clone();
        bad.spec.phase_count = phases;
        assert!(BalancedPair::new("dut", &base, &bal, &bad).is_err());
    }
    let mut bad = report.clone();
    bad.after.buffers += 1;
    assert!(BalancedPair::new("dut", &base, &bal, &bad).is_err());
    bad = report.clone();
    bad.added_alignment_buffers += 1;
    assert!(BalancedPair::new("dut", &base, &bal, &bad).is_err());
    bal.metrics.cell_count += 1;
    assert!(BalancedPair::new("dut", &base, &bal, &report).is_err());
    bal.metrics.cell_count -= 1;
    bal.outputs.swap(0, 1);
    assert!(BalancedPair::new("dut", &base, &bal, &report).is_err());
    bal.outputs.swap(0, 1);
    bal.stages[2].cells[0].inputs[0] = bal.inputs[0];
    assert!(BalancedPair::new("dut", &base, &bal, &report).is_err());
}

#[test]
fn zero_latency_and_multi_output_cells_support_eight_tap_clocks() {
    let spec = PhysicalTargetSpec::new(RtwoResonantMesh8Tap);
    for gates in [
        vec![RevGate::Swap { a: 0, b: 1 }],
        vec![
            RevGate::Fredkin {
                control: 0,
                a: 1,
                b: 2,
            },
            RevGate::Not { target: 1 },
        ],
    ] {
        let c = RevCircuit::from_gates(vec!["input".into()], 3, vec![], 0, gates).unwrap();
        let base = lower_rev_circuit(&c, AdiabaticFamily::Lal2, "swap").unwrap();
        let (bal, report) = schedule_phase_balanced(&base, &spec).unwrap();
        let pair = BalancedPair::new("1bad.\r\nendmodule", &base, &bal, &report).unwrap();
        let bench =
            DifferentialBench::new(&pair, &(0..8).map(|x| vec![x]).collect::<Vec<_>>()).unwrap();
        let code = emit_balanced_verilog(&bench).unwrap();
        validate_balanced_verilog(&bench, &code).unwrap();
        let spice = emit_balanced_spice(&pair, CFG).unwrap();
        validate_balanced_spice(&pair, CFG, &spice).unwrap();
        assert!(code.contains("module s_1bad___endmodule_baseline(input phi0, "));
        assert_eq!(code.matches("input phi7,").count(), 2);
        assert_eq!(spice.matches("\nVphi_").count(), 16);
        if base.terminal_stage() == 0 {
            assert!(code.contains("baseline_latency = 0;"));
            assert!(spice.contains("V_thru_0_t in_1_t out_0_t 0"));
        } else {
            assert!(code.contains("  `rc_lal2_fredkin("));
            assert!(spice.contains(" phi1 vdd vss lal2_fredkin"));
        }
    }
}
