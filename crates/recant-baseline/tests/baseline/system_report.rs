use recant_baseline::system_envelope::{
    SystemArchKind::{self, *},
    ThermalCorner,
};
use recant_baseline::system_report::{
    FREQUENCIES_HZ, Objective, evaluate_system_report, system_breakeven, workloads,
};

#[test]
fn each_profile_uses_the_corresponding_measured_batch_and_work_units() {
    let profiles = workloads().unwrap();
    let expected = [
        ("fft8_q15", 12, 1147, "fft", 728.928, 290430, 192),
        ("fir", 4, 54, "fir", 404.147, 169052, 904),
        ("arx_feistel", 4, 428, "chacha20", 105.185, 37297, 160),
        ("baby_jev_tcn", 604, 6041, "qgemm", 182.821, 75145, 256),
        (
            "rev_transformer_block",
            208,
            1040,
            "qgemm",
            182.821,
            75145,
            256,
        ),
    ];
    assert_eq!(profiles.len(), expected.len());
    for (p, (name, ops, cycles, anchor, nj, ticks, units)) in profiles.iter().zip(expected) {
        assert_eq!(p.name, name);
        assert_eq!(p.anchor.kernel(), anchor);
        assert_eq!(p.config.batch_ops, ops);
        assert_eq!(p.config.batch_cycles, cycles);
        assert_eq!(p.config.f_cmos_hz, 500e6);
        assert_eq!(p.config.e_cmos_j_per_op, nj * 1e-9 / units as f64);
        assert_eq!(p.config.cmos_cycles_per_op, ticks as f64 / units as f64);
    }
}

#[test]
fn all_corners_samples_and_sensitivity_cells_are_priced() {
    let report = system_breakeven().unwrap();
    for w in &report.workloads {
        assert_eq!(w.corners.len(), 3);
        for (row, temp) in w.corners.iter().zip(ThermalCorner::ALL) {
            assert_eq!(row.corner, temp);
            assert_eq!(row.samples.len(), FREQUENCIES_HZ.len());
            assert_eq!(row.sensitivity.len(), 9);
            assert_eq!(row.nominal, row.sensitivity[4]);
            let cfg = w.profile.config;
            for (sample, f) in row.samples.iter().zip(FREQUENCIES_HZ) {
                assert_eq!(sample.thresholds.freq_hz, f);
                assert_eq!(sample.points.len(), 5);
                for (p, arch) in sample.points.iter().zip(SystemArchKind::ALL) {
                    assert_eq!(p.arch, arch);
                    let cycles = cfg.batch_cycles as f64 / cfg.batch_ops as f64;
                    let (elapsed, freq) = match arch {
                        ReferenceRv32Cmos => (cfg.cmos_cycles_per_op, cfg.f_cmos_hz),
                        MultiIslandRtwoSerDes => (cycles * (1.0 + cfg.flight_stall_fraction), f),
                        _ => (cycles, f),
                    };
                    assert_eq!(p.edp_per_op_js, p.energy_per_op_j * (elapsed / freq));
                    assert_eq!(p.provenance_tag(), "[I] UNCALIBRATED");
                }
            }
            for (i, d) in row.sensitivity.iter().enumerate() {
                assert_eq!(
                    d.link_bits_per_op,
                    cfg.link_bits_per_op * [0.5, 1.0, 2.0][i / 3]
                );
                assert_eq!(d.eta_wpe, [0.1, 0.25, 0.5][i % 3]);
                assert_eq!(d.curves.len(), 5);
                for curve in &d.curves {
                    assert!(
                        curve.min_energy.energy_per_op_j >= d.min_energy_per_op.energy_per_op_j
                    );
                    assert!(curve.min_edp.edp_per_op_js >= d.min_edp_per_op.edp_per_op_js);
                    let point = curve.min_energy;
                    let expected_link = match point.arch {
                        MultiIslandRtwoSerDes => {
                            d.link_bits_per_op * (cfg.serdes_pj_per_bit * 1e-12)
                        }
                        Hybrid2LalPhotonicWdm => {
                            d.link_bits_per_op
                                * ((cfg.eoe_pj_per_bit + cfg.wdm_launch_pj_per_bit / d.eta_wpe)
                                    * 1e-12)
                        }
                        _ => 0.0,
                    };
                    assert_eq!(point.link_j, expected_link);
                }
            }
        }
    }
}

#[test]
fn objectives_are_independent_and_ties_ignore_input_order() {
    let mut profiles = workloads().unwrap();
    let cfg = &mut profiles[0].config;
    cfg.alpha = 0.0;
    cfg.link_bits_per_op = 0.0;
    cfg.e_cmos_j_per_op = 1e-9;
    cfg.cmos_cycles_per_op = 1.0;
    let report = evaluate_system_report(&profiles[..1]).unwrap();
    let d = &report.workloads[0].corners[0].nominal;
    assert_eq!(d.min_energy_per_op.arch, Monolithic2Lal4Phase);
    assert_eq!(d.min_edp_per_op.arch, ReferenceRv32Cmos);
    let ties = [d.curves[3].clone(), d.curves[0].clone()];
    for objective in [Objective::MinEnergyPerOp, Objective::MinEdpPerOp] {
        assert_eq!(objective.winner(&ties).unwrap().arch, Monolithic2Lal4Phase);
        assert_eq!(objective.winner(&[]), None);
    }
    assert!(evaluate_system_report(&[]).is_err());
    profiles[0].config.batch_ops = 0;
    assert!(evaluate_system_report(&profiles).is_err());
}

#[test]
fn renderers_are_repeatable_and_only_raw_anchors_are_calibrated() {
    let first = system_breakeven().unwrap();
    let second = system_breakeven().unwrap();
    let json = first.to_json();
    assert_eq!(json, second.to_json());
    assert_eq!(first.to_markdown(), second.to_markdown());
    assert_eq!(json.matches("\"calibrated\":true").count(), 5);
    assert_eq!(
        json.matches("\"provenance_tag\":\"[S] CALIBRATED\"")
            .count(),
        5
    );
    assert_eq!(
        json.matches("\"arch\":").count(),
        json.matches("\"calibrated\":false,\"provenance_tag\":\"[I] UNCALIBRATED\"")
            .count()
    );
}

#[test]
fn nonfinite_report_fields_cannot_emit_non_json_numbers() {
    let mut report = evaluate_system_report(&workloads().unwrap()[..1]).unwrap();
    let w = &mut report.workloads[0];
    w.profile.config.eta_wpe = f64::NAN;
    let row = &mut w.corners[0];
    row.samples[0].thresholds.min_wpe = Some(f64::INFINITY);
    row.nominal.min_edp_per_op.edp_per_op_js = f64::NEG_INFINITY;
    row.nominal.curves[0].windows[0].f_max_hz = f64::NAN;
    let json = report.to_json();
    for key in ["eta_wpe", "min_wpe", "edp_per_op_js", "f_max_hz"] {
        assert!(json.contains(&format!("\"{key}\":null")));
    }
    assert!(!json.contains("NaN") && !json.contains(":inf") && !json.contains(":-inf"));
}

#[test]
fn hostile_labels_stay_within_one_markdown_cell() {
    let mut report = evaluate_system_report(&workloads().unwrap()[..1]).unwrap();
    let safe = report.to_markdown();
    let special = "a|`\\\"\r\n\t\0\u{1f}\u{85}\u{2028}\u{2029}<b>";
    let p = &mut report.workloads[0].profile;
    p.name = special.into();
    p.basis = special.into();
    let md = report.to_markdown();
    assert_eq!(safe.lines().count(), md.lines().count());
    assert_eq!(safe.matches('|').count(), md.matches('|').count());
    assert!(md.contains("a&#124;&#96;&#92;"));
    assert!(md.contains("&#60;b&#62;"));
    assert!(
        !md.chars()
            .any(|c| (c.is_control() && c != '\n') || matches!(c, '`' | '\u{2028}' | '\u{2029}'))
    );
    let json = report.to_json();
    assert!(json.contains(r#"a|`\\\"\u000d\u000a\u0009\u0000\u001f\u0085\u2028\u2029<b>"#));
}
