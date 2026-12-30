use super::*;
use recant_em3d::{Family, ReferencePlane};
use serde_json::json;
use std::fs;
use tempfile::tempdir;

fn sample_spec(q_eff: f64, gm_start: f64) -> OscScreenSpec {
    let f = 10e6;
    let l = 153.606e-9;
    let c = (TAU * f).powi(2).recip() / l;
    let c_core_tt = 81.4e-15 * 20_000.0;
    OscScreenSpec {
        node: "gf180".into(),
        family: Some("Package".into()),
        plane: Some("keepout".into()),
        tank: TankInput {
            l_eff_h: l,
            c_total_f: c,
            q_eff,
            f_target_hz: f,
            phases: 4,
            n_cores: 20_000,
        },
        corners: [
            CornerLoad {
                corner: CornerKind::Tt,
                temp_c: 27,
                r_on_eff_ohm: 220.0 / 20_000.0,
                c_core_f: c_core_tt,
                v_swing_v: 1.9,
                g_m_start_s: gm_start,
                i_leak_a: 2.2e-9 * 20_000.0,
            },
            CornerLoad {
                corner: CornerKind::Ss,
                temp_c: -40,
                r_on_eff_ohm: 220.0 * 1.38 / 20_000.0,
                c_core_f: c_core_tt * 1.04,
                v_swing_v: 1.9,
                g_m_start_s: gm_start * 0.78,
                i_leak_a: 2.2e-9 * 0.25 * 20_000.0,
            },
            CornerLoad {
                corner: CornerKind::Ff,
                temp_c: 125,
                r_on_eff_ohm: 220.0 * 0.74 / 20_000.0,
                c_core_f: c_core_tt * 0.96,
                v_swing_v: 1.9,
                g_m_start_s: gm_start * 1.18,
                i_leak_a: 2.2e-9 * 4.0 * ((125.0 - 27.0) / 35.0_f64).exp() * 20_000.0,
            },
        ],
    }
}

#[test]
fn exact_inverse_q_scaling_and_energy_conservation() {
    let base = analyze(&sample_spec(25.0, 0.05)).unwrap();
    let dbl = analyze(&sample_spec(50.0, 0.05)).unwrap();
    let quad = analyze(&sample_spec(100.0, 0.05)).unwrap();
    assert_eq!(base.corners.len(), 3);
    assert_eq!(
        base.corners.iter().map(|c| c.corner).collect::<Vec<_>>(),
        vec![CornerKind::Tt, CornerKind::Ss, CornerKind::Ff]
    );
    for i in 0..3 {
        let b = &base.corners[i];
        let d = &dbl.corners[i];
        let q = &quad.corners[i];
        assert!((d.e_tank_1q_fj / b.e_tank_1q_fj - 0.5).abs() < 1e-12);
        assert!((q.e_tank_1q_fj / b.e_tank_1q_fj - 0.25).abs() < 1e-12);
        assert!((d.e_core_ohmic_fj / b.e_core_ohmic_fj - 1.0).abs() < 1e-12);
        assert!((d.e_leakage_fj / b.e_leakage_fj - 1.0).abs() < 1e-12);
        assert!(q.q_loaded > d.q_loaded && d.q_loaded > b.q_loaded);
        assert!(q.m_start > d.m_start && d.m_start > b.m_start);
        assert!(q.g_m_crit_s < d.g_m_crit_s && d.g_m_crit_s < b.g_m_crit_s);
        let amp = 0.5 * 1.9;
        let stored_fj = 4.0 * 0.5 * b.c_eff_f * amp * amp * 1e15 / 20_000.0;
        let ac_loss = b.e_tank_1q_fj + b.e_core_ohmic_fj;
        let from_q_loaded = TAU * stored_fj / b.q_loaded;
        assert!((ac_loss / from_q_loaded - 1.0).abs() < 1e-12);
        assert!(b.hb_residual < 1e-12);
    }
}

#[test]
fn barkhausen_margin_fails_closed_below_one_point_five() {
    let tmp = tempdir().unwrap();
    let spec_low = sample_spec(24.25, 0.006);
    let report = analyze(&spec_low).unwrap();
    assert!(!report.startup_passed);
    assert!(report.min_startup_margin < MIN_STARTUP_MARGIN);
    assert!(report.corner_collapse_risk);
    assert!(!report.collapse_reasons.is_empty());
    let err = screen(&spec_low, tmp.path(), None).unwrap_err();
    assert!(
        err.contains("failed closed") && err.contains("M_start"),
        "{err}"
    );

    let spec_ok = sample_spec(24.25, 0.05);
    let passed = screen(&spec_ok, tmp.path(), None).unwrap();
    assert!(passed.startup_passed);
    assert!(passed.min_startup_margin >= MIN_STARTUP_MARGIN);
}

#[test]
fn validates_gf180_and_22nm_measured_10_50_100_mhz_one_over_q_scaling() {
    let gf180_refs = [
        (10e6, 474.908, 111.244, 24.247),
        (50e6, 679.777, 207.256, 56.382),
        (100e6, 704.907, 195.969, 78.947),
    ];
    for &(f_hz, q_air, q_pcb, q_pkg) in &gf180_refs {
        let grid = recant_em3d::optimize(f_hz).unwrap();
        let mut prev_tank_e = 0.0;
        let mut rep_180_pkg = None;
        for (fam, ref_q) in [
            (Family::Air, q_air),
            (Family::Pcb, q_pcb),
            (Family::Package, q_pkg),
        ] {
            let best = grid
                .iter()
                .find(|s| s.family == fam)
                .and_then(|s| s.best.as_ref())
                .unwrap();
            let spec =
                calibrated_spec_from_perf("gf180", best, ReferencePlane::KeepOut, None).unwrap();
            assert!((spec.tank.q_eff / ref_q - 1.0).abs() < 1e-3);
            let rep = analyze(&spec).unwrap();
            assert!(rep.startup_passed);
            let tt = &rep.corners[0];
            assert!(tt.e_tank_1q_fj > prev_tank_e);
            prev_tank_e = tt.e_tank_1q_fj;
            let solid_plane = ReferencePlane::SolidCopper {
                height_m: if fam == Family::Package {
                    250e-6
                } else {
                    1.6e-3
                },
                thickness_m: 35e-6,
            };
            let solid_spec =
                calibrated_spec_from_grid("gf180", f_hz, fam, solid_plane, &grid, None).unwrap();
            let solid_rep = analyze(&solid_spec).unwrap();
            assert!(solid_rep.corners[0].e_tank_1q_fj > tt.e_tank_1q_fj);
            assert!(solid_rep.corners[0].q_loaded < tt.q_loaded);
            if fam == Family::Package {
                rep_180_pkg = Some(rep);
            }
        }
        let air_best = grid
            .iter()
            .find(|s| s.family == Family::Air)
            .and_then(|s| s.best.as_ref())
            .unwrap();
        let pkg_best = grid
            .iter()
            .find(|s| s.family == Family::Package)
            .and_then(|s| s.best.as_ref())
            .unwrap();
        let spec_22_air =
            calibrated_spec_from_perf("gf22fdx", air_best, ReferencePlane::KeepOut, None).unwrap();
        let spec_22_pkg =
            calibrated_spec_from_perf("gf22fdx", pkg_best, ReferencePlane::KeepOut, None).unwrap();
        let rep_22_air = analyze(&spec_22_air).unwrap();
        let rep_22_pkg = analyze(&spec_22_pkg).unwrap();
        assert!(rep_22_air.startup_passed && rep_22_pkg.startup_passed);
        let q_ratio = spec_22_air.tank.q_eff / spec_22_pkg.tank.q_eff;
        let e_ratio = rep_22_pkg.corners[0].e_tank_1q_fj / rep_22_air.corners[0].e_tank_1q_fj;
        assert!((e_ratio / q_ratio - 1.0).abs() < 0.05);
        assert!(rep_22_pkg.corners[0].e_tank_1q_fj < rep_180_pkg.unwrap().corners[0].e_tank_1q_fj);
    }
}

#[test]
fn lab_retry_screening_fails_closed_on_damaged_db_populated_mirrors_and_exact_hz() {
    let work = tempdir().unwrap();
    let root = work.path();
    let mut spec = sample_spec(50.0, 0.05);
    spec.tank.f_target_hz = 16_100_000.0;
    let db = root.join("lab.db");
    assert!(screen(&spec, root, Some(root)).is_err());
    for mirror_name in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let mirror = root.join(mirror_name);
        fs::write(&mirror, "{}\n").unwrap();
        let err = screen(&spec, root, None).unwrap_err();
        assert!(err.contains("rebuild"), "{err}");
        fs::remove_file(mirror).unwrap();
    }
    fs::write(&db, "corrupt").unwrap();
    assert!(screen(&spec, root, None).is_err());
    fs::remove_file(&db).unwrap();

    let lab = tempdir().unwrap();
    recant_lab::log_card(
        lab.path(),
        json!({
            "card_id": "OSC-FREQ",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Blocked 16.1 MHz oscillator",
            "summary": "Exact integer Hz match",
            "reopen_condition": "Retune tank",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "f_hz", "eq": 16100000}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let err = screen(&spec, root, Some(lab.path())).unwrap_err();
    assert!(err.contains("blocked"), "{err}");
    spec.tank.f_target_hz = 16_200_000.0;
    assert!(screen(&spec, root, Some(lab.path())).is_ok());
}

#[test]
fn edge_and_nonfinite_inputs_return_typed_errors_without_panicking() {
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut s = sample_spec(50.0, 0.05);
        s.tank.l_eff_h = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.tank.q_eff = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.tank.f_target_hz = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.corners[0].g_m_start_s = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.corners[1].v_swing_v = bad;
        assert!(analyze(&s).is_err());
    }
    let mut dup = sample_spec(50.0, 0.05);
    dup.corners[2].corner = CornerKind::Tt;
    assert!(analyze(&dup).is_err());

    let mut overcap = sample_spec(50.0, 0.05);
    overcap.corners[0].c_core_f = overcap.tank.c_total_f * 1.1;
    assert!(analyze(&overcap).is_err());

    let mut overdamped = sample_spec(50.0, 0.05);
    overdamped.corners[0].c_core_f = overdamped.tank.c_total_f;
    overdamped.corners[0].r_on_eff_ohm = 1e6;
    assert!(analyze(&overdamped).is_err());
}
