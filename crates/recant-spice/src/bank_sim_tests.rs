use super::*;
use crate::bank::{C_REF, PICKS, QModel};
use crate::bank_lock::SUSTAINER;

#[test]
fn expm_of_a_rotation() {
    let w = 0.7;
    let e = expm(&[0.0, -w, w, 0.0], 2);
    assert!((e[0] - w.cos()).abs() < 1e-14 && (e[2] - w.sin()).abs() < 1e-14);
    let e = expm(&[-40.0, 0.0, 0.0, 0.0], 2);
    assert!((e[0] / (-40f64).exp() - 1.0).abs() < 1e-8);
}

#[test]
fn charge_sharing() {
    let mut x = vec![1.0, 1.0, 1.0];
    let lost = switch(&mut x, 1.0, (0.0, 0.0), (1.0, 0.0));
    assert!((x[0] - 0.5).abs() < 1e-15 && (lost - 0.25).abs() < 1e-15);
    let mut x = vec![1.0, 1.0, 1.0];
    let lost = switch(&mut x, 1.0, (2.0, 0.0), (1.0, 0.0));
    assert!((lost - 0.5).abs() < 1e-15 && (x[0] - 1.0).abs() < 1e-15);
}

#[test]
fn stepper_phi_matches_direct_expm_and_switches_loads() {
    let load = |c| Load { c, tau: 1e-11 };
    let d = Design::new(PICKS[0], (load(C_REF), load(0.0)), QModel::Equal);
    let steps = 40;
    let h = 1.0 / d.pick.f / steps as f64;
    let st = Stepper::new(&d, d.trim, h);
    let (a, b) = system(&d, d.trim);
    let a_h: Vec<f64> = a.iter().map(|x| x * h).collect();
    let direct_phi = expm(&a_h, b.len());
    for (got, want) in st.phi.iter().zip(&direct_phi) {
        assert!((got - want).abs() <= 1e-14 * want.abs().max(1.0));
    }
    let cycles = [
        (C_REF, 0.0),
        (C_REF, 0.0),
        (0.5 * C_REF, 0.5 * C_REF),
        (C_REF, 0.0),
    ];
    let plan = Plan {
        design: &d,
        tau: 1e-11,
        cycles: &cycles,
        sustainer: &SUSTAINER,
        steps,
        drift_ppm: 0.0,
    };
    let out = run(&plan);
    assert_eq!(out.len(), cycles.len());
    let mut prev_stored = stored_at_start(&d, 0.0);
    for c in &out {
        assert!(c.stored.is_finite() && c.res.is_finite());
        let loss = c.res + c.cell + c.ballast_rc + c.shared;
        let residual = (c.sustained - loss - (c.stored - prev_stored)).abs();
        assert!(
            residual < 1e-4 * c.delivered,
            "{residual:e} vs {:e}",
            c.delivered
        );
        prev_stored = c.stored;
    }
    assert!((out[0].mean - 0.5 * d.pick.vdd).abs() < 0.02);
    assert_eq!(out[0].shared, 0.0);
    assert_eq!(out[1].shared, 0.0);
    assert!(out[2].shared > 0.0);
    assert!(out[3].shared > 0.0);
}
