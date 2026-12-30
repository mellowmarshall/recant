use super::*;
use recant_em3d::{
    Family, Geometry, Performance, ReferencePlane, evaluate_with_plane, optimize_family,
};
use serde_json::json;
use std::fs;
use tempfile::tempdir;

fn sample_spec(q_eff: f64, gm_start_s: f64) -> OscScreenSpec {
    let f_hz: u64 = 10_000_000;
    let f = f_hz as f64;
    let l = 153.606e-9;
    let c = (TAU * f).powi(2).recip() / l;
    let n_cores = 20_000_u64;
    let n_f = n_cores as f64;
    OscScreenSpec {
        node: OscNode::Gf180,
        family: Some(OscFamily::Package),
        plane: Some(OscPlane::KeepOut),
        gm_source: "explicit_api".into(),
        load_provenance: "[S] GF180_PSS_FREDKIN_SEED5_PRESET".into(),
        tank: TankInput {
            l_eff_h: l,
            c_total_f: c,
            q_eff,
            f_target_hz: f_hz,
            phases: 4,
            n_cores,
        },
        corners: [
            CornerLoad {
                corner: CornerKind::Tt,
                temp_c: 27,
                r_on_eff_ohm: 5530.0 / n_f,
                c_core_f: 77.832e-15 * n_f,
                v_swing_v: 1.9,
                gm_start_s,
                i_leak_a: 8.7e-9 * n_f,
            },
            CornerLoad {
                corner: CornerKind::Ss,
                temp_c: -40,
                r_on_eff_ohm: 8350.0 / n_f,
                c_core_f: 75.564e-15 * n_f,
                v_swing_v: 1.9,
                gm_start_s: gm_start_s * 0.78,
                i_leak_a: 4.1e-9 * n_f,
            },
            CornerLoad {
                corner: CornerKind::Ff,
                temp_c: 125,
                r_on_eff_ohm: 3680.0 / n_f,
                c_core_f: 81.390e-15 * n_f,
                v_swing_v: 1.9,
                gm_start_s: gm_start_s * 1.18,
                i_leak_a: 92.1e-9 * n_f,
            },
        ],
        exact_l_nh: None,
        exact_c_pf: None,
    }
}

#[test]
fn exact_inverse_q_scaling_energy_conservation_leakage_and_gm_proportionality() {
    let base = analyze(&sample_spec(25.0, 0.05)).unwrap();
    let dbl_q = analyze(&sample_spec(50.0, 0.05)).unwrap();
    let quad_q = analyze(&sample_spec(100.0, 0.05)).unwrap();
    let dbl_gm = analyze(&sample_spec(25.0, 0.10)).unwrap();
    assert_eq!(base.corners.len(), 3);
    assert_eq!(
        base.corners.iter().map(|c| c.corner).collect::<Vec<_>>(),
        vec![CornerKind::Tt, CornerKind::Ss, CornerKind::Ff]
    );
    let i_leak_per_core = [8.7e-9, 4.1e-9, 92.1e-9];
    for i in 0..3 {
        let b = &base.corners[i];
        let d = &dbl_q.corners[i];
        let q = &quad_q.corners[i];
        let g2 = &dbl_gm.corners[i];
        assert!((d.e_tank_1q_fj / b.e_tank_1q_fj - 0.5).abs() < 1e-12);
        assert!((q.e_tank_1q_fj / b.e_tank_1q_fj - 0.25).abs() < 1e-12);
        assert!((d.e_core_ohmic_fj / b.e_core_ohmic_fj - 1.0).abs() < 1e-12);
        assert!((d.e_leakage_fj / b.e_leakage_fj - 1.0).abs() < 1e-12);
        let expected_leak_fj = 1.9 * i_leak_per_core[i] / b.f_osc_hz * 1e15;
        assert!((b.e_leakage_fj / expected_leak_fj - 1.0).abs() < 1e-12);
        assert!((b.m_start / (b.gm_start_s * b.r_p_eff_ohm) - 1.0).abs() < 1e-12);
        assert!((g2.m_start / (2.0 * b.m_start) - 1.0).abs() < 1e-12);
        assert!(q.q_loaded > d.q_loaded && d.q_loaded > b.q_loaded);
        assert!(q.m_start > d.m_start && d.m_start > b.m_start);
        assert!(q.gm_crit_s < d.gm_crit_s && d.gm_crit_s < b.gm_crit_s);
        let amp = 0.5 * 1.9;
        let stored_fj = 4.0 * 0.5 * b.c_eff_f * amp * amp * 1e15 / 20_000.0;
        let ac_loss = b.e_tank_1q_fj + b.e_core_ohmic_fj;
        let from_q_loaded = TAU * stored_fj / b.q_loaded;
        assert!((ac_loss / from_q_loaded - 1.0).abs() < 1e-12);
        assert!(b.hb_residual < 1e-12);
    }
}

#[test]
fn low_q_one_mhz_exact_parallel_resistance_and_srf_guard() {
    let f_hz = 1_000_000_u64;
    let w = TAU * f_hz as f64;
    let l_s = 85.356e-9;
    let q_s = 1.62;
    let r_s = w * l_s / q_s;
    let synthetic_low_q = Performance {
        design: Geometry {
            family: Family::Package,
            radius_m: 1.5e-3,
            width_m: 75e-6,
            thickness_m: 75e-6,
            pitch_m: 112.5e-6,
            turns: 8,
        },
        f_hz: f_hz as f64,
        l_h: l_s,
        r_dc_ohm: r_s * 0.5,
        r_ac_cu_ohm: r_s * 0.7,
        r_plane_ohm: r_s * 0.3,
        r_ac_ohm: r_s,
        g_loss_s: 0.0,
        interturn_f: 0.0,
        shield_f: 0.0,
        terminals_f: 0.0,
        c_p_f: 0.0,
        f_srf_hz: 700e6,
        q_winding: q_s,
        q_eff: q_s,
        delta_t_k: 0.01,
        loss_w: 1e-5,
        theta_k_w: 100.0,
    };
    let tank = TankInput::from_em3d(&synthetic_low_q, 4, 1).unwrap();
    let expected_l_eff = l_s * (1.0 + 1.0 / (q_s * q_s));
    assert!((tank.l_eff_h / expected_l_eff - 1.0).abs() < 1e-12);
    let expected_rp = r_s * (1.0 + q_s * q_s);
    let wrong_rp_q2 = r_s * q_s * q_s;
    assert!((wrong_rp_q2 / expected_rp - 1.0).abs() > 0.27);
    let rp_from_tank = w * tank.l_eff_h * tank.q_eff;
    assert!((rp_from_tank / expected_rp - 1.0).abs() < 1e-12);

    let spec = calibrated_spec_from_perf(
        OscNode::Gf180,
        &synthetic_low_q,
        ReferencePlane::SolidCopper {
            height_m: 250e-6,
            thickness_m: 35e-6,
        },
        0.050,
        "explicit_api",
    )
    .unwrap();
    let rep = analyze(&spec).unwrap();
    assert!((rep.corners[0].r_p_tank_ohm / expected_rp - 1.0).abs() < 1e-3);
    assert!(rep.low_q_collapse_risk);
    assert!(!rep.startup_passed);
    assert!(rep.min_startup_margin < 0.2);

    let pkg_1m = optimize_family(Family::Package, 1e6).unwrap().best.unwrap();
    let solid_1m = evaluate_with_plane(
        pkg_1m.design,
        1e6,
        ReferencePlane::SolidCopper {
            height_m: 250e-6,
            thickness_m: 35e-6,
        },
    )
    .unwrap();
    let tank_real = TankInput::from_em3d(&solid_1m, 4, 1).unwrap();
    let x_real = w * solid_1m.l_h;
    let g_real =
        solid_1m.r_ac_ohm / (solid_1m.r_ac_ohm.powi(2) + x_real * x_real) + solid_1m.g_loss_s;
    let expected_rp_real = g_real.recip();
    let actual_rp_real = w * tank_real.l_eff_h * tank_real.q_eff;
    assert!((actual_rp_real / expected_rp_real - 1.0).abs() < 1e-9);
    assert!((actual_rp_real / (solid_1m.r_ac_ohm * solid_1m.q_eff.powi(2)) - 1.0).abs() > 0.25);

    let mut bad_srf = synthetic_low_q;
    bad_srf.f_srf_hz = 2.0 * f_hz as f64;
    assert!(
        TankInput::from_em3d(&bad_srf, 4, 1)
            .unwrap_err()
            .contains("SRF")
    );
    bad_srf.f_srf_hz = 0.9 * f_hz as f64;
    assert!(
        TankInput::from_em3d(&bad_srf, 4, 1)
            .unwrap_err()
            .contains("SRF")
    );
}

#[test]
fn barkhausen_margin_exact_boundary_one_point_five_and_low_q_flag() {
    let tmp = tempdir().unwrap();
    let mut probe = sample_spec(24.25, 0.1);
    for c in &mut probe.corners {
        c.gm_start_s = 0.1;
    }
    let baseline = analyze(&probe).unwrap();
    let worst_gm_crit = baseline
        .corners
        .iter()
        .map(|c| c.gm_crit_s)
        .fold(0.0_f64, f64::max);

    let mut below = probe.clone();
    for c in &mut below.corners {
        c.gm_start_s = 1.49 * worst_gm_crit;
    }
    let rep_below = analyze(&below).unwrap();
    assert!(!rep_below.startup_passed);
    assert!((rep_below.min_startup_margin - 1.49).abs() < 1e-9);
    assert!(rep_below.corner_collapse_risk);
    let err = screen(&below, tmp.path(), None).unwrap_err();
    assert!(
        err.contains("failed closed") && err.contains("M_start"),
        "{err}"
    );

    let mut above = probe.clone();
    for c in &mut above.corners {
        c.gm_start_s = 1.51 * worst_gm_crit;
    }
    let rep_above = screen(&above, tmp.path(), None).unwrap();
    assert!(rep_above.startup_passed);
    assert!((rep_above.min_startup_margin - 1.51).abs() < 1e-9);
    assert!(!rep_above.low_q_collapse_risk);

    let low_q_spec = sample_spec(3.5, 0.5);
    let rep_low_q = analyze(&low_q_spec).unwrap();
    assert!(rep_low_q.startup_passed);
    assert!(rep_low_q.low_q_collapse_risk);
    assert!(rep_low_q.corner_collapse_risk);
}

#[test]
fn validates_gf180_and_22fdx_preset_10_50_100_mhz_one_over_q_scaling() {
    let gf180_refs = [
        (10_000_000_u64, 474.908, 111.244, 24.247),
        (50_000_000_u64, 679.777, 207.256, 56.382),
        (100_000_000_u64, 704.907, 195.969, 78.947),
    ];
    for &(f_hz, q_air, q_pcb, q_pkg) in &gf180_refs {
        let grid = recant_em3d::optimize(f_hz as f64).unwrap();
        let mut prev_tank_e = 0.0;
        let mut rep_180_pkg = None;
        for (fam, ref_q) in [
            (OscFamily::Air, q_air),
            (OscFamily::Pcb, q_pcb),
            (OscFamily::Package, q_pkg),
        ] {
            let best = grid
                .iter()
                .find(|s| s.family == fam.em3d())
                .and_then(|s| s.best.as_ref())
                .unwrap();
            let spec = calibrated_spec_from_perf(
                OscNode::Gf180,
                best,
                ReferencePlane::KeepOut,
                0.20,
                "explicit_api",
            )
            .unwrap();
            assert_eq!(spec.load_provenance, "[S] GF180_PSS_FREDKIN_SEED5_PRESET");
            assert!((spec.tank.q_eff / ref_q - 1.0).abs() < 1e-3);
            let rep = analyze(&spec).unwrap();
            let tt = &rep.corners[0];
            assert!(tt.e_tank_1q_fj > prev_tank_e);
            prev_tank_e = tt.e_tank_1q_fj;
            let solid_plane = ReferencePlane::SolidCopper {
                height_m: if fam == OscFamily::Package {
                    250e-6
                } else {
                    1.6e-3
                },
                thickness_m: 35e-6,
            };
            let solid_spec =
                calibrated_spec_from_grid(OscNode::Gf180, f_hz, fam, solid_plane, &grid, 0.20)
                    .unwrap();
            let solid_rep = analyze(&solid_spec).unwrap();
            assert!(solid_rep.corners[0].e_tank_1q_fj > tt.e_tank_1q_fj);
            assert!(solid_rep.corners[0].q_loaded < tt.q_loaded);
            if fam == OscFamily::Package {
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
        let spec_22_air = calibrated_spec_from_perf(
            OscNode::Gf22Fdx,
            air_best,
            ReferencePlane::KeepOut,
            0.20,
            "explicit_api",
        )
        .unwrap();
        let spec_22_pkg = calibrated_spec_from_perf(
            OscNode::Gf22Fdx,
            pkg_best,
            ReferencePlane::KeepOut,
            0.20,
            "explicit_api",
        )
        .unwrap();
        assert_eq!(spec_22_air.load_provenance, "[I] ANALYTICAL_ESTIMATE_22FDX");
        let rep_22_air = analyze(&spec_22_air).unwrap();
        let rep_22_pkg = analyze(&spec_22_pkg).unwrap();
        let q_ratio = spec_22_air.tank.q_eff / spec_22_pkg.tank.q_eff;
        let e_ratio = rep_22_pkg.corners[0].e_tank_1q_fj / rep_22_air.corners[0].e_tank_1q_fj;
        assert!((e_ratio / q_ratio - 1.0).abs() < 0.06);
        assert!(rep_22_pkg.corners[0].e_tank_1q_fj < rep_180_pkg.unwrap().corners[0].e_tank_1q_fj);
    }
}

#[test]
fn lab_retry_screening_checks_electrical_identity_exact_hz_and_mirrors() {
    let work = tempdir().unwrap();
    let root = work.path();
    let mut spec = sample_spec(25.0, 0.08);
    spec.tank.f_target_hz = 16_100_000;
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
            "card_id": "OSC-GM-LOW",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Low gm startup failure",
            "summary": "Block 80 mS startup design on low Q",
            "reopen_condition": "Increase driver transconductance or tank Q",
            "measured": {"match_rules": [{"all": [
                {"field": "mode", "eq": "osc_screen"},
                {"field": "gm_start_s", "lte": 0.08},
                {"field": "q_eff", "lt": 30.0}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let err = screen(&spec, root, Some(lab.path())).unwrap_err();
    assert!(err.contains("blocked"), "{err}");

    let upgraded_gm = sample_spec(25.0, 0.16);
    assert!(screen(&upgraded_gm, root, Some(lab.path())).is_ok());

    let upgraded_q = sample_spec(50.0, 0.08);
    assert!(screen(&upgraded_q, root, Some(lab.path())).is_ok());

    let hz_lab = tempdir().unwrap();
    recant_lab::log_card(
        hz_lab.path(),
        json!({
            "card_id": "OSC-GT-10M",
            "domain": "simulation",
            "kind": "DEAD",
            "title": "Above 10 MHz blocked",
            "summary": "Exact integer Hz threshold",
            "reopen_condition": "Re-qualify above 10 MHz",
            "measured": {"match_rules": [{"all": [
                {"field": "f_target_hz", "gt": 10000000}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let mut at_10m = sample_spec(50.0, 0.08);
    at_10m.tank.f_target_hz = 10_000_000;
    assert!(screen(&at_10m, root, Some(hz_lab.path())).is_ok());
    at_10m.tank.f_target_hz = 10_000_001;
    assert!(screen(&at_10m, root, Some(hz_lab.path())).is_err());

    let mut no_family = sample_spec(50.0, 0.08);
    no_family.family = None;
    let err = screen(&no_family, root, Some(lab.path())).unwrap_err();
    assert!(err.contains("explicit coil family"), "{err}");

    let mut no_plane = sample_spec(50.0, 0.08);
    no_plane.plane = None;
    let err = screen(&no_plane, root, Some(lab.path())).unwrap_err();
    assert!(err.contains("explicit coil family"), "{err}");

    assert_eq!(spec::parse_scaled_decimal("51", -3).unwrap(), 0.051);
    assert_eq!(
        spec::parse_scaled_decimal("45.001447200775146484375", -3).unwrap(),
        "0.045001447200775146484375".parse::<f64>().unwrap()
    );
    assert_eq!(spec::parse_scaled_decimal("61e-9", 9).unwrap(), 61.0);
    assert_eq!(
        spec::parse_scaled_decimal("5.9604644775390625e-8", 9).unwrap(),
        59.604644775390625
    );
    assert_eq!(spec::parse_scaled_decimal("1e-9", 12).unwrap(), 1000.0);
    assert_eq!(
        spec::parse_scaled_decimal("9.895302355289459228515625e-10", 12).unwrap(),
        "989.5302355289459228515625".parse::<f64>().unwrap()
    );
}

#[test]
fn strict_json_parser_and_exact_mhz_reject_malformed_and_edge_inputs() {
    assert_eq!(parse_mhz_to_exact_hz("10").unwrap(), 10_000_000);
    assert_eq!(parse_mhz_to_exact_hz("16.1").unwrap(), 16_100_000);
    assert_eq!(parse_mhz_to_exact_hz("4.1").unwrap(), 4_100_000);
    assert_eq!(parse_mhz_to_exact_hz("0.5").unwrap(), 500_000);
    assert_eq!(parse_mhz_to_exact_hz("10.000001").unwrap(), 10_000_001);
    for bad_mhz in [
        "0",
        "-1",
        "NaN",
        "inf",
        "10.0000004",
        "1e15",
        "9007199255",
        "10.",
        "",
    ] {
        assert!(parse_mhz_to_exact_hz(bad_mhz).is_err(), "{bad_mhz}");
    }

    assert_eq!(OscNode::parse("gf180mcu").unwrap(), OscNode::Gf180);
    assert_eq!(OscNode::parse("22nm").unwrap(), OscNode::Gf22Fdx);
    assert!(OscNode::parse("bogus").is_err());
    assert!(OscFamily::parse("chip").is_err());
    assert!(OscPlane::parse("thin").is_err());

    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut s = sample_spec(50.0, 0.05);
        s.tank.l_eff_h = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.tank.q_eff = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.corners[0].gm_start_s = bad;
        assert!(analyze(&s).is_err());
        let mut s = sample_spec(50.0, 0.05);
        s.corners[1].v_swing_v = bad;
        assert!(analyze(&s).is_err());
    }
    let mut bad_hz = sample_spec(50.0, 0.05);
    bad_hz.tank.f_target_hz = 0;
    assert!(analyze(&bad_hz).is_err());
    bad_hz.tank.f_target_hz = MAX_EXACT_HZ + 1;
    assert!(analyze(&bad_hz).is_err());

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
