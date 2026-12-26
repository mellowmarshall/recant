//! Integration tests for 2LAL/S2LAL DVFS and thermal-corner energy-envelope sweeps.

use std::io::Write;
use std::process::{Command, Stdio};

use recant_energy::dvfs::{
    BreakevenWindow, DVFS_SCHEMA_VERSION, DvfsArch, DvfsCorner, DvfsError, DvfsSweepConfig,
    MAX_DVFS_POINTS, ProcessCorner, STAGE2_ANCHOR_FREQ_HZ, default_corners, default_sweep_report,
    evaluate_corner, evaluate_point, evaluate_sweep, render_json, render_markdown,
    stage2_anchor_rc_time_const_s,
};
use recant_energy::measured::Table;
use recant_energy::{BASELINE_A_TSV, default_set};

fn expected_stage2_anchor_energy_j() -> (f64, f64, f64, f64) {
    let base = Table::parse(BASELINE_A_TSV, "workload").expect("baseline_a");
    let rows = base.select(&[]).expect("rows");
    let mut energies: Vec<f64> = rows
        .iter()
        .map(|r| r.num("energy_nj").unwrap() * 1.0e-9 / r.num("retired").unwrap())
        .collect();
    energies.sort_by(f64::total_cmp);
    let cmos_j = energies[energies.len() / 2];
    let p = default_set();
    let e_cell_mid = 0.5 * (p.e_cell.lo + p.e_cell.hi) * cmos_j;
    let d_mid = 0.5 * (p.d.lo + p.d.hi) * cmos_j;
    let eta_mid = p.eta.0[p.eta.0.len() / 2];
    let total = e_cell_mid + (1.0 - eta_mid) * d_mid;
    (e_cell_mid, (1.0 - eta_mid) * d_mid, total, d_mid)
}

fn assert_strict_rfc8259_json(payload: &str, expect_guarded_nulls: bool) {
    let script = if expect_guarded_nulls {
        "import json, sys\ndef reject(tok):\n raise ValueError(tok)\ndoc = json.loads(sys.stdin.read(), parse_constant=reject)\nc0 = doc['corners'][0]['curves']['adiabatic_2lal']\nassert c0['f_opt_hz'] is None and c0['min_energy_j'] is None and c0['points'][0]['total_energy_j'] is None\n"
    } else {
        "import json, sys\ndef reject(tok):\n raise ValueError(tok)\ndoc = json.loads(sys.stdin.read(), parse_constant=reject)\nassert doc['schema_version'] == '1.0.0' and len(doc['corners']) >= 1\nfor c in doc['corners']:\n for k in ('adiabatic_2lal', 'adiabatic_s2lal', 'rv32i_cmos'):\n  assert c['curves'][k]['breakeven_vs_cmos']['kind'] in ('always', 'window', 'never')\n  assert len(c['curves'][k]['points']) >= 2\n"
    };
    let mut child = Command::new("python3")
        .args(["-I", "-B", "-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn python3 -I");
    {
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(payload.as_bytes()).expect("write json");
    }
    let out = child.wait_with_output().expect("wait python3");
    assert!(
        out.status.success(),
        "strict RFC 8259 parse failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn stage2_anchor_matches_calibrated_set_and_enforces_strict_provenance() {
    let anchor_corner = DvfsCorner::stage2_anchor();
    assert!(anchor_corner.is_stage2_anchor());
    let pt = evaluate_point(
        &anchor_corner,
        DvfsArch::Adiabatic2Lal,
        STAGE2_ANCHOR_FREQ_HZ,
    )
    .expect("stage2 anchor point");
    let (want_cell, want_tank, want_total, d_mid) = expected_stage2_anchor_energy_j();
    assert!(((pt.ramp_energy_j + pt.leakage_energy_j) - want_cell).abs() / want_cell < 1.0e-12);
    assert!((pt.tank_loss_j - want_tank).abs() / want_tank < 1.0e-12);
    assert!((pt.total_energy_j - want_total).abs() / want_total < 1.0e-12);
    let want_recovery = 1.0 - (pt.ramp_energy_j + pt.tank_loss_j) / d_mid;
    assert!((pt.recovery_eta - want_recovery).abs() < 1.0e-12);
    assert!(pt.calibrated);
    assert_eq!(pt.provenance_tag, "[S]");
    assert!(pt.provenance_note.contains("CALIBRATED"));
    assert!(pt.provenance_note.contains("tank_eta=0.9770"));
    assert!(
        pt.provenance_note
            .contains(&format!("recovery_eta={:.4}", pt.recovery_eta))
    );

    let s2lal_at_anchor = evaluate_point(
        &anchor_corner,
        DvfsArch::AdiabaticS2lal,
        STAGE2_ANCHOR_FREQ_HZ,
    )
    .expect("s2lal at anchor");
    assert!(!s2lal_at_anchor.calibrated);
    assert_eq!(s2lal_at_anchor.provenance_tag, "[I]");
    assert!(s2lal_at_anchor.provenance_note.contains("UNCALIBRATED"));

    let cmos_at_anchor = evaluate_point(&anchor_corner, DvfsArch::Rv32iCmos, STAGE2_ANCHOR_FREQ_HZ)
        .expect("cmos at anchor");
    assert!(!cmos_at_anchor.calibrated);
    assert_eq!(cmos_at_anchor.provenance_tag, "[I]");

    for off_freq in [1.0e6, 9.5e6, 10.5e6, 50.0e6] {
        let off = evaluate_point(&anchor_corner, DvfsArch::Adiabatic2Lal, off_freq).unwrap();
        assert!(
            !off.calibrated,
            "off-pick freq {off_freq} must not be calibrated"
        );
        assert_eq!(off.provenance_tag, "[I]");
        assert!(off.provenance_note.contains("UNCALIBRATED"));
    }

    let mut off_ss = anchor_corner.clone();
    off_ss.process = ProcessCorner::Ss;
    let mut off_ff = anchor_corner.clone();
    off_ff.process = ProcessCorner::Ff;
    let mut off_vdd = anchor_corner.clone();
    off_vdd.vdd_v = 0.65;
    let mut off_q = anchor_corner.clone();
    off_q.tank_q = 150.0;
    let mut off_rc = anchor_corner.clone();
    off_rc.rc_time_const_s = Some(stage2_anchor_rc_time_const_s().unwrap() * 1.25);

    let off_corners = [
        off_ss,
        off_ff,
        off_vdd,
        off_q,
        off_rc,
        DvfsCorner::cryo_77k(),
        DvfsCorner::cold_240k(),
        DvfsCorner::room_300k_tt(),
        DvfsCorner::low_v_300k_tt(),
        DvfsCorner::hot_358k_ff(),
        DvfsCorner::hot_398k_ss(),
    ];
    for c in &off_corners {
        assert!(!c.is_stage2_anchor(), "{} cannot be stage2 anchor", c.id);
        let p = evaluate_point(c, DvfsArch::Adiabatic2Lal, STAGE2_ANCHOR_FREQ_HZ).unwrap();
        assert!(
            !p.calibrated,
            "off-pick corner {} must not be calibrated",
            c.id
        );
        assert_eq!(p.provenance_tag, "[I]");
        assert!(p.provenance_note.contains("UNCALIBRATED"));
    }

    let report = default_sweep_report().expect("default sweep");
    assert_eq!(report.corners.len(), default_corners().len());
    for c in &report.corners {
        if c.is_stage2_anchor_corner {
            assert_eq!(c.lal2.calibrated_points, 1);
            assert_eq!(c.s2lal.calibrated_points, 0);
            assert_eq!(c.cmos.calibrated_points, 0);
        } else {
            assert_eq!(c.lal2.calibrated_points, 0);
            assert_eq!(c.s2lal.calibrated_points, 0);
            assert_eq!(c.cmos.calibrated_points, 0);
            assert!(
                c.lal2
                    .points
                    .iter()
                    .all(|p| !p.calibrated && p.provenance_tag == "[I]")
            );
        }
    }
}

#[test]
fn four_physical_energy_components_obey_scaling_and_saturation_laws() {
    let room = DvfsCorner::room_300k_tt();

    let p_10k = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e4).unwrap();
    let p_100k = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e5).unwrap();
    let p_10g = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e10).unwrap();
    let p_1t = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e12).unwrap();
    assert!((p_100k.ramp_energy_j / p_10k.ramp_energy_j - 10.0).abs() < 1.0e-2);
    assert!(p_10g.ramp_energy_j > p_100k.ramp_energy_j);
    assert!(p_1t.ramp_energy_j > p_10g.ramp_energy_j);
    assert!(p_1t.ramp_energy_j / p_10g.ramp_energy_j < 1.5);
    let d_ceiling_j = 33.42e-12;
    assert!(p_1t.ramp_energy_j < d_ceiling_j);
    assert!(p_1t.ramp_energy_j + p_1t.tank_loss_j < d_ceiling_j);

    let mut q_lo = room.clone();
    q_lo.tank_q = 40.0;
    let mut q_hi = room.clone();
    q_hi.tank_q = 300.0;
    let e_q40 = evaluate_point(&q_lo, DvfsArch::Adiabatic2Lal, 1.0e6).unwrap();
    let e_q120 = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e6).unwrap();
    let e_q300 = evaluate_point(&q_hi, DvfsArch::Adiabatic2Lal, 1.0e6).unwrap();
    assert!(e_q300.tank_loss_j < e_q120.tank_loss_j);
    assert!(e_q120.tank_loss_j < e_q40.tank_loss_j);

    assert!((p_10k.leakage_energy_j / p_100k.leakage_energy_j - 10.0).abs() < 1.0e-12);
    let temps = [77.0, 240.0, 298.15, 300.0, 358.15, 398.15];
    let mut prev_leak = 0.0;
    for t in temps {
        let mut c = room.clone();
        c.temperature_k = t;
        let pt = evaluate_point(&c, DvfsArch::Adiabatic2Lal, 1.0e6).unwrap();
        assert!(pt.leakage_energy_j > prev_leak);
        prev_leak = pt.leakage_energy_j;
    }
    let mut c_ss = room.clone();
    c_ss.process = ProcessCorner::Ss;
    let mut c_ff = room.clone();
    c_ff.process = ProcessCorner::Ff;
    let l_ss = evaluate_point(&c_ss, DvfsArch::Adiabatic2Lal, 1.0e6)
        .unwrap()
        .leakage_energy_j;
    let l_tt = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e6)
        .unwrap()
        .leakage_energy_j;
    let l_ff = evaluate_point(&c_ff, DvfsArch::Adiabatic2Lal, 1.0e6)
        .unwrap()
        .leakage_energy_j;
    assert!(l_ff > l_tt && l_tt > l_ss);

    let cmos_10k = evaluate_point(&room, DvfsArch::Rv32iCmos, 1.0e4).unwrap();
    let cmos_10m = evaluate_point(&room, DvfsArch::Rv32iCmos, 1.0e7).unwrap();
    assert!((cmos_10k.cmos_switching_j - cmos_10m.cmos_switching_j).abs() < 1.0e-24);
    assert!((cmos_10k.leakage_energy_j / cmos_10m.leakage_energy_j - 1000.0).abs() < 1.0e-9);
    let cmos_lowv =
        evaluate_point(&DvfsCorner::low_v_300k_tt(), DvfsArch::Rv32iCmos, 1.0e7).unwrap();
    let expected_v2 = (0.55_f64 / 0.70_f64).powi(2);
    assert!((cmos_lowv.cmos_switching_j / cmos_10m.cmos_switching_j - expected_v2).abs() < 1.0e-12);

    let s2 = evaluate_point(&room, DvfsArch::AdiabaticS2lal, 1.0e7).unwrap();
    let l2 = evaluate_point(&room, DvfsArch::Adiabatic2Lal, 1.0e7).unwrap();
    assert!(s2.total_energy_j > l2.total_energy_j);
}

#[test]
fn refined_optima_and_exact_breakeven_windows_verify_against_continuous_model() {
    let cfg = DvfsSweepConfig::default_envelope();
    let report = default_sweep_report().expect("default report");

    let mut f_opt_by_temp = Vec::new();
    for summary in &report.corners {
        for arch in [DvfsArch::Adiabatic2Lal, DvfsArch::AdiabaticS2lal] {
            let curve = summary.curve(arch);
            assert!(curve.f_opt_hz > cfg.f_min_hz && curve.f_opt_hz < cfg.f_max_hz);
            assert!(curve.min_energy_j <= curve.grid_best_energy_j * (1.0 + 1.0e-12));
            assert!(curve.f_edp_opt_hz >= curve.f_opt_hz);
            assert!(curve.min_edp_js <= curve.grid_best_edp_js * (1.0 + 1.0e-12));

            let e_left = evaluate_point(&summary.corner, arch, curve.f_opt_hz * 0.99)
                .unwrap()
                .total_energy_j;
            let e_right = evaluate_point(&summary.corner, arch, curve.f_opt_hz * 1.01)
                .unwrap()
                .total_energy_j;
            assert!(e_left > curve.min_energy_j);
            assert!(e_right > curve.min_energy_j);

            let BreakevenWindow::Window { f_min_hz, f_max_hz } = curve.breakeven_vs_cmos else {
                panic!(
                    "expected finite breakeven window for {} {:?}, got {:?}",
                    summary.corner.id, arch, curve.breakeven_vs_cmos
                );
            };
            assert!(f_min_hz < curve.f_opt_hz && curve.f_opt_hz < f_max_hz);
            assert!(curve.breakeven_vs_cmos.contains(curve.f_opt_hz));
            assert!(!curve.breakeven_vs_cmos.contains(f_min_hz * 0.5));
            assert!(!curve.breakeven_vs_cmos.contains(f_max_hz * 2.0));

            let mid = (f_min_hz * f_max_hz).sqrt();
            for check_f in [f_min_hz, mid, f_max_hz] {
                let ad = evaluate_point(&summary.corner, arch, check_f).unwrap();
                let cm = evaluate_point(&summary.corner, DvfsArch::Rv32iCmos, check_f).unwrap();
                assert!(
                    ad.total_energy_j <= cm.total_energy_j * (1.0 + 1.0e-10),
                    "{} {:?} at {check_f}: ad={} > cmos={}",
                    summary.corner.id,
                    arch,
                    ad.total_energy_j,
                    cm.total_energy_j
                );
            }
            if f_min_hz > cfg.f_min_hz * 1.05 {
                let below = f_min_hz * 0.95;
                let ad = evaluate_point(&summary.corner, arch, below).unwrap();
                let cm = evaluate_point(&summary.corner, DvfsArch::Rv32iCmos, below).unwrap();
                assert!(ad.total_energy_j > cm.total_energy_j);
            }
            if f_max_hz < cfg.f_max_hz * 0.95 {
                let above = f_max_hz * 1.05;
                let ad = evaluate_point(&summary.corner, arch, above).unwrap();
                let cm = evaluate_point(&summary.corner, DvfsArch::Rv32iCmos, above).unwrap();
                assert!(ad.total_energy_j > cm.total_energy_j);
            }
        }
        assert_eq!(summary.cmos.breakeven_vs_cmos, BreakevenWindow::Always);
        if matches!(
            summary.corner.id.as_str(),
            "cryo_77k_tt_0p55v" | "room_300k_tt_0p70v" | "hot_358k_ff_0p75v"
        ) {
            f_opt_by_temp.push((summary.corner.temperature_k, summary.lal2.f_opt_hz));
        }
    }
    assert_eq!(f_opt_by_temp.len(), 3);
    assert!(f_opt_by_temp[0].1 < f_opt_by_temp[1].1);
    assert!(f_opt_by_temp[1].1 < f_opt_by_temp[2].1);

    let narrow_cfg = DvfsSweepConfig {
        f_min_hz: 1.0e5,
        f_max_hz: 1.0e8,
        num_points: 21,
    };
    let always_summary = evaluate_corner(&DvfsCorner::room_300k_tt(), &narrow_cfg).unwrap();
    assert_eq!(
        always_summary.lal2.breakeven_vs_cmos,
        BreakevenWindow::Always
    );
    assert!(always_summary.lal2.breakeven_vs_cmos.contains(1.0e6));

    let mut lossy_tank = DvfsCorner::room_300k_tt();
    lossy_tank.tank_q = 1.0;
    let never_summary = evaluate_corner(&lossy_tank, &cfg).unwrap();
    assert_eq!(never_summary.lal2.breakeven_vs_cmos, BreakevenWindow::Never);
    assert!(!never_summary.lal2.breakeven_vs_cmos.contains(1.0e6));
}

#[test]
fn fail_closed_validation_and_canonical_renderers_guard_non_finite_values() {
    let valid_corner = DvfsCorner::room_300k_tt();
    let valid_cfg = DvfsSweepConfig::default_envelope();

    assert_eq!(
        evaluate_sweep(&[], &valid_cfg),
        Err(DvfsError::EmptyCorners)
    );

    let bad_cfgs = [
        DvfsSweepConfig {
            f_min_hz: f64::NAN,
            ..valid_cfg
        },
        DvfsSweepConfig {
            f_max_hz: f64::INFINITY,
            ..valid_cfg
        },
        DvfsSweepConfig {
            f_min_hz: 0.0,
            ..valid_cfg
        },
        DvfsSweepConfig {
            f_min_hz: -10.0,
            ..valid_cfg
        },
        DvfsSweepConfig {
            f_min_hz: 1.0e8,
            f_max_hz: 1.0e7,
            num_points: 11,
        },
        DvfsSweepConfig {
            f_min_hz: 1.0e7,
            f_max_hz: 1.0e7,
            num_points: 11,
        },
        DvfsSweepConfig {
            f_max_hz: 1.0e15,
            ..valid_cfg
        },
        DvfsSweepConfig {
            num_points: 1,
            ..valid_cfg
        },
        DvfsSweepConfig {
            num_points: MAX_DVFS_POINTS + 1,
            ..valid_cfg
        },
    ];
    for cfg in bad_cfgs {
        assert!(evaluate_corner(&valid_corner, &cfg).is_err(), "{cfg:?}");
    }

    let mut bad_vdd_nan = valid_corner.clone();
    bad_vdd_nan.vdd_v = f64::NAN;
    let mut bad_vdd_lo = valid_corner.clone();
    bad_vdd_lo.vdd_v = 0.05;
    let mut bad_vdd_hi = valid_corner.clone();
    bad_vdd_hi.vdd_v = 5.0;
    let mut bad_temp_lo = valid_corner.clone();
    bad_temp_lo.temperature_k = 1.0;
    let mut bad_temp_hi = valid_corner.clone();
    bad_temp_hi.temperature_k = 800.0;
    let mut bad_q = valid_corner.clone();
    bad_q.tank_q = 0.0;
    let mut bad_rc = valid_corner.clone();
    bad_rc.rc_time_const_s = Some(-1.0e-12);
    for c in [
        bad_vdd_nan,
        bad_vdd_lo,
        bad_vdd_hi,
        bad_temp_lo,
        bad_temp_hi,
        bad_q,
        bad_rc,
    ] {
        assert!(evaluate_corner(&c, &valid_cfg).is_err(), "{c:?}");
    }

    assert!(evaluate_point(&valid_corner, DvfsArch::Adiabatic2Lal, f64::NAN).is_err());
    assert!(evaluate_point(&valid_corner, DvfsArch::Adiabatic2Lal, 0.0).is_err());

    let mut report = default_sweep_report().unwrap();
    let json_a = render_json(&report);
    let json_b = render_json(&report);
    assert_eq!(json_a, json_b);
    assert_strict_rfc8259_json(&json_a, false);
    assert!(json_a.contains(&format!("\"schema_version\":\"{DVFS_SCHEMA_VERSION}\"")));
    assert!(json_a.contains("\"stage2_tt_298k_0p70v\""));
    assert!(json_a.contains("\"cryo_77k_tt_0p55v\""));
    assert!(!json_a.contains("NaN"));
    assert!(!json_a.contains("inf"));

    let md_a = render_markdown(&report);
    let md_b = render_markdown(&report);
    assert_eq!(md_a, md_b);
    assert!(md_a.contains("# 2LAL/S2LAL DVFS and Thermal-Corner Energy Envelope"));
    assert!(md_a.contains("UNCALIBRATED"));
    assert!(md_a.contains("CALIBRATED"));

    report.corners[0].lal2.f_opt_hz = f64::NAN;
    report.corners[0].lal2.min_energy_j = f64::INFINITY;
    report.corners[0].lal2.points[0].total_energy_j = f64::NEG_INFINITY;
    let guarded_json = render_json(&report);
    assert_strict_rfc8259_json(&guarded_json, true);
    assert!(guarded_json.contains("\"f_opt_hz\":null"));
    assert!(guarded_json.contains("\"min_energy_j\":null"));
    assert!(guarded_json.contains("\"total_energy_j\":null"));
    assert!(!guarded_json.contains("NaN"));
    assert!(!guarded_json.contains("inf"));
}

#[test]
fn wide_sweep_above_tank_clamp_finds_adiabatic_valley_and_breakeven() {
    let corner = DvfsCorner {
        id: "ff_2v_500k_q20".into(),
        label: "FF 2.0 V 500 K Q=20".into(),
        process: ProcessCorner::Ff,
        vdd_v: 2.0,
        temperature_k: 500.0,
        tank_q: 20.0,
        rc_time_const_s: None,
    };
    let cfg = DvfsSweepConfig {
        f_min_hz: 5.0e8,
        f_max_hz: 1.0e13,
        num_points: 101,
    };
    let summary = evaluate_corner(&corner, &cfg).expect("wide sweep above f_clamp");
    let lal2 = &summary.lal2;
    assert!(lal2.f_opt_hz > 1.0e9 && lal2.f_opt_hz < 3.0e9);
    assert!(lal2.min_energy_j <= lal2.grid_best_energy_j);
    let e_left = evaluate_point(&corner, DvfsArch::Adiabatic2Lal, lal2.f_opt_hz * 0.99)
        .unwrap()
        .total_energy_j;
    let e_right = evaluate_point(&corner, DvfsArch::Adiabatic2Lal, lal2.f_opt_hz * 1.01)
        .unwrap()
        .total_energy_j;
    assert!(e_left > lal2.min_energy_j && e_right > lal2.min_energy_j);
    assert!(lal2.savings_vs_cmos_at_f_opt > 1.0);
    let BreakevenWindow::Window { f_min_hz, f_max_hz } = lal2.breakeven_vs_cmos else {
        panic!("expected Window, got {:?}", lal2.breakeven_vs_cmos);
    };
    assert!(lal2.breakeven_vs_cmos.contains(lal2.f_opt_hz));
    assert!(f_min_hz < lal2.f_opt_hz && lal2.f_opt_hz < f_max_hz && f_max_hz < 2.1e10);
    for check_f in [f_min_hz, lal2.f_opt_hz, f_max_hz] {
        let ad = evaluate_point(&corner, DvfsArch::Adiabatic2Lal, check_f).unwrap();
        let cm = evaluate_point(&corner, DvfsArch::Rv32iCmos, check_f).unwrap();
        assert!(ad.total_energy_j <= cm.total_energy_j * (1.0 + 1.0e-10));
    }
    let coarse = DvfsSweepConfig {
        f_min_hz: 5.0e8,
        f_max_hz: 1.0e13,
        num_points: 2,
    };
    let coarse_summary = evaluate_corner(&corner, &coarse).expect("2-pt wide sweep");
    assert!((coarse_summary.lal2.f_opt_hz - lal2.f_opt_hz).abs() / lal2.f_opt_hz < 1.0e-6);
    assert!(matches!(
        coarse_summary.lal2.breakeven_vs_cmos,
        BreakevenWindow::Window { .. }
    ));
}
