//! Integration and CLI tests for verified-kernel DVFS thermal-corner breakeven reports.

use std::process::Command;

use recant_baseline::codesign::kernel_logical_ops_per_pair;
use recant_baseline::crossover::{BATCH, KERNELS, Kernel, Profile, compare};
use recant_baseline::dvfs_report::{
    BreakevenWindow, DEFAULT_SEED, DVFS_REPORT_SCHEMA_VERSION, DvfsReportConfig, DvfsReportError,
    ProcessCorner, ThermalCorner, evaluate_dvfs_report, render_json, render_markdown,
};

#[test]
fn verified_kernel_dvfs_report_matches_crossover_counts_and_thermal_monotonicity() {
    let cfg = DvfsReportConfig::default_analytical();
    let report = evaluate_dvfs_report(&cfg).expect("default dvfs report");
    assert_eq!(report.schema_version, DVFS_REPORT_SCHEMA_VERSION);
    assert!(report.provenance_banner.contains("UNCALIBRATED"));
    assert!(report.provenance_banner.contains("[I]"));
    assert!(report.provenance_banner.contains("No measured silicon"));
    assert_eq!(report.kernels.len(), KERNELS.len());

    let profile = Profile {
        rv32i_cycle: 32,
        hold_cycle: 1,
        rc_over_t_milli: 40,
    };
    for k in &report.kernels {
        let cmp = compare(k.kernel, cfg.seed, profile).expect("crossover compare");
        assert_eq!(k.rv32i_cycles, cmp.cycles.rv32i);
        assert_eq!(k.lal2_cycles, cmp.cycles.lal2.get());
        assert_eq!(k.lal2_stages, cmp.stages);
        assert_eq!(
            k.batch_logical_ops,
            (BATCH as u64) * kernel_logical_ops_per_pair(k.kernel)
        );
        assert_eq!(k.corners.len(), 4);

        let cryo = &k.corners[0];
        let room = &k.corners[1];
        let lowv = &k.corners[2];
        let hot = &k.corners[3];
        assert_eq!(cryo.corner_id, "cryo_77k");
        assert_eq!(room.corner_id, "room_300k_tt_0p7v");
        assert_eq!(lowv.corner_id, "low_v_300k_tt_0p55v");
        assert_eq!(hot.corner_id, "hot_358k_ff_0p75v");

        for c in &k.corners {
            assert!(!c.calibrated);
            assert_eq!(c.provenance_tag, "[I]");
            assert!(c.f_opt_hz >= cfg.f_min_hz && c.f_opt_hz <= cfg.f_max_hz);
            assert!(c.f_edp_opt_hz >= c.f_opt_hz);
            assert!(c.min_adiabatic_energy_per_op_j > 0.0);
            assert!(c.peak_savings_vs_cmos > 1.0);
            assert!(c.breakeven_window.contains(c.f_opt_hz));
        }

        assert!(cryo.f_opt_hz < lowv.f_opt_hz);
        assert!(lowv.f_opt_hz < room.f_opt_hz);
        assert!(room.f_opt_hz < hot.f_opt_hz);
        assert!(cryo.min_adiabatic_energy_per_op_j < lowv.min_adiabatic_energy_per_op_j);
        assert!(lowv.min_adiabatic_energy_per_op_j < room.min_adiabatic_energy_per_op_j);
        assert!(room.min_adiabatic_energy_per_op_j < hot.min_adiabatic_energy_per_op_j);
        assert!(cryo.peak_savings_vs_cmos > room.peak_savings_vs_cmos);
        assert!(room.peak_savings_vs_cmos > hot.peak_savings_vs_cmos);

        if k.kernel == Kernel::Haar4x32 {
            for c in [room, lowv, hot] {
                let BreakevenWindow::Window { f_min_hz, f_max_hz } = c.breakeven_window else {
                    panic!("expected interior window for haar_4x32 at {}", c.corner_id);
                };
                assert!(f_min_hz > cfg.f_min_hz);
                assert!(f_max_hz < cfg.f_max_hz);
                assert!(f_min_hz < c.f_opt_hz && c.f_opt_hz < f_max_hz);
            }
        }
    }

    let mut lossy = DvfsReportConfig::default_analytical();
    lossy.corners = vec![ThermalCorner {
        id: "lossy_q0p5".into(),
        label: "Lossy Q=0.5".into(),
        process: ProcessCorner::Ff,
        vdd_v: 0.70,
        temperature_k: 398.15,
        tank_q: 0.5,
    }];
    let lossy_rep = evaluate_dvfs_report(&lossy).expect("lossy evaluation");
    let haar = lossy_rep
        .kernels
        .iter()
        .find(|k| k.kernel == Kernel::Haar4x32)
        .unwrap();
    assert_eq!(haar.corners[0].breakeven_window, BreakevenWindow::Never);
    assert!(!haar.corners[0].breakeven_window.contains(1.0e7));
}

#[test]
fn dvfs_report_rejects_invalid_inputs_and_guards_non_finite_json() {
    let base = DvfsReportConfig::default_analytical();

    let mut bad_nan = base.clone();
    bad_nan.f_min_hz = f64::NAN;
    assert_eq!(
        evaluate_dvfs_report(&bad_nan),
        Err(DvfsReportError::NonFiniteInput)
    );

    let mut bad_inverted = base.clone();
    bad_inverted.f_min_hz = 1.0e8;
    bad_inverted.f_max_hz = 1.0e6;
    assert!(matches!(
        evaluate_dvfs_report(&bad_inverted),
        Err(DvfsReportError::InvalidParameter(_))
    ));

    let mut bad_points = base.clone();
    bad_points.num_points = 1;
    assert!(matches!(
        evaluate_dvfs_report(&bad_points),
        Err(DvfsReportError::InvalidParameter(_))
    ));

    let mut empty_corners = base.clone();
    empty_corners.corners.clear();
    assert_eq!(
        evaluate_dvfs_report(&empty_corners),
        Err(DvfsReportError::EmptyCorners)
    );

    let mut bad_vdd = base.clone();
    bad_vdd.corners[0].vdd_v = 0.05;
    assert!(matches!(
        evaluate_dvfs_report(&bad_vdd),
        Err(DvfsReportError::InvalidParameter(_))
    ));

    let mut bad_temp = base.clone();
    bad_temp.corners[0].temperature_k = 900.0;
    assert!(matches!(
        evaluate_dvfs_report(&bad_temp),
        Err(DvfsReportError::InvalidParameter(_))
    ));

    let mut bad_q = base.clone();
    bad_q.corners[0].tank_q = -5.0;
    assert!(matches!(
        evaluate_dvfs_report(&bad_q),
        Err(DvfsReportError::InvalidParameter(_))
    ));

    let mut rep = evaluate_dvfs_report(&base).expect("valid report");
    rep.kernels[0].corners[0].f_opt_hz = f64::NAN;
    rep.kernels[0].corners[0].peak_savings_vs_cmos = f64::INFINITY;
    rep.kernels[0].corners[0].breakeven_window = BreakevenWindow::Window {
        f_min_hz: f64::NEG_INFINITY,
        f_max_hz: f64::NAN,
    };
    let safe_json = render_json(&rep);
    assert!(safe_json.contains("\"f_opt_hz\":null"));
    assert!(safe_json.contains("\"peak_savings_vs_cmos\":null"));
    assert!(safe_json.contains("\"f_min_hz\":null"));
    assert!(safe_json.contains("\"f_max_hz\":null"));
    assert!(!safe_json.contains("NaN"));
    assert!(!safe_json.contains("inf"));
}

#[test]
fn recant_baseline_dvfs_cli_emits_deterministic_json_and_markdown() {
    let cfg = DvfsReportConfig::default_analytical();
    let rep = evaluate_dvfs_report(&cfg).expect("report");
    let want_json = render_json(&rep);
    let want_md = render_markdown(&rep);

    let out_json = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["dvfs", "--format", "json"])
        .env_clear()
        .output()
        .expect("run dvfs json");
    assert!(out_json.status.success(), "{out_json:?}");
    let got_json = String::from_utf8(out_json.stdout).unwrap();
    assert_eq!(got_json, want_json);
    assert!(got_json.contains("\"schema_version\":\"1.0.0\""));
    assert!(got_json.contains("\"cryo_77k\""));
    assert!(got_json.contains("\"hot_358k_ff_0p75v\""));
    assert!(got_json.contains("\"haar_4x32\""));
    assert!(!got_json.contains("NaN"));
    assert!(!got_json.contains("inf"));

    let out_md = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["dvfs", "--format", "markdown"])
        .env_clear()
        .output()
        .expect("run dvfs md");
    assert!(out_md.status.success(), "{out_md:?}");
    let got_md = String::from_utf8(out_md.stdout).unwrap();
    assert_eq!(got_md, want_md);
    assert!(got_md.contains("# Verified-Kernel DVFS and Thermal-Corner Breakeven Report"));
    assert!(got_md.contains("UNCALIBRATED"));
    assert!(got_md.contains("Cryo 77 K"));
    assert!(got_md.contains("Hot 358 K FF 0.75 V"));

    let out_default = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .arg("dvfs")
        .env_clear()
        .output()
        .expect("run dvfs default");
    assert!(out_default.status.success(), "{out_default:?}");
    assert_eq!(String::from_utf8(out_default.stdout).unwrap(), want_md);

    let out_bad = Command::new(env!("CARGO_BIN_EXE_recant-baseline"))
        .args(["dvfs", "--format", "xml"])
        .env_clear()
        .output()
        .expect("run dvfs bad");
    assert!(!out_bad.status.success());
}

#[test]
fn wide_sweep_above_tank_clamp_finds_haar_valley_with_two_grid_points() {
    let corner = ThermalCorner {
        id: "ff_2v_500k_q20".into(),
        label: "FF 2.0 V 500 K Q=20".into(),
        process: ProcessCorner::Ff,
        vdd_v: 2.0,
        temperature_k: 500.0,
        tank_q: 20.0,
    };
    let cfg = DvfsReportConfig {
        seed: DEFAULT_SEED,
        f_min_hz: 5.0e8,
        f_max_hz: 1.0e13,
        num_points: 2,
        corners: vec![corner],
    };
    let report = evaluate_dvfs_report(&cfg).expect("2-pt wide sweep above f_clamp");
    let haar = report
        .kernels
        .iter()
        .find(|k| k.kernel == Kernel::Haar4x32)
        .expect("haar_4x32");
    let c = &haar.corners[0];
    assert!(
        c.f_opt_hz > 2.2e9 && c.f_opt_hz < 2.9e9,
        "expected ~2.562 GHz valley, got {} Hz",
        c.f_opt_hz
    );
    assert!(
        c.peak_savings_vs_cmos > 1.3,
        "expected >1.3x savings, got {}",
        c.peak_savings_vs_cmos
    );
    let BreakevenWindow::Window { f_min_hz, f_max_hz } = c.breakeven_window else {
        panic!("expected Window, got {:?}", c.breakeven_window);
    };
    assert!(c.breakeven_window.contains(c.f_opt_hz));
    assert!(f_min_hz < c.f_opt_hz && c.f_opt_hz < f_max_hz && f_max_hz < 2.1e10);
}

#[test]
fn min_edp_per_op_js_includes_cycles_per_logical_op_factor() {
    let room = ThermalCorner::room_300k_tt();
    let cfg = DvfsReportConfig {
        seed: DEFAULT_SEED,
        f_min_hz: 1.0,
        f_max_hz: 1.0e10,
        num_points: 101,
        corners: vec![room.clone()],
    };
    let report = evaluate_dvfs_report(&cfg).expect("room dvfs report");
    let f_edp = cfg.f_max_hz;
    let probe_cfg = DvfsReportConfig {
        seed: DEFAULT_SEED,
        f_min_hz: f_edp * (1.0 - 1.0e-9),
        f_max_hz: f_edp,
        num_points: 2,
        corners: vec![room],
    };
    let probe = evaluate_dvfs_report(&probe_cfg).expect("probe at f_edp_opt");
    let mut saw_lift32 = false;
    let mut saw_haar32 = false;
    for (k, pk) in report.kernels.iter().zip(probe.kernels.iter()) {
        assert_eq!(k.kernel, pk.kernel);
        let c = &k.corners[0];
        let e_at_f_edp = pk.corners[0].min_adiabatic_energy_per_op_j;
        let cycles_per_op = (k.lal2_cycles as f64) / (k.batch_logical_ops as f64);
        let want_edp = e_at_f_edp * cycles_per_op / c.f_edp_opt_hz;
        let rel_err = (c.min_edp_per_op_js - want_edp).abs() / want_edp;
        assert!(
            rel_err < 1.0e-7,
            "{}: got edp={} want={} (cycles_per_op={})",
            k.label,
            c.min_edp_per_op_js,
            want_edp,
            cycles_per_op
        );
        if k.label == "lift_q32.32" {
            saw_lift32 = true;
            assert!((cycles_per_op - 12.5).abs() < 1.0e-12);
        }
        if k.kernel == Kernel::Haar4x32 {
            saw_haar32 = true;
            assert!((cycles_per_op - 2.0).abs() < 1.0e-12);
        }
    }
    assert!(saw_lift32 && saw_haar32);
}
