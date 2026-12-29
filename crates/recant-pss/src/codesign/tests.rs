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
    let thin = SolidCopper {
        height_m: 250e-6,
        thickness_m: 10e-9,
    };
    for (geometry, plane, reason) in [
        (PACKAGE, thin, "strong-screening"),
        (chip, PLANE, "substrate"),
    ] {
        let expected = evaluate_with_plane(geometry, 10e6, plane).unwrap_err();
        assert!(expected.contains(reason));
        let error = evaluate_coupled(tmp.path(), 10e6, custom(geometry, plane), None).unwrap_err();
        assert_eq!(error, expected);
    }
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
