//! The samples of a package deck ([`crate::bank_pkg`]) and its steady
//! window (issue #1094).
//!
//! As [`crate::bank_burst_trace`]: the deck's initial conditions at
//! `t = 0` in front of ngspice's samples, and over each cycle the
//! trapezoid sums of the sustainer's power `v(n) i_s`, the motional loss
//! `Σ R_m i_m²`, the package's `R_pkg i_L²` and the data load's
//! `R_L i_L²` (the package and the load carry one current), with the
//! stored energy (`L_pkg`'s too) at the cycle's end and its mean.
//!
//! **The rail.** Over the window's last cycle: the RMS of the rail less
//! the target wave ([`Design::target_at`]) and less the ideal trapezoid
//! ([`trapezoid`]), the RMS of the package's drop `v(n) − v(r)`, the
//! rail's peak above the high rail and its peak-to-peak ripple on the
//! flat top (`|θ| ≤ π/2 − π r/c`).

use crate::asap7;
use crate::bank::{Design, ramp_fraction};
use crate::bank_burst::Run;
use crate::bank_pkg::PkgBench;
use crate::ngspice;
use std::f64::consts::PI;

/// A package deck's samples, `t = 0` first.
#[derive(Debug, Clone, PartialEq)]
pub struct PkgTrace {
    /// Samples per cycle.
    pub samples: usize,
    /// The bank node's voltage.
    pub v: Vec<f64>,
    /// The rail's voltage.
    pub vr: Vec<f64>,
    /// The data load capacitor's voltage.
    pub vl: Vec<f64>,
    /// The package's (and the load's) current.
    pub il: Vec<f64>,
    /// Each motional capacitor's voltage.
    pub vb: Vec<Vec<f64>>,
    /// Each motional current.
    pub im: Vec<Vec<f64>>,
    /// The sustainer's current.
    pub is: Vec<f64>,
}

/// A steady window's means per cycle, its balance and its rail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// The sustainer's energy, J.
    pub delivered: f64,
    /// Motional loss (`E_bank`), J.
    pub bank: f64,
    /// Package loss (`E_pkg`), J.
    pub pkg: f64,
    /// Data load loss (`E_load`), J.
    pub load: f64,
    /// Stored energy above the DC (time average), J.
    pub stored: f64,
    /// The balance over the whole run over the energy delivered.
    pub residual: f64,
    /// RMS of the rail less the target wave, V.
    pub rail_vs_target: f64,
    /// RMS of the rail less the ideal trapezoid, V.
    pub rail_vs_trapezoid: f64,
    /// RMS of the package's drop, V.
    pub drop: f64,
    /// The rail's peak above the high rail, V.
    pub overshoot: f64,
    /// The rail's peak-to-peak on the flat top, V.
    pub ripple: f64,
}

/// The ideal trapezoid (0..1) at `θ` (0: the high plateau's centre) for
/// ramp fraction `rc`.
pub fn trapezoid(rc: f64, theta: f64) -> f64 {
    let t = theta.rem_euclid(2.0 * PI);
    let a = t.min(2.0 * PI - t);
    (0.5 - (a - PI / 2.0) / (2.0 * PI * rc)).clamp(0.0, 1.0)
}

/// Run `p`'s deck over `run` in ngspice and read its trace.
pub fn measure(p: &PkgBench, run: Run) -> Result<PkgTrace, String> {
    let t = asap7::tools_dir();
    let (bin, lib) = (t.join("bin/ngspice"), t.join("prefix/usr/share/ngspice"));
    let out = ngspice::run(&bin, &lib, &p.deck(run)).map_err(|e| e.to_string())?;
    PkgTrace::read(&out, p, run)
}

impl PkgTrace {
    /// The trace in ngspice's output `out` of `p`'s deck over `run`.
    pub fn read(out: &str, p: &PkgBench, run: Run) -> Result<PkgTrace, String> {
        let table = ngspice::table(out)?;
        let rows = run.cycles * run.samples;
        let col = |name: &str, at0: f64| -> Result<Vec<f64>, String> {
            let c = table
                .get(name)
                .ok_or(format!("no {name} in the ngspice output"))?;
            if c.len() != rows {
                return Err(format!("{name}: {} samples, not {rows}", c.len()));
            }
            Ok(std::iter::once(at0).chain(c.iter().copied()).collect())
        };
        let x = p.x0();
        let r = p.d.res.len();
        let is0: f64 = p
            .sources()
            .iter()
            .map(|(_, a, ph)| a * ph.to_radians().sin())
            .sum();
        let vr0 = x[1 + 2 * r] + p.load.r() * x[2 + 2 * r];
        Ok(PkgTrace {
            samples: run.samples,
            v: col("v(n)", x[0])?,
            vr: col("v(r)", vr0)?,
            vl: col("v(l)", x[1 + 2 * r])?,
            il: col("@cl[i]", x[2 + 2 * r])?,
            vb: (0..r)
                .map(|m| col(&format!("v(b{m})"), x[2 + 2 * m]))
                .collect::<Result<_, _>>()?,
            im: (0..r)
                .map(|m| col(&format!("@l{m}[i]"), x[1 + 2 * m]))
                .collect::<Result<_, _>>()?,
            is: col("i(vsus)", is0)?,
        })
    }

    /// The stored energy at sample `j`, J.
    pub fn stored(&self, p: &PkgBench, j: usize) -> f64 {
        let mut w = 0.5 * p.d.c0() * self.v[j].powi(2)
            + 0.5 * p.load.c * self.vl[j].powi(2)
            + 0.5 * p.pkg.l * self.il[j].powi(2);
        for (m, r) in p.d.res.iter().enumerate() {
            w += 0.5 * r.lm * self.im[m][j].powi(2) + 0.5 * r.cm * self.vb[m][j].powi(2);
        }
        w
    }

    /// Per cycle: the energies `[delivered, bank, pkg, load]` (trapezoid
    /// sums) and the mean stored energy, J.
    pub fn cycles(&self, p: &PkgBench) -> Vec<([f64; 4], f64)> {
        let s = self.samples;
        let h = 1.0 / (p.d.pick.f * s as f64);
        let power = |j: usize| -> [f64; 4] {
            let mot =
                p.d.res
                    .iter()
                    .zip(&self.im)
                    .map(|(r, i)| r.rm * i[j] * i[j]);
            let i2 = self.il[j] * self.il[j];
            [
                self.v[j] * self.is[j],
                mot.sum(),
                p.pkg.r * i2,
                p.load.r() * i2,
            ]
        };
        (0..(self.v.len() - 1) / s)
            .map(|c| {
                let mut e = [0.0; 4];
                for j in c * s..(c + 1) * s {
                    let (a, b) = (power(j), power(j + 1));
                    (0..4).for_each(|q| e[q] += 0.5 * h * (a[q] + b[q]));
                }
                let mean = (c * s..(c + 1) * s).map(|j| self.stored(p, j)).sum::<f64>();
                (e, mean / s as f64)
            })
            .collect()
    }

    /// The steady window: means over the last `window` cycles, the
    /// balance over the run and the rail over the last cycle.
    pub fn window(&self, p: &PkgBench, window: usize) -> Window {
        let cs = self.cycles(p);
        let all = cs.iter().fold([0.0; 4], |a, (e, _)| {
            [a[0] + e[0], a[1] + e[1], a[2] + e[2], a[3] + e[3]]
        });
        let end = self.v.len() - 1;
        let balance = self.stored(p, 0) + all[0] - all[1] - all[2] - all[3] - self.stored(p, end);
        let w = &cs[cs.len() - window..];
        let mean = |q: usize| w.iter().map(|(e, _)| e[q]).sum::<f64>() / window as f64;
        let stored = w.iter().map(|(_, s)| s).sum::<f64>() / window as f64;
        let (rail, drop) = self.rail(&p.d, end - self.samples);
        Window {
            delivered: mean(0),
            bank: mean(1),
            pkg: mean(2),
            load: mean(3),
            stored: stored - dc_stored(p),
            residual: balance / all[0],
            rail_vs_target: rail[0],
            rail_vs_trapezoid: rail[1],
            drop,
            overshoot: rail[2],
            ripple: rail[3],
        }
    }

    /// Over the cycle from sample `at`: `[RMS vs target, RMS vs
    /// trapezoid, overshoot, flat-top ripple]` and the drop's RMS, V.
    fn rail(&self, d: &Design, at: usize) -> ([f64; 4], f64) {
        let s = self.samples;
        let rc = ramp_fraction();
        let flat = PI / 2.0 - PI * rc;
        let vdd = d.pick.vdd;
        let (mut et, mut ez, mut dr) = (0.0, 0.0, 0.0);
        let (mut hi, mut lo, mut peak) = (f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for j in 0..s {
            let th = 2.0 * PI * j as f64 / s as f64;
            let v = self.vr[at + j];
            et += (v - d.target_at(th)).powi(2);
            ez += (v - vdd * trapezoid(rc, th)).powi(2);
            dr += (self.v[at + j] - v).powi(2);
            peak = peak.max(v);
            if th.min(2.0 * PI - th) <= flat {
                hi = hi.max(v);
                lo = lo.min(v);
            }
        }
        let rms = |x: f64| (x / s as f64).sqrt();
        ([rms(et), rms(ez), peak - vdd, hi - lo], rms(dr))
    }
}

/// The DC energy (`vdd/2` on every capacitor), J.
pub fn dc_stored(p: &PkgBench) -> f64 {
    let c = p.d.c0() + p.load.c + p.d.res.iter().map(|r| r.cm).sum::<f64>();
    0.5 * c * (p.d.pick.vdd / 2.0).powi(2)
}
