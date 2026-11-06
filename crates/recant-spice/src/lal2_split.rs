//! Split of the harmonic-clock waveform loss into its parts (issue #269
//! review): over the long ramps of the slice-2 sweep ([`FIT_RAMPS`], the
//! reference design's 10–1 MHz), `ΔE(T) = E(bank) − E(trapezoid)` per
//! operation is fitted as `a + b·T` (`T` the cycle):
//!
//! - `a`, the **per-cycle** part (J per operation), independent of the
//!   cycle time: crowbar charge moved once per transition, ripple charge;
//! - `b`, the **static** part (W): a current that flows all the time, e.g.
//!   leakage raised or lowered by the clock's levels on its plateaus; it may
//!   have either sign.
//!
//! The circulating clock energy is split the same way, `D(T) = D₀ + d·T`
//! (the clock sources also feed the cells' leakage, which grows with `T`),
//! so `a / D₀` is the per-cycle loss as a fraction of the energy the
//! resonators circulate per cycle, free of clock-fed leakage. The residual
//! of each fit is reported: a straight line is an assumption.

use crate::clocks::Shape;
use crate::lal2::Family;
use crate::lal2_sweep::Results;

/// Ramps of the fit, seconds (cycles 100 ns–1 µs).
pub const FIT_RAMPS: [f64; 5] = [10e-9, 20e-9, 30e-9, 50e-9, 100e-9];

/// A least-squares line `y = a + b x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// Intercept.
    pub a: f64,
    /// Slope.
    pub b: f64,
    /// Standard errors of `a` and `b`.
    pub se: (f64, f64),
    /// RMS and largest absolute residual.
    pub residual: (f64, f64),
    /// Points fitted.
    pub points: usize,
}

/// The least-squares line through `(x, y)`; `None` with fewer than 3
/// points (no residual to judge the line by).
pub fn line(x: &[f64], y: &[f64]) -> Option<Line> {
    let n = x.len();
    if n < 3 || y.len() != n {
        return None;
    }
    let nf = n as f64;
    let (mx, my) = (x.iter().sum::<f64>() / nf, y.iter().sum::<f64>() / nf);
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let sxy: f64 = x.iter().zip(y).map(|(u, v)| (u - mx) * (v - my)).sum();
    let b = sxy / sxx;
    let a = my - b * mx;
    let res: Vec<f64> = x.iter().zip(y).map(|(u, v)| v - a - b * u).collect();
    let ss: f64 = res.iter().map(|r| r * r).sum();
    let s2 = ss / (nf - 2.0);
    let se_b = (s2 / sxx).sqrt();
    let se_a = (s2 * (1.0 / nf + mx * mx / sxx)).sqrt();
    let max = res.iter().fold(0.0f64, |m, r| m.max(r.abs()));
    Some(Line {
        a,
        b,
        se: (se_a, se_b),
        residual: ((ss / nf).sqrt(), max),
        points: n,
    })
}

/// The split of one family and bank.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// `ΔE = a + b·T` (J, W).
    pub loss: Line,
    /// `D = D₀ + d·T` with the trapezoid (J, W).
    pub circulating: Line,
}

impl Split {
    /// The per-cycle part as a fraction of `D₀`.
    pub fn per_cycle_fraction(&self) -> f64 {
        self.loss.a / self.circulating.a
    }
}

/// The split of `fam` with clock `shape`, over the [`FIT_RAMPS`] it has.
pub fn split(r: &Results, fam: Family, shape: &Shape) -> Option<Split> {
    let (mut t, mut de, mut d) = (Vec::new(), Vec::new(), Vec::new());
    for ramp in FIT_RAMPS {
        let Some(run) = r.energy_at(fam, shape, ramp) else {
            continue;
        };
        let (x, f) = r.loss(run)?;
        t.push(run.timing.cycle());
        de.push(x);
        d.push(x / f);
    }
    Some(Split {
        loss: line(&t, &de)?,
        circulating: line(&t, &d)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_fit() {
        let x = [1.0, 2.0, 3.0, 5.0];
        let y: Vec<f64> = x.iter().map(|v| 2.0 - 0.5 * v).collect();
        let l = line(&x, &y).unwrap();
        assert!((l.a - 2.0).abs() < 1e-12 && (l.b + 0.5).abs() < 1e-12);
        assert!(l.residual.1 < 1e-12 && l.points == 4);
        // one point off by 0.3: residuals and standard errors appear
        let mut z = y.clone();
        z[1] += 0.3;
        let m = line(&x, &z).unwrap();
        assert!(m.residual.1 > 0.1 && m.se.0 > 0.0 && m.se.1 > 0.0);
        assert!(line(&x[..2], &y[..2]).is_none());
    }
}
