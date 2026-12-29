use crate::{Result, coils::Coil};
use std::f64::consts::{PI, TAU};

const MU: f64 = 4e-7 * PI;
const W: f64 = TAU * 1e6;

fn litz(temp: f64, n: f64, strands: f64, pitch: f64, length: f64, layers: f64) -> f64 {
    let rho = 1.7241e-8 * (1. + 0.00393 * (temp - 20.));
    let delta = (2. * rho / (W * MU)).sqrt();
    let dc = (n * length + 0.04) * 1.04 * rho / (strands * PI * (39.9e-6_f64 / 2.).powi(2));
    let h = 39.9e-6 * PI.sqrt() / 2.;
    let a = h / delta * (h * strands.sqrt() / pitch).sqrt();
    let b = 2. * a;
    let skin = a * (b.sinh() + b.sin()) / (b.cosh() - b.cos());
    let prox =
        b * (layers * layers * strands - 1.) / 3. * (a.sinh() - a.sin()) / (a.cosh() + a.cos());
    dc * (skin + prox)
}

fn model(name: &str, n: f64, t: f64) -> Coil {
    let (l_h, rac_ohm, rcore_ohm, cp_f) = match name {
        "rm8" => {
            let mu = if t <= -40. {
                900. + 100. * (t + 55.).max(0.) / 15.
            } else if t <= 27. {
                1000. + 500. * (t + 40.) / 67.
            } else {
                1500. + 190. * (t - 27.).min(98.) / 98.
            };
            let eff = 1. / (1. / mu + 0.001 / 0.038);
            let l = MU * 64e-6 * n.powi(2) * eff / 0.038;
            let cp = 1.2e-12 + 8.8541878128e-12 * 2.1 * 0.042 * 0.0084 * (n / 48.) / 0.00035 / 3.;
            let q = PI * 1e6 * 0.05_f64.powi(2) / (MU * 1500. * 475e3) * mu / eff;
            (l, litz(t, n, 30., 0.00035, 0.042, 2.), W * l * q, cp)
        }
        "air" => {
            let l = 625. * n.powi(2) / 25.4 / (225. + 10. * n * 0.0009 * 1000.)
                * 1e-6
                * (1. + 7.5e-6 * (t - 27.));
            (
                l,
                litz(t, n, 100., 0.0009, (PI * 0.05).hypot(0.0009), 1.),
                1e15,
                2.85e-12,
            )
        }
        _ => {
            let l = 24e-9 * (38.16 / 40.) * n.powi(2) * (1. + 0.0005 * (t - 27.));
            (
                l,
                0.98121 * n / 84. * (1. + 0.0039 * (t - 27.)),
                W * l * 38.16 / 0.47,
                1.5874e-12,
            )
        }
    };
    Coil {
        l_h,
        rac_ohm,
        rcore_ohm,
        cp_f,
    }
}

pub(crate) fn design(name: &str, target: f64, temp: f64) -> Result<Coil> {
    let base = match name {
        "rm8" => 48.,
        "air" => 78.,
        "toroid67" => 84.,
        _ => return Err("unknown winding".into()),
    };
    let (mut low, mut high) = (base * 0.2, base * 4.);
    if target < model(name, low, 27.).l_h || target > model(name, high, 27.).l_h {
        return Err("winding out of range".into());
    }
    for _ in 0..60 {
        let mid = (low + high) / 2.;
        if model(name, mid, 27.).l_h < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    Ok(model(name, high.round_ties_even(), temp))
}
