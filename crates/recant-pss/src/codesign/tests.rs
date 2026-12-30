use super::*;
use recant_em3d::{ReferencePlane::*, evaluate_with_plane};
use tempfile::tempdir;

const AIR: Geometry = Geometry {
    family: Family::Air,
    radius_m: 0.015,
    width_m: 0.001,
    thickness_m: 0.001,
    pitch_m: 0.0015,
    turns: 16,
};
const PACKAGE: Geometry = Geometry {
    family: Family::Package,
    radius_m: 0.0015,
    width_m: 75e-6,
    thickness_m: 75e-6,
    pitch_m: 112.5e-6,
    turns: 8,
};
const PLANE: ReferencePlane = SolidCopper {
    height_m: 250e-6,
    thickness_m: 35e-6,
};

fn custom(geometry: Geometry, plane: ReferencePlane) -> CoilSource {
    CoilSource::Custom { geometry, plane }
}

#[test]
fn physical_admittance_matches_four_phase_loss_and_inverse_q_limit() {
    let hz = 10e6;
    let omega = TAU * hz;
    let peak = crate::circuit::fredkin(&[5], false).amplitudes().1;
    let mut losses = Vec::new();
    for plane in [KeepOut, PLANE] {
        let p = evaluate_with_plane(PACKAGE, hz, plane).unwrap();
        let coil = Coil::physical(custom(PACKAGE, plane), &[], hz).unwrap();
        let c_res = 1. / (omega * omega * coil.l_eff_h);
        let x = omega * p.l_h;
        let den = x * x + p.r_ac_ohm.powi(2);
        let g = p.r_ac_ohm / den + p.g_loss_s;
        assert!((c_res / (x / den / omega - p.c_p_f) - 1.).abs() < 1e-12);
        let stored = 4. * c_res * peak.powi(2) / 2.;
        let loss = tank_loss(stored, coil.q_eff);
        let port_work = 4. * peak.powi(2) * g / (2. * hz);
        assert!((loss / port_work - 1.).abs() < 1e-12);
        assert_eq!(tank_loss(stored, 2. * coil.q_eff), loss / 2.);
        let core = 49.97253064125686e-15;
        assert!(core + tank_loss(stored, 1e10) > core);
        assert_eq!(core + tank_loss(stored, 1e30), core);
        losses.push((coil.q_eff, loss));
    }
    assert!(losses[0].0 > losses[1].0 && losses[0].1 < losses[1].1);
}

#[test]
fn srf_requires_strict_twofold_headroom() {
    let hz = 50e6;
    let p = evaluate_with_plane(AIR, hz, KeepOut).unwrap();
    assert!(p.f_srf_hz > hz && p.f_srf_hz < 2. * hz);
    let tmp = tempdir().unwrap();
    let err = evaluate_coupled(tmp.path(), hz, custom(AIR, KeepOut), None).unwrap_err();
    assert!(err.contains("SRF"));
    let coil = Coil::physical(custom(AIR, KeepOut), &[], 10e6).unwrap();
    let boundary = coil.srf_hz / 2.;
    assert!(coil.validate(boundary).is_err());
}

#[test]
fn invalid_plane_errors_are_preserved() {
    let tmp = tempdir().unwrap();
    let chip = Geometry {
        family: Family::Chip,
        radius_m: 600e-6,
        width_m: 50e-6,
        thickness_m: 5e-6,
        pitch_m: 75e-6,
        turns: 2,
    };
    let overlapping = SolidCopper {
        height_m: 25e-6,
        thickness_m: 35e-6,
    };
    let too_thin = SolidCopper {
        height_m: 250e-6,
        thickness_m: 1e-12,
    };
    for (geometry, plane, reason) in [
        (PACKAGE, overlapping, "invalid copper plane"),
        (PACKAGE, too_thin, "invalid copper plane"),
        (chip, PLANE, "substrate"),
    ] {
        let expected = evaluate_with_plane(geometry, 10e6, plane).unwrap_err();
        assert!(expected.contains(reason), "{expected}");
        let error = evaluate_coupled(tmp.path(), 10e6, custom(geometry, plane), None).unwrap_err();
        assert_eq!(error, expected);
    }
}

#[test]
fn one_mhz_package_and_thin_copper_solid_planes_succeed() {
    let grid_1m = optimize(1e6).unwrap();
    for (family, height_m) in [
        (Family::Air, 1.6e-3),
        (Family::Pcb, 1.6e-3),
        (Family::Package, 250e-6),
    ] {
        let keep = Coil::physical(
            CoilSource::Qualified {
                family,
                plane: KeepOut,
            },
            &grid_1m,
            1e6,
        )
        .unwrap();
        let solid = Coil::physical(
            CoilSource::Qualified {
                family,
                plane: SolidCopper {
                    height_m,
                    thickness_m: 35e-6,
                },
            },
            &grid_1m,
            1e6,
        )
        .unwrap();
        assert!(solid.l_eff_h > 0. && solid.l_eff_h < keep.l_eff_h);
        assert!(solid.q_eff > 0. && solid.q_eff < keep.q_eff);
        assert!(solid.r_plane_ohm > 0.);
        assert!(solid.srf_hz > 2e6);
    }
    let thin_10nm = SolidCopper {
        height_m: 250e-6,
        thickness_m: 10e-9,
    };
    let thin_1um = SolidCopper {
        height_m: 250e-6,
        thickness_m: 1e-6,
    };
    let c_10nm = Coil::physical(custom(PACKAGE, thin_10nm), &[], 10e6).unwrap();
    let c_1um = Coil::physical(custom(PACKAGE, thin_1um), &[], 10e6).unwrap();
    assert!(c_10nm.r_plane_ohm > 0. && c_10nm.r_plane_ohm < c_1um.r_plane_ohm);
    assert!(c_10nm.q_eff > c_1um.q_eff);
}

#[test]
fn frozen_coils_are_never_extrapolated() {
    let entries = coil::catalog().unwrap();
    let mut matched = 0;
    for e in entries {
        assert!(Coil::certified(&e, 10e6).is_err());
        if e["f_hz"] == 1e6 {
            let coil = Coil::certified(&e, 1e6).unwrap();
            let w = TAU * 1e6;
            let r = e["r_ac_ohm"].as_f64().unwrap();
            let x = w * e["l_h"].as_f64().unwrap();
            let g = r / (r * r + x * x);
            assert!((1. / (w * coil.l_eff_h * g * coil.q_eff) - 1.).abs() < 1e-6);
            matched += 1;
        }
    }
    assert_eq!(matched, 6);
}

#[test]
fn reference_uses_period_interpolation_only_between_controls() {
    for hz in [1e6, 10e6, 50e6, 100e6] {
        assert!(!core::reference(hz).unwrap().1);
    }
    let (a, _) = core::reference(10e6).unwrap();
    let (b, _) = core::reference(50e6).unwrap();
    let (mid, interpolated) = core::reference(1. / 60e-9).unwrap();
    assert!(interpolated);
    for i in 0..3 {
        assert!((mid[i] - (a[i] + b[i]) / 2.).abs() < 1e-10);
    }
    for f in [0.0, f64::NAN, f64::INFINITY, 500e6] {
        assert!(core::reference(f).is_err());
    }
}

#[test]
fn array_count_and_couple_guard_one_ulp_roundup_and_fail_closed_below_one_core() {
    let scale = 2_f64.powi(-43);
    let largest = 1.0_f64.next_up() * scale;
    let c_res_f = (3.0 + 2.0 * f64::EPSILON) * scale;
    assert_eq!((c_res_f / largest).floor(), 3.0);
    assert!(c_res_f - 3.0 * largest < 0.0);
    assert_eq!(array_count(c_res_f, largest).unwrap(), 2.0);
    assert!(array_count(largest.next_down(), largest).is_err());
    assert!(array_count(0.5 * largest, largest).is_err());
    assert!(array_count(0.0, largest).is_err());
    assert!(array_count(c_res_f, 0.0).is_err());

    let hz = 10e6;
    let mut cell = crate::sizing::BASE
        .circuit(&crate::circuit::fredkin(&[5], false))
        .unwrap();
    cell.hz = hz;
    let coil = Coil::physical(custom(PACKAGE, KeepOut), &[], hz).unwrap();
    let actual_c_res = ((TAU * hz).powi(2) * coil.l_eff_h).recip();
    let (k, load) = (2_u64..=64)
        .find_map(|k| {
            let candidate = actual_c_res / k as f64;
            [candidate, candidate.next_up()].into_iter().find_map(|l| {
                ((actual_c_res / l).floor() == k as f64 && actual_c_res - (k as f64) * l < 0.0)
                    .then_some((k, l))
            })
        })
        .unwrap();
    let sample_core = |load: f64| Core {
        name: "TT",
        temp_c: 27,
        bits: 9,
        rail_deviation_v: 0.01,
        phase_err_deg: 0.2,
        c_clk_f: [load; 4],
        e_core_fj: 50.0,
        e_tree_fj: 1.0,
        cmos_ref_fj: 872.885611,
        tellegen_pct: 0.0,
    };
    let point = couple(
        Coil::physical(custom(PACKAGE, KeepOut), &[], hz).unwrap(),
        &cell,
        &[sample_core(load)],
    )
    .unwrap();
    assert_eq!(point.n_cores, k - 1);
    assert!(point.corners[0].c_trim_f.iter().all(|&c| c >= 0.0));
    let peak = cell.amplitudes().1;
    let expected_stored = 4. * 0.5 * actual_c_res * peak.powi(2) * 1e15 / (k - 1) as f64;
    assert_eq!(point.e_stored_fj, expected_stored);
    assert!(couple(coil, &cell, &[sample_core(actual_c_res.next_up())]).is_err());
}

#[test]
fn dead_card_on_family_and_plane_filters_only_matching_candidates() {
    let tmp = tempdir().unwrap();
    let lab = tempdir().unwrap();
    recant_lab::log_card(
        lab.path(),
        serde_json::json!({
            "card_id":"PKG-SOLID","domain":"simulation","kind":"DEAD",
            "title":"Package over solid copper","summary":"Eddy loss failed",
            "reopen_condition":"Increase dielectric clearance",
            "measured":{"match_rules":[{"all":[
                {"field":"family","eq":"Package"},
                {"field":"plane","eq":"solid"}
            ]}]}
        }),
        None,
    )
    .unwrap();
    let (cell, screen) = core::screen(tmp.path(), 10e6, Some(lab.path())).unwrap();
    let screen = screen.unwrap();
    let qualified = screen_qualified(Some(&screen), &cell, Planes::Both).unwrap();
    let certified = screen_certified(Some(&screen), &cell).unwrap().entries;
    let labels: Vec<_> = qualified.iter().map(CoilSource::screen_labels).collect();
    assert_eq!(
        labels,
        vec![
            ("Air", "keepout"),
            ("Air", "solid"),
            ("Pcb", "keepout"),
            ("Pcb", "solid"),
            ("Package", "keepout"),
        ]
    );
    assert!(certified.is_empty());
    assert!(core::point_blocked(Some(&screen), &cell, &custom(PACKAGE, PLANE)).unwrap());
    assert!(!core::point_blocked(Some(&screen), &cell, &custom(PACKAGE, KeepOut)).unwrap());
    assert!(!core::point_blocked(Some(&screen), &cell, &custom(AIR, PLANE)).unwrap());
    assert!(
        !core::point_blocked(
            Some(&screen),
            &cell,
            &CoilSource::CertifiedInterfaceB { id: "c1".into() }
        )
        .unwrap()
    );

    let iface_lab = tempdir().unwrap();
    recant_lab::log_card(
        iface_lab.path(),
        serde_json::json!({
            "card_id":"IFACE-B","domain":"simulation","kind":"DEAD",
            "title":"Block Interface B","summary":"Exclude catalog",
            "reopen_condition":"Recertify catalog",
            "measured":{"match_rules":[{"all":[{"field":"family","eq":"InterfaceB"}]}]}
        }),
        None,
    )
    .unwrap();
    let (cell_1m, screen_1m) = core::screen(tmp.path(), 1e6, Some(iface_lab.path())).unwrap();
    let q_1m = screen_qualified(screen_1m.as_ref(), &cell_1m, Planes::KeepOut).unwrap();
    let c_1m = screen_certified(screen_1m.as_ref(), &cell_1m)
        .unwrap()
        .entries;
    assert_eq!(q_1m.len(), 3);
    assert!(c_1m.is_empty());

    let solid_lab = tempdir().unwrap();
    recant_lab::log_card(
        solid_lab.path(),
        serde_json::json!({
            "card_id":"SOLID-ALL","domain":"simulation","kind":"DEAD",
            "title":"Block solid plane","summary":"No solid planes",
            "reopen_condition":"Retest plane",
            "measured":{"match_rules":[{"all":[{"field":"plane","eq":"solid"}]}]}
        }),
        None,
    )
    .unwrap();
    let err = run_codesign(tmp.path(), 10e6, Planes::Solid, Some(solid_lab.path())).unwrap_err();
    assert!(err.contains("blocked all codesign points"));
}

#[test]
fn report_json_documents_two_word_cmos_control_and_advantage_scope() {
    let report = CodesignReport {
        f_hz: 10e6,
        cmos_interpolated: false,
        points: Vec::new(),
        off_frequency: Vec::new(),
    }
    .json();
    let cmos = report["cmos_control"].as_str().unwrap();
    assert!(cmos.contains("2-word") && cmos.contains("140-MOS") && cmos.contains("6 flip-flops"));
    let basis = report["energy_basis"].as_str().unwrap();
    assert!(
        basis.contains("system_advantage_x")
            && basis.contains("core_tank_advantage_x")
            && basis.contains("oscillator driver")
            && basis.contains("clock-tree distribution")
    );
    let notes = report["notes"].as_array().unwrap();
    assert!(notes.iter().any(|v| {
        let s = v.as_str().unwrap();
        s.contains("2-word 140-MOS") && s.contains("6 flip-flops")
    }));
    assert!(notes.iter().any(|v| {
        let s = v.as_str().unwrap();
        s.contains("core_tank_advantage_x")
            && s.contains("system_advantage_x")
            && s.contains("oscillator driver")
            && s.contains("clock-tree distribution")
    }));
}
