//! The samples of a burst deck ([`crate::bank_burst`]) and what each of its
//! cycles did (issue #1068).
//!
//! ngspice writes its samples from the first sample time on; the trace
//! puts the deck's initial conditions at `t = 0` in front. Over each cycle
//! (its `S` samples from its start): the node's fundamental phasor
//! `(2/S) Σ v_j e^{−j2πj/S}` and its RMS swing about the cycle's mean, and,
//! over its `S + 1` samples, the trapezoid sums of the sustainer's power
//! `v(n) i_s`, the motional loss `Σ R_m i_m²` and the data load's
//! `R_L i_L²` (a drain deck's data load and drain losses: its integrators);
//! the stored energy at its end and its mean over the cycle.

use crate::asap7;
use crate::bank_burst::{Bench, Deck, Run, sources};
use crate::ngspice;
use std::f64::consts::PI;

/// A deck's samples, `t = 0` first.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Samples per cycle.
    pub samples: usize,
    /// The node voltage.
    pub v: Vec<f64>,
    /// The data load's capacitor voltage (zeros with no load).
    pub vl: Vec<f64>,
    /// The data load's current (zeros with no load).
    pub il: Vec<f64>,
    /// Each motional capacitor's voltage.
    pub vb: Vec<Vec<f64>>,
    /// Each motional current.
    pub im: Vec<Vec<f64>>,
    /// The sustainer's current into the node.
    pub is: Vec<f64>,
    /// A drain deck's integrated drain and data load losses so far, J.
    pub integrated: Option<(Vec<f64>, Vec<f64>)>,
}

/// What one cycle did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CycleStat {
    /// The node's fundamental amplitude, V.
    pub fund: f64,
    /// The node's RMS swing about the cycle's mean, V.
    pub rms: f64,
    /// Energy the sustainer put into the node, J.
    pub delivered: f64,
    /// Loss in the motional resistances, J.
    pub motional: f64,
    /// Loss in the data load's resistance, J.
    pub load: f64,
    /// Loss in the drain resistor, J.
    pub drain: f64,
    /// Stored energy at the cycle's end, J.
    pub stored: f64,
    /// Stored energy, mean over the cycle, J.
    pub stored_mean: f64,
}

/// Run `deck` of bench `b` over `run` in ngspice (the ASAP7 tools'
/// build) and read its trace.
pub fn measure(b: &Bench, deck: Deck, run: Run) -> Result<Trace, String> {
    let t = asap7::tools_dir();
    let (bin, lib) = (t.join("bin/ngspice"), t.join("prefix/usr/share/ngspice"));
    let out = ngspice::run(&bin, &lib, &deck.text(b, run)).map_err(|e| e.to_string())?;
    Trace::read(&out, b, deck, run)
}

impl Trace {
    /// The trace in ngspice's output `out` of `deck` of bench `b` over
    /// `run`.
    pub fn read(out: &str, b: &Bench, deck: Deck, run: Run) -> Result<Trace, String> {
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
        let dt = 1.0 / (b.d.pick.f * run.samples as f64);
        let time = table.get("time").ok_or("no time in the ngspice output")?;
        if time.len() != rows || (time[0] / dt - 1.0).abs() > 1e-6 {
            return Err(format!("the samples are not every {dt:e} s from {dt:e} s"));
        }
        let x = deck.x0(b);
        let n = x.len();
        let i_s0 = sources(&b.d, deck.drive())
            .iter()
            .map(|(_, a, ph)| a * ph.to_radians().sin())
            .sum();
        let (vl, il) = if b.load.c > 0.0 {
            let il0 = (x[0] - x[n - 2]) / b.load.r();
            (col("v(l)", x[n - 2])?, col("@cl[i]", il0)?)
        } else {
            (vec![0.0; rows + 1], vec![0.0; rows + 1])
        };
        let r = b.d.res.len();
        let vb = (0..r)
            .map(|m| col(&format!("v(b{m})"), x[2 + 2 * m]))
            .collect::<Result<_, _>>()?;
        let im = (0..r)
            .map(|m| col(&format!("@l{m}[i]"), x[1 + 2 * m]))
            .collect::<Result<_, _>>()?;
        let integrated = match deck.drain() {
            None => None,
            Some(_) => {
                let ed = col("v(ed)", 0.0)?.iter().map(|e| e * 1e-12).collect();
                let el = if b.load.c > 0.0 {
                    col("v(el)", 0.0)?.iter().map(|e| e * 1e-12).collect()
                } else {
                    vec![0.0; rows + 1]
                };
                Some((ed, el))
            }
        };
        Ok(Trace {
            samples: run.samples,
            integrated,
            v: col("v(n)", x[0])?,
            vl,
            il,
            vb,
            im,
            is: col("i(vsus)", i_s0)?,
        })
    }

    /// The stored energy at sample `j`, J.
    pub fn stored(&self, b: &Bench, j: usize) -> f64 {
        let mut w = 0.5 * b.d.c0() * self.v[j].powi(2) + 0.5 * b.load.c * self.vl[j].powi(2);
        for (m, r) in b.d.res.iter().enumerate() {
            w += 0.5 * r.lm * self.im[m][j].powi(2) + 0.5 * r.cm * self.vb[m][j].powi(2);
        }
        w
    }

    /// The cycles.
    pub fn cycles(&self, b: &Bench) -> Vec<CycleStat> {
        let s = self.samples;
        let h = 1.0 / (b.d.pick.f * s as f64);
        let rl = b.load.r();
        let power = |j: usize| -> [f64; 3] {
            let mot =
                b.d.res
                    .iter()
                    .zip(&self.im)
                    .map(|(r, i)| r.rm * i[j] * i[j]);
            [
                self.v[j] * self.is[j],
                mot.sum(),
                rl * self.il[j] * self.il[j],
            ]
        };
        (0..(self.v.len() - 1) / s)
            .map(|c| {
                let at = c * s;
                let (mut re, mut im, mut sum, mut sq) = (0.0, 0.0, 0.0, 0.0);
                for j in 0..s {
                    let v = self.v[at + j];
                    let th = 2.0 * PI * j as f64 / s as f64;
                    re += v * th.cos();
                    im -= v * th.sin();
                    sum += v;
                    sq += v * v;
                }
                let mean = sum / s as f64;
                let mut e = [0.0; 3];
                for j in at..at + s {
                    let (p0, p1) = (power(j), power(j + 1));
                    (0..3).for_each(|q| e[q] += 0.5 * h * (p0[q] + p1[q]));
                }
                let (load, drain) = match &self.integrated {
                    None => (e[2], 0.0),
                    Some((ed, el)) => (el[at + s] - el[at], ed[at + s] - ed[at]),
                };
                CycleStat {
                    fund: 2.0 * re.hypot(im) / s as f64,
                    rms: (sq / s as f64 - mean * mean).max(0.0).sqrt(),
                    delivered: e[0],
                    motional: e[1],
                    load,
                    drain,
                    stored: self.stored(b, at + s),
                    stored_mean: (at..at + s).map(|j| self.stored(b, j)).sum::<f64>() / s as f64,
                }
            })
            .collect()
    }
}

/// Cycles until `frac` reaches `x` and stays there: the count at the end
/// of the first cycle from which every cycle is at least `x` (none if the
/// last is below).
pub fn settle(frac: &[f64], x: f64) -> Option<usize> {
    match frac.iter().rposition(|f| *f < x) {
        None => Some(1),
        Some(i) if i + 1 == frac.len() => None,
        Some(i) => Some(i + 2),
    }
}

/// Cycles until `frac` falls to `x` and stays there (none if the last is
/// above).
pub fn fall(frac: &[f64], x: f64) -> Option<usize> {
    let neg: Vec<f64> = frac.iter().map(|f| -f).collect();
    settle(&neg, -x)
}

/// When `frac` (cycle `c` read at its middle, `c + ½`) first falls through
/// `x`, cycles, interpolating its logarithm.
pub fn crossing(frac: &[f64], x: f64) -> Option<f64> {
    let c = frac.iter().position(|f| *f <= x)?;
    if c == 0 {
        return Some(0.5);
    }
    let (a, b) = (frac[c - 1].ln(), frac[c].ln());
    Some(c as f64 - 0.5 + (a - x.ln()) / (a - b))
}

/// Energy totals over cycles `0..upto` of a run starting with `stored0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Totals {
    /// The sustainer's energy, J.
    pub delivered: f64,
    /// Motional loss, J.
    pub motional: f64,
    /// Data load loss, J.
    pub load: f64,
    /// Drain loss, J.
    pub drain: f64,
    /// Stored at the start, J.
    pub stored0: f64,
    /// Stored at the end, J.
    pub stored: f64,
}

impl Totals {
    /// The totals of `cycles[..upto]` from `stored0`.
    pub fn of(cycles: &[CycleStat], stored0: f64, upto: usize) -> Totals {
        let c = &cycles[..upto];
        Totals {
            delivered: c.iter().map(|c| c.delivered).sum(),
            motional: c.iter().map(|c| c.motional).sum(),
            load: c.iter().map(|c| c.load).sum(),
            drain: c.iter().map(|c| c.drain).sum(),
            stored0,
            stored: c.last().map_or(stored0, |c| c.stored),
        }
    }

    /// Every loss, J.
    pub fn dissipated(&self) -> f64 {
        self.motional + self.load + self.drain
    }

    /// The energy balance's residual (in minus out), J.
    pub fn residual(&self) -> f64 {
        self.stored0 + self.delivered - self.dissipated() - self.stored
    }
}
