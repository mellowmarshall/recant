//! The written span of a sustainer deck ([`crate::bank_sustainer`]) and
//! its steady window (issue #1097).
//!
//! **Energies per cycle** are the in-deck integrals' differences at the
//! cycle boundaries; the window is the mean of the span's last cycles. Its
//! **balance** checks the bank side on its own: the energy into the node
//! less the motional and load losses less the stored energy's change
//! between the window's ends (from the state's samples: `C₀`, `C_L` and
//! every `L_m`, `C_m`), over the energy into the node. On the driver side
//! `E_drv_loss = E_supply + E_gate − E_delivered` is a difference, so the
//! whole balance is the bank side's. **Convergence** is the change of the
//! energy drawn per cycle (supply and gate) from the span's first cycles to
//! its last, over it.
//!
//! **The rail** over the last cycle: its RMS less the target wave and less
//! the ideal trapezoid, the peak-to-peak on the high flat, the mean distance
//! from the rails on the flats (`sag`), and the fundamental against the
//! target's (`V₁/T₁`, magnitude and phase). The driver's current: its RMS
//! over the window (`∫ i_s²`) and its peak over the last cycle's samples.

use crate::asap7;
use crate::bank::{Cx, ramp_fraction};
use crate::bank_burst::Bench;
use crate::bank_pkg_trace::trapezoid;
use crate::bank_sustainer::{QUANTITIES, Run, SAMPLES, SusBench};
use crate::deck::Tools;
use crate::ngspice;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// A span's samples.
#[derive(Debug, Clone, PartialEq)]
pub struct SusTrace {
    /// The bank node's voltage.
    pub v: Vec<f64>,
    /// The data load capacitor's voltage.
    pub vl: Vec<f64>,
    /// The driver's current into the node.
    pub is: Vec<f64>,
    /// Each motional capacitor's voltage.
    pub vb: Vec<Vec<f64>>,
    /// Each motional current.
    pub im: Vec<Vec<f64>>,
    /// Each integral ([`QUANTITIES`] order), in its own units.
    pub e: Vec<Vec<f64>>,
}

/// A steady window's means per cycle, its balance and its rail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// Energy from the supply (`E_supply`), J.
    pub supply: f64,
    /// Gate drive at `VDD` per gate charge (`E_gate`), J.
    pub gate: f64,
    /// The gate sources' net `∫ v_g i_g`, J.
    pub gate_net: f64,
    /// Energy into the bank node (`E_delivered`), J.
    pub delivered: f64,
    /// Motional loss (`E_bank`), J.
    pub bank: f64,
    /// Data load loss (`E_load`), J.
    pub load: f64,
    /// The stored energy's change per cycle, J.
    pub stored_change: f64,
    /// The bank side's balance over the energy delivered.
    pub residual: f64,
    /// The change of the energy drawn per cycle across the span, relative.
    pub convergence: f64,
    /// The driver's RMS current, A.
    pub i_rms: f64,
    /// The driver's peak current over the last cycle's samples, A.
    pub i_peak: f64,
    /// RMS of the rail less the target wave, V.
    pub rail_vs_target: f64,
    /// RMS of the rail less the ideal trapezoid, V.
    pub rail_vs_trapezoid: f64,
    /// Peak-to-peak on the high flat, V.
    pub ripple: f64,
    /// Mean distance from the rails on the flats, V.
    pub sag: f64,
    /// `|V₁| / |T₁|`.
    pub v1_ratio: f64,
    /// `arg(V₁ / T₁)`, degrees.
    pub v1_phase: f64,
}

/// Run `s`'s deck over `run` in ngspice on `tools` and read its span.
pub fn measure(s: &SusBench, tools: &Tools, run: Run) -> Result<SusTrace, String> {
    let table = run_deck(&s.deck(tools, run))?;
    SusTrace::read(&table, s, run)
}

pub(crate) fn run_deck(deck: &str) -> Result<BTreeMap<String, Vec<f64>>, String> {
    let t = asap7::tools_dir();
    let (bin, lib) = (t.join("bin/ngspice"), t.join("prefix/usr/share/ngspice"));
    let out = ngspice::run(&bin, &lib, deck).map_err(|e| e.to_string())?;
    ngspice::table(&out)
}

pub(crate) fn column(
    table: &BTreeMap<String, Vec<f64>>,
    name: &str,
    rows: usize,
) -> Result<Vec<f64>, String> {
    let c = table
        .get(name)
        .ok_or_else(|| format!("no {name} in the ngspice output"))?;
    if c.len() != rows || c.iter().any(|x| !x.is_finite()) {
        return Err(format!(
            "{name}: {} samples, expected {rows} finite samples",
            c.len()
        ));
    }
    Ok(c.clone())
}

impl SusTrace {
    /// The span in ngspice's table `table` of `s`'s deck over `run`: one
    /// row per sample from the span's start to the run's end.
    pub fn read(
        table: &BTreeMap<String, Vec<f64>>,
        s: &SusBench,
        run: Run,
    ) -> Result<SusTrace, String> {
        let rows = run.span * SAMPLES + 1;
        let col = |name: &str| column(table, name, rows);
        let time = col("time")?;
        let (t0, h) = (run.start() as f64 * s.period(), s.period() / SAMPLES as f64);
        if let Some(j) = (0..rows).find(|&j| (time[j] - t0 - j as f64 * h).abs() > 1e-3 * h) {
            return Err(format!("sample {j} at {:e} s, off the grid", time[j]));
        }
        let r = s.bank.d.res.len();
        Ok(SusTrace {
            v: col("v(n)")?,
            vl: col("v(l)")?,
            is: col("i(vsus)")?,
            vb: (0..r)
                .map(|m| col(&format!("v(b{m})")))
                .collect::<Result<_, _>>()?,
            im: (0..r)
                .map(|m| col(&format!("@l{m}[i]")))
                .collect::<Result<_, _>>()?,
            e: QUANTITIES
                .iter()
                .map(|q| col(&format!("v(e{q})")))
                .collect::<Result<_, _>>()?,
        })
    }

    /// The stored energy at sample `j`, J.
    pub fn stored(&self, s: &SusBench, j: usize) -> f64 {
        let d = &s.bank.d;
        let mut w = 0.5 * d.c0() * self.v[j].powi(2) + 0.5 * s.bank.load.c * self.vl[j].powi(2);
        for (m, r) in d.res.iter().enumerate() {
            w += 0.5 * r.lm * self.im[m][j].powi(2) + 0.5 * r.cm * self.vb[m][j].powi(2);
        }
        w
    }

    /// The integrals over cycles `a..b` of the span, in SI units
    /// ([`QUANTITIES`] order).
    pub fn over(&self, s: &SusBench, a: usize, b: usize) -> Vec<f64> {
        s.integrals()
            .iter()
            .zip(&self.e)
            .map(|(q, e)| (e[b * SAMPLES] - e[a * SAMPLES]) / q.scale)
            .collect()
    }

    /// The steady window: means over the last `window` cycles.
    pub fn window(&self, s: &SusBench, window: usize) -> Window {
        self.window_with(s, window, 0.0, 0.0)
    }

    pub(crate) fn window_with(
        &self,
        s: &SusBench,
        window: usize,
        extra_loss: f64,
        extra_stored_change: f64,
    ) -> Window {
        let n = self.v.len() / SAMPLES;
        let w = window as f64;
        let mut e = self.over(s, n - window, n);
        e[5] += extra_loss;
        let first = self.over(s, 0, window);
        let drawn = |x: &[f64]| x[0] + x[1];
        let stored = self.stored(s, n * SAMPLES) - self.stored(s, (n - window) * SAMPLES)
            + extra_stored_change;
        let rail = self.rail(s, (n - 1) * SAMPLES);
        let at = (n - 1) * SAMPLES..n * SAMPLES;
        Window {
            supply: e[0] / w,
            gate: e[1] / w,
            gate_net: e[2] / w,
            delivered: e[3] / w,
            bank: e[4] / w,
            load: e[5] / w,
            stored_change: stored / w,
            residual: (e[3] - e[4] - e[5] - stored) / e[3],
            convergence: (drawn(&e) - drawn(&first)) / drawn(&e),
            i_rms: (e[6] / w * s.bank.d.pick.f).sqrt(),
            i_peak: self.is[at].iter().fold(0.0, |a: f64, x| a.max(x.abs())),
            rail_vs_target: rail[0],
            rail_vs_trapezoid: rail[1],
            ripple: rail[2],
            sag: rail[3],
            v1_ratio: rail[4],
            v1_phase: rail[5],
        }
    }

    /// Over the cycle from sample `at`: `[RMS vs target, RMS vs trapezoid,
    /// high-flat p-p, sag, |V₁/T₁|, arg(V₁/T₁) in degrees]`.
    fn rail(&self, s: &SusBench, at: usize) -> [f64; 6] {
        let d = &s.bank.d;
        let (rc, flat, vdd) = (ramp_fraction(), s.flat(), d.pick.vdd);
        let (mut et, mut ez, mut sag, mut nf) = (0.0, 0.0, 0.0, 0.0);
        let (mut hi, mut lo) = (f64::NEG_INFINITY, f64::INFINITY);
        let mut v1 = Cx::default();
        for j in 0..SAMPLES {
            let th = 2.0 * PI * j as f64 / SAMPLES as f64;
            let v = self.v[at + j];
            et += (v - d.target_at(th)).powi(2);
            ez += (v - vdd * trapezoid(rc, th)).powi(2);
            v1 = v1 + Cx::polar(2.0 * v / SAMPLES as f64, -th);
            let a = th.min(2.0 * PI - th);
            if a <= flat {
                hi = hi.max(v);
                lo = lo.min(v);
                sag += vdd - v;
                nf += 1.0;
            } else if a >= PI - flat {
                sag += v;
                nf += 1.0;
            }
        }
        let rms = |x: f64| (x / SAMPLES as f64).sqrt();
        let r = v1 / d.target(1);
        [
            rms(et),
            rms(ez),
            hi - lo,
            sag / nf,
            r.abs(),
            r.arg().to_degrees(),
        ]
    }
}

/// The reference bench's driver devices and temperature: the LVT TT INVx1
/// pair on calibrated cards ([`crate::tgate_sweep::Bench::lvt_tt_bare`]).
pub fn reference() -> Result<(Bench, crate::tgate_sweep::Bench), String> {
    let t = asap7::tools_dir();
    let tg = crate::tgate_sweep::Bench::lvt_tt_bare(&t, asap7::Flavor::Lvt, "TT")?;
    Ok((Bench::reference()?, tg))
}
