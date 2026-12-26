//! Energy bookkeeping for transient runs (issue #88): read the waveforms
//! ngspice writes with `wrdata`, integrate source power over whole cycles,
//! and the closed forms and fits the checks and the report use.
//!
//! **Integration method.** The run's own time points are used (no
//! resampling). Over each step `[t_k, t_{k+1}]` the energy is
//! `h · v̄ · ī`, the product of the step means of voltage and current. On a
//! trapezoidal step an ideal capacitor's current satisfies `ī = C Δv / h`
//! exactly, so the rule gives exactly `½ C Δ(v²)` there and reactive energy
//! that leaves and comes back cancels; this matters because at long ramps
//! the dissipation is a small difference of large delivered and returned
//! energies. ngspice takes backward-Euler steps after each breakpoint,
//! where the rule has a second-order error; that error and the simulator's
//! own are bounded empirically by the RC check (the closed form of
//! [`rc_ramp_loss`] within 0.07% from `T = 0.1 τ` to `1000 τ`; issue #88). A
//! step's energy counts as *delivered* if positive and *returned* if
//! negative; the window ends are interpolated linearly.

use std::collections::BTreeMap;

/// Columns of a `wrdata` file (with `wr_vecnames` and `wr_singlescale`):
/// the header names (lower-cased) and their values.
pub type Table = BTreeMap<String, Vec<f64>>;

/// Parse a `wrdata` file: a header line of names (the first is `time`), then
/// one row of numbers per time point. Fails on a missing header, a short
/// row, a non-number, or time that does not increase.
pub fn parse(text: &str) -> Result<Table, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header: Vec<String> = lines
        .next()
        .ok_or("empty waveform file")?
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    if header.first().map(String::as_str) != Some("time") {
        return Err(format!(
            "waveform header does not start with time: {header:?}"
        ));
    }
    let est = text.len() / header.len().saturating_mul(16).max(1);
    let mut cols = vec![Vec::new(); header.len()];
    for c in &mut cols {
        c.reserve(est);
    }
    let mut row = Vec::with_capacity(header.len());
    for (k, line) in lines.enumerate() {
        row.clear();
        for w in line.split_whitespace() {
            let v: f64 = w.parse().map_err(|e| format!("row {k}: {w:?}: {e}"))?;
            row.push(v);
        }
        if row.len() != header.len() {
            return Err(format!(
                "row {k} has {} values, header {}",
                row.len(),
                header.len()
            ));
        }
        for (c, &v) in cols.iter_mut().zip(&row) {
            c.push(v);
        }
    }
    if cols[0].windows(2).any(|w| w[1] < w[0]) {
        return Err("time is not increasing".into());
    }
    Ok(header.into_iter().zip(cols).collect())
}

fn interp_at(x: &[f64], y: &[f64], x0: f64, k: usize) -> f64 {
    if k == 0 {
        return y[0];
    }
    if k >= x.len() {
        return y[x.len() - 1];
    }
    let (xa, xb) = (x[k - 1], x[k]);
    if xb == xa {
        return y[k];
    }
    y[k - 1] + (y[k] - y[k - 1]) * (x0 - xa) / (xb - xa)
}

fn after(t: &[f64], k0: usize, t0: f64) -> usize {
    if t.get(k0) != Some(&t0) {
        k0
    } else if t.get(k0 + 1) != Some(&t0) {
        k0 + 1
    } else {
        k0 + 2 + t[k0 + 2..].partition_point(|&x| x <= t0)
    }
}

/// Linear interpolation of `y(x)` at `x0` (clamped to the ends).
pub fn interp(x: &[f64], y: &[f64], x0: f64) -> f64 {
    if x.is_empty() || y.len() < x.len() {
        return 0.0;
    }
    interp_at(x, y, x0, x.partition_point(|&v| v < x0))
}

/// Energy that flowed out of an element (delivered, positive) and back into
/// it (returned, positive), joules.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flow {
    /// Energy the element delivered to the circuit.
    pub delivered: f64,
    /// Energy the circuit returned to the element.
    pub returned: f64,
}

impl Flow {
    /// Delivered minus returned.
    pub fn net(&self) -> f64 {
        self.delivered - self.returned
    }
}

impl std::ops::Add for Flow {
    type Output = Flow;

    fn add(self, o: Flow) -> Flow {
        Flow {
            delivered: self.delivered + o.delivered,
            returned: self.returned + o.returned,
        }
    }
}

/// The energy `∫ sign · v · i dt` over `[t0, t1]` by the step-mean rule of
/// the module notes, split into delivered (positive steps) and returned.
/// For a source `V n 0`, ngspice's `i(v)` flows into its `+` node from the
/// circuit, so the source's delivered power is `−v · i`: use `sign = −1`.
pub fn integrate(t: &[f64], v: &[f64], i: &[f64], sign: f64, t0: f64, t1: f64) -> Flow {
    if t.is_empty()
        || v.len() < t.len()
        || i.len() < t.len()
        || !(t0.is_finite() && t1.is_finite())
        || t1 <= t0
    {
        return Flow::default();
    }
    let k0 = t.partition_point(|&x| x < t0);
    let lo = after(t, k0, t0);
    let hi = t.partition_point(|&x| x < t1);
    let mut f = Flow::default();
    let mut prev = (t0, interp_at(t, v, t0, k0), interp_at(t, i, t0, k0));
    let mut step = |tb: f64, vb: f64, ib: f64| {
        let (ta, va, ia) = prev;
        let e = sign * (tb - ta) * 0.5 * (va + vb) * 0.5 * (ia + ib);
        if e >= 0.0 {
            f.delivered += e;
        } else {
            f.returned -= e;
        }
        prev = (tb, vb, ib);
    };
    if lo < hi {
        for ((&tk, &vk), &ik) in t[lo..hi].iter().zip(&v[lo..hi]).zip(&i[lo..hi]) {
            step(tk, vk, ik);
        }
    }
    step(t1, interp_at(t, v, t1, hi), interp_at(t, i, t1, hi));
    f
}

/// Exact integral `∫ i(t)² dt` over `[t0, t1]` for piecewise-linear `i` between
/// consecutive time points: each step `[ta, tb]` contributes
/// `(tb - ta) * (ia² + ia * ib + ib²) / 3`.
pub fn integrate_sq(t: &[f64], i: &[f64], t0: f64, t1: f64) -> f64 {
    if t.is_empty() || i.len() < t.len() || !(t0.is_finite() && t1.is_finite()) || t1 <= t0 {
        return 0.0;
    }
    let k0 = t.partition_point(|&x| x < t0);
    let lo = after(t, k0, t0);
    let hi = t.partition_point(|&x| x < t1);
    let mut sum = 0.0;
    let mut prev = (t0, interp_at(t, i, t0, k0));
    let mut step = |tb: f64, ib: f64| {
        let (ta, ia) = prev;
        let m = ia.abs().max(ib.abs());
        if m != 0.0 {
            let a = ia / m;
            let b = ib / m;
            sum += ((tb - ta) * m) * m * ((a * a + a * b + b * b) / 3.0);
        }
        prev = (tb, ib);
    };
    if lo < hi {
        for (&tk, &ik) in t[lo..hi].iter().zip(&i[lo..hi]) {
            step(tk, ik);
        }
    }
    step(t1, interp_at(t, i, t1, hi));
    sum
}

/// Dissipation of one linear ramp of duration `ramp` and height `v` into a
/// series `R`, `C` with `τ = RC`, the capacitor settled before and after:
/// `E = C V² (τ/T) [1 − (τ/T)(1 − e^{−T/τ})]`, which tends to `C V² τ / T`
/// for `T ≫ τ` (eq. 1 of the S2LAL paper with ξ = 1) and to `½ C V²` for
/// `T ≪ τ` (a step).
pub fn rc_ramp_loss(c: f64, v: f64, tau: f64, ramp: f64) -> f64 {
    let x = tau / ramp;
    c * v * v * x * (1.0 - x * (1.0 - (-ramp / tau).exp()))
}

/// Least-squares line through `(ln x, ln y)`: `(slope, intercept)`. `None`
/// for fewer than two points or a non-positive value.
pub fn loglog_fit(x: &[f64], y: &[f64]) -> Option<(f64, f64)> {
    if x.len() < 2 || x.len() != y.len() || x.iter().chain(y).any(|&v| v <= 0.0) {
        return None;
    }
    let n = x.len() as f64;
    let (lx, ly): (Vec<f64>, Vec<f64>) = x.iter().zip(y).map(|(a, b)| (a.ln(), b.ln())).unzip();
    let (mx, my) = (lx.iter().sum::<f64>() / n, ly.iter().sum::<f64>() / n);
    let sxx: f64 = lx.iter().map(|a| (a - mx) * (a - mx)).sum();
    let sxy: f64 = lx.iter().zip(&ly).map(|(a, b)| (a - mx) * (b - my)).sum();
    if sxx == 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    Some((slope, my - slope * mx))
}

/// A two-term weighted least-squares fit `y ≈ p₀ f₀ + p₁ f₁`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lsq2 {
    /// The coefficients.
    pub p: [f64; 2],
    /// Their standard errors (the residual scatter, `n − 2` degrees of
    /// freedom); `None` with only two points.
    pub sigma: Option<[f64; 2]>,
}

/// Fit `y ≈ p₀ f₀ + p₁ f₁` with weights `w`; `None` if singular or fewer
/// than two points.
pub fn lsq2(f0: &[f64], f1: &[f64], y: &[f64], w: &[f64]) -> Option<Lsq2> {
    let n = y.len();
    if n < 2 || [f0.len(), f1.len(), w.len()].iter().any(|&k| k != n) {
        return None;
    }
    let (mut s00, mut s01, mut s11, mut r0, mut r1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for k in 0..n {
        s00 += w[k] * f0[k] * f0[k];
        s01 += w[k] * f0[k] * f1[k];
        s11 += w[k] * f1[k] * f1[k];
        r0 += w[k] * f0[k] * y[k];
        r1 += w[k] * f1[k] * y[k];
    }
    let det = s00 * s11 - s01 * s01;
    if det.abs() <= 1e-12 * s00 * s11 {
        return None;
    }
    let p = [(r0 * s11 - r1 * s01) / det, (s00 * r1 - s01 * r0) / det];
    let sigma = (n > 2).then(|| {
        let ss: f64 = (0..n)
            .map(|k| w[k] * (y[k] - p[0] * f0[k] - p[1] * f1[k]).powi(2))
            .sum();
        let s2 = ss / (n - 2) as f64;
        [(s2 * s11 / det).sqrt(), (s2 * s00 / det).sqrt()]
    });
    Some(Lsq2 { p, sigma })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_wrdata() {
        let t = parse(" time v(a) i(v1)\n 0 0 0\n 1e-12 0.5 -2e-6\n").expect("table");
        assert_eq!(t["v(a)"], [0.0, 0.5]);
        assert_eq!(t["i(v1)"][1], -2e-6);
        assert!(
            parse("time x\n0 1 2\n")
                .unwrap_err()
                .contains("row 0 has 3")
        );
        assert!(parse("v x\n").is_err());
        assert!(
            parse("time x\n1 0\n0 0\n")
                .unwrap_err()
                .contains("increasing")
        );
    }

    #[test]
    fn capacitor_energy_cancels_exactly() {
        // a capacitor charged and discharged with trapezoidal companion
        // currents: delivered = returned = ½CV², net 0 to rounding
        let (c, n) = (1e-15, 400);
        let t: Vec<f64> = (0..=n).map(|k| k as f64 * 1e-12).collect();
        let v: Vec<f64> = t
            .iter()
            .map(|&x| 0.7 * (std::f64::consts::PI * x / 4e-10).sin().powi(2))
            .collect();
        let mut i = vec![0.0; t.len()];
        for k in 1..t.len() {
            // trapezoidal: (i_k + i_{k-1}) / 2 = C Δv / h
            i[k] = 2.0 * c * (v[k] - v[k - 1]) / (t[k] - t[k - 1]) - i[k - 1];
        }
        // current into the capacitor = power absorbed: sign +1
        let f = integrate(&t, &v, &i, 1.0, 0.0, 4e-10);
        assert!((f.delivered - 0.5 * c * 0.49).abs() < 1e-3 * f.delivered);
        assert!(f.net().abs() < 1e-12 * f.delivered);
    }

    #[test]
    fn window_interpolation() {
        let t = [0.0, 1.0, 2.0];
        let f = integrate(&t, &[1.0, 1.0, 1.0], &[-2.0, -2.0, -2.0], -1.0, 0.5, 1.5);
        assert!((f.delivered - 2.0).abs() < 1e-12 && f.returned == 0.0);
        assert_eq!(interp(&t, &[0.0, 10.0, 20.0], 1.25), 12.5);
        assert_eq!(interp(&t, &[0.0, 10.0, 20.0], 5.0), 20.0);
        assert_eq!(interp(&[0.0, 1.0], &[0.0, 10.0, 99.0], 2.0), 10.0);
        assert_eq!(interp(&[], &[], 0.5), 0.0);
        assert_eq!(interp(&t, &[0.0, 10.0], 0.5), 0.0);
        let one = [1.0, 1.0, 1.0];
        let zero = Flow::default();
        assert_eq!(integrate(&[], &[], &[], 1.0, 0.0, 1.0), zero);
        assert_eq!(integrate(&t, &[1.0], &one, 1.0, 0.0, 1.0), zero);
        assert_eq!(integrate(&t, &one, &[1.0], 1.0, 0.0, 1.0), zero);
        assert_eq!(integrate(&t, &one, &one, 1.0, 1.5, 0.5), zero);
        assert_eq!(integrate(&t, &one, &one, 1.0, f64::NAN, 1.0), zero);
        assert_eq!(integrate(&t, &one, &one, 1.0, 0.0, f64::INFINITY), zero);
    }

    #[test]
    fn integrate_sq_is_exact_across_zero_crossing() {
        let t = [0.0, 1.0];
        let zero_cross = [-2.0, 2.0];
        let exact = integrate_sq(&t, &zero_cross, 0.0, 1.0);
        assert!((exact - 4.0 / 3.0).abs() < 1e-12, "got {exact}");
        assert_eq!(
            integrate(&t, &zero_cross, &zero_cross, 1.0, 0.0, 1.0).net(),
            0.0
        );
        let constant = [3.0, 3.0];
        assert!((integrate_sq(&t, &constant, 0.0, 1.0) - 9.0).abs() < 1e-12);
        let ramp = [0.0, 3.0];
        assert!((integrate_sq(&t, &ramp, 0.0, 1.0) - 3.0).abs() < 1e-12);
        assert_eq!(integrate_sq(&[], &[], 0.0, 1.0), 0.0);
        assert_eq!(integrate_sq(&t, &[1.0], 0.0, 1.0), 0.0);
        assert_eq!(integrate_sq(&t, &ramp, 1.0, 0.5), 0.0);
        let huge = integrate_sq(&[0.0, 1e-200], &[1e200, 1e200], 0.0, 1e-200);
        assert!(
            huge.is_finite() && (huge / 1e200 - 1.0).abs() < 1e-12,
            "got {huge}"
        );
        let sub = integrate_sq(
            &[0.0, f64::from_bits(1)],
            &[1e150, 1e150],
            0.0,
            f64::from_bits(1),
        );
        let want_sub = (f64::from_bits(1) * 1e150) * 1e150;
        assert!(
            sub > 0.0 && (sub / want_sub - 1.0).abs() < 1e-12,
            "got {sub:e}, want {want_sub:e}"
        );
    }

    #[test]
    fn rc_limits() {
        let (c, v, tau) = (1e-15, 0.7, 1e-11);
        let slow = rc_ramp_loss(c, v, tau, 1e-8);
        assert!((slow / (c * v * v * tau / 1e-8) - 1.0).abs() < 2e-3);
        let fast = rc_ramp_loss(c, v, tau, 1e-15);
        assert!((fast / (0.5 * c * v * v) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn fits() {
        let x = [1.0, 10.0, 100.0];
        let (s, _) = loglog_fit(&x, &[5.0, 0.5, 0.05]).unwrap();
        assert!((s + 1.0).abs() < 1e-12);
        assert!(loglog_fit(&x[..1], &[1.0]).is_none());
        let f0: Vec<f64> = x.iter().map(|t| 1.0 / t).collect();
        let e: Vec<f64> = x.iter().map(|t| 3.0 / t + 0.2).collect();
        let f = lsq2(&f0, &[1.0; 3], &e, &[1.0; 3]).unwrap();
        assert!((f.p[0] - 3.0).abs() < 1e-9 && (f.p[1] - 0.2).abs() < 1e-9);
        assert!(f.sigma.unwrap()[1] < 1e-6);
        let noisy = [3.0 + 0.2 + 0.1, 0.3 + 0.2 - 0.1, 0.03 + 0.2];
        let g = lsq2(&f0, &[1.0; 3], &noisy, &[1.0; 3]).unwrap();
        assert!(g.sigma.unwrap()[1] > 0.01);
        assert!(
            lsq2(&f0[..2], &[1.0; 2], &e[..2], &[1.0; 2])
                .unwrap()
                .sigma
                .is_none()
        );
    }
}
