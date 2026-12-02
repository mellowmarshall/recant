//! What the package sweeps measured (issue #1094): each point's steady
//! window beside its phasor steady state, η on #142's basis, and the
//! ceilings on `R_pkg` for an η target.
//!
//! **Scale.** The package carries the load's current, `|I_k| ≈ ω_k C_L
//! |V_k|`, so `E_pkg ∝ R_pkg C_L²` while the bank's loss and `C_T V²` go
//! as `C`: for a domain whose bank and load scale together, η depends on
//! `R_pkg` only through `τ_pkg = R_pkg C_L`. A ceiling found on the
//! reference bank ([`crate::bank::C_REF`]) holds for a domain of load `C`
//! at `R_pkg · C_REF / C` ([`scaled`]).

use crate::bank_burst::Bench;
use crate::bank_pkg::{Drive, Energies, Package, PkgBench};
use crate::bank_pkg_trace::Window;

/// The domain load the ceilings are scaled to ([`scaled`]), F.
pub const DOMAIN_C: f64 = 1e-9;

/// One live point of a sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// The package.
    pub pkg: Package,
    /// The Q scale.
    pub q: f64,
    /// The drive.
    pub drive: Drive,
    /// The phasor steady state's energies.
    pub model: Energies,
    /// ngspice's steady window.
    pub live: Window,
    /// `C_T V²`, J.
    pub ct_v2: f64,
}

impl Point {
    /// The point of bench `p` and its window `live`.
    pub fn of(p: &PkgBench, q: f64, live: Window) -> Point {
        Point {
            pkg: p.pkg,
            q,
            drive: p.drive,
            model: p.energies(),
            live,
            ct_v2: p.ct_v2(),
        }
    }

    /// `η_bank`: 1 − motional loss / `C_T V²`.
    pub fn eta_bank(&self) -> f64 {
        1.0 - self.live.bank / self.ct_v2
    }

    /// `η_total`: 1 − (motional + package loss) / `C_T V²`.
    pub fn eta_total(&self) -> f64 {
        1.0 - (self.live.bank + self.live.pkg) / self.ct_v2
    }

    /// The largest relative gap of the window's energies (delivered,
    /// bank, package, load, stored) from the phasor model's.
    pub fn model_gap(&self) -> f64 {
        let (m, l) = (&self.model, &self.live);
        [
            (l.delivered, m.delivered),
            (l.bank, m.bank),
            (l.pkg, m.pkg),
            (l.load, m.load),
            (l.stored, m.stored),
        ]
        .iter()
        .filter(|(_, m)| *m != 0.0)
        .map(|(l, m)| (l / m - 1.0).abs())
        .fold(0.0, f64::max)
    }

    /// The point's markdown table row ([`HEADER`]).
    pub fn row(&self) -> String {
        let l = &self.live;
        let fj = 1e15;
        format!(
            "| {:.3} | {:.1} | {:.0} | {:?} | {:.3} | {:.3} | {:.3} | {:.3} | {:.4} | {:.2} | {:.5} | {:.5} | {:.2e} | {:.2e} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
            self.pkg.r,
            self.pkg.l * 1e9,
            self.q * crate::bank::Q,
            self.drive,
            l.delivered * fj,
            l.bank * fj,
            l.pkg * fj,
            l.load * fj,
            l.stored * 1e12,
            l.stored / l.delivered,
            self.eta_bank(),
            self.eta_total(),
            l.residual,
            self.model_gap(),
            l.rail_vs_target * 1e3,
            l.rail_vs_trapezoid * 1e3,
            l.drop * 1e3,
            l.overshoot * 1e3,
            l.ripple * 1e3,
        )
    }
}

/// The header of [`Point::row`]'s table.
pub const HEADER: &str = "| R_pkg (Ω) | L_pkg (nH) | Q | drive | E_sus (fJ) | E_bank (fJ) | E_pkg (fJ) | E_load (fJ) | E_stored (pJ) | E_stored/E_sus | η_bank | η_total | residual | vs phasor | rail−target RMS (mV) | rail−trapezoid RMS (mV) | drop RMS (mV) | overshoot (mV) | flat-top p-p (mV) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|";

/// `R_pkg` on the reference load scaled to a domain of load
/// [`DOMAIN_C`] at the same `τ_pkg`, Ω.
pub fn scaled(b: &Bench, r: f64) -> f64 {
    r * b.load.c / DOMAIN_C
}

/// The trimmed phasor model's `η_total` of bench `b` behind `pkg` at Q
/// scale `q`.
pub fn eta_model(b: &Bench, pkg: Package, q: f64) -> f64 {
    let p = PkgBench::trimmed(b, pkg, q);
    let e = p.energies();
    1.0 - (e.bank + e.pkg) / p.ct_v2()
}

/// Bisection to 1e-9 of the root of decreasing `f` in `lo..hi`
/// (logarithmic: both positive).
fn bisect(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> Option<f64> {
    if f(lo) < 0.0 || f(hi) > 0.0 {
        return None;
    }
    while hi / lo - 1.0 > 1e-9 {
        let mid = (lo * hi).sqrt();
        if f(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((lo * hi).sqrt())
}

/// The `R_pkg` (with `L_pkg = l`, Q scale `q`, trimmed) at which `η_total`
/// falls to `eta`, Ω (none outside 1 mΩ–1 MΩ).
pub fn r_pkg_max(b: &Bench, eta: f64, l: f64, q: f64) -> Option<f64> {
    bisect(1e-3, 1e6, |r| eta_model(b, Package { r, l }, q) - eta)
}

/// The Q scale at which the motional loss equals the package's behind
/// `pkg` (trimmed), none outside 1e-3–1e3.
pub fn q_crossover(b: &Bench, pkg: Package) -> Option<f64> {
    bisect(1e-3, 1e3, |q| {
        let e = PkgBench::trimmed(b, pkg, q).energies();
        e.bank - e.pkg
    })
}

/// The phasor model's RMS of the rail less the target wave, V.
pub fn rail_error(p: &PkgBench) -> f64 {
    p.steady()
        .iter()
        .map(|h| 0.5 * (h.rail - p.d.target(h.k)).abs().powi(2))
        .sum::<f64>()
        .sqrt()
}
