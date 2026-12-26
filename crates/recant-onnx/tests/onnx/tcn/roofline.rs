#![doc = "Per-step footprint, static cost provenance, and adversarial label rendering."]

use super::{baby_jev_spec, watcher::watcher};
use recant_mir::{charge_audit::ChargeClassification, cost_report, target::TargetArch};
use recant_onnx::tcn_parked::{ParkedWeightConfig, lower_tcn_parked};
use recant_onnx::tcn_roofline::TcnRoofline;
use recant_onnx::tcn_watcher::{WatcherAction, lower_watcher};

fn verify_targets(report: &TcnRoofline, module: &recant_mir::ir::Module) {
    let costs = cost_report::report(module);
    assert_eq!(report.projections.len(), TargetArch::ALL.len());
    for (arch, entry) in TargetArch::ALL.into_iter().zip(&report.projections) {
        assert_eq!(Some(entry), costs.main.arch_projection(arch));
        assert_eq!(entry.projection.burn_penalty, 0);
        assert!(entry.total_cost > 0);
    }
    assert!(!report.provenance.measured_hardware_energy);
    assert_eq!(
        report.lifecycle.classification,
        ChargeClassification::ZeroBurn
    );
    assert!(report.lifecycle.involutive && report.lifecycle.park_sound);
    assert_eq!(report.lifecycle.burn_sites, 0);
    assert_eq!(report.lifecycle.active_weight_words, 1);
    assert!(report.lifecycle.park_duty_cycle_frac > 0.0);
    assert!(report.lifecycle.park_duty_cycle_frac < 1.0);
    assert!(report.to_json().contains("[I] UNCALIBRATED"));
    assert!(
        report
            .to_markdown()
            .contains("O(window_step + log2(classes))")
    );
    assert!(report.to_markdown().contains("O(params)"));
    println!("roofline {}", report.to_json());
}

#[test]
fn roofline_counts_coefficients_biases_and_horizon() {
    let spec = baby_jev_spec();
    for config in [
        ParkedWeightConfig::SharedValues,
        ParkedWeightConfig::PerWeight,
    ] {
        let report = TcnRoofline::for_tcn(&spec, &config).unwrap();
        let parked = lower_tcn_parked(&spec, &config).unwrap();
        verify_targets(&report, &parked.module);
        assert_eq!(report.parameter_count, 125);
        assert_eq!(report.total_weight_bits, 108 * 8);
        assert_eq!(report.bias_bits, 17 * 32);
        assert_eq!(report.input_horizon_bits, 16);
        assert_eq!(report.output_horizon_bits, 3);
        assert_eq!(report.total_erasure_bits_per_step, 19);
        assert_eq!(report.irreversible_baseline_bits, 19 + 108 * 8 + 17 * 32);
        let n = if config == ParkedWeightConfig::SharedValues {
            8
        } else {
            108
        };
        assert_eq!(report.parked_storage_bits, n * 32);
        assert_eq!(report.parked_storage_bytes, n * 4);
        assert_eq!(report.active_scratch_words, 108);
        assert_eq!(report.rom_bytes, parked.program.rom.words.len() * 4);
    }
}

#[test]
fn watcher_horizon_counts_one_frame_and_one_action() {
    let mut spec = watcher();
    let config = ParkedWeightConfig::default();
    let report = TcnRoofline::for_watcher(&spec, &config).unwrap();
    let program = lower_watcher(&spec, &config).unwrap();
    verify_targets(&report, &program.module);
    assert_eq!(report.total_erasure_bits_per_step, 19);
    assert_eq!(report.parameter_count, 250);
    assert_eq!(report.active_scratch_words, 218);
    assert_eq!(report.parked_storage_bytes, 32);
    assert_eq!(
        report.irreversible_baseline_bits,
        19 + 2 * (108 * 8 + 17 * 32)
    );
    spec.priority = vec![WatcherAction::Running];
    for classifier in &mut spec.classifiers {
        for (_, action) in &mut classifier.handlers {
            *action = WatcherAction::Running;
        }
    }
    let report = TcnRoofline::for_watcher(&spec, &config).unwrap();
    assert_eq!(report.output_horizon_bits, 0);
    assert_eq!(report.total_erasure_bits_per_step, 16);
}

#[test]
fn roofline_escapes_controls_and_guards_nonfinite_numbers() {
    let mut spec = baby_jev_spec();
    spec.name = "a|b`\r\n\u{0000}\u{001f}\u{007f}Ω".into();
    spec.class_labels[0] = "x\\|y\"\t\u{0008}".into();
    let mut report = TcnRoofline::for_tcn(&spec, &Default::default()).unwrap();
    let md = report.to_markdown();
    assert_eq!(md, report.to_markdown());
    assert!(md.contains(r"a\|b\`\r\n\u0000\u001f\u007fΩ"));
    assert!(md.contains(r#"x\\\|y"\u0009\u0008"#));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    let json = report.to_json();
    assert_eq!(json, report.to_json());
    assert!(json.contains(r"\r\n\u0000\u001f"));
    assert!(json.contains(r#"x\\|y\"\t\b"#));
    for nonfinite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        report.lifecycle.park_duty_cycle_frac = nonfinite;
        let json = report.to_json();
        assert!(json.contains(r#""park_duty_cycle_frac":null"#));
        println!("roofline {json}");
    }
}
