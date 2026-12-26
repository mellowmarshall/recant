//! Follow the first passive Bloch branch up from DC.

use super::RtwoConfig;
use super::matrix::{Matrix, chain, steps};
use crate::photonic::Complex;
use std::f64::consts::{PI, TAU};

pub(super) struct Mode {
    pub hz: f64,
    pub alpha: f64,
    pub current: Complex,
    pub cells: Vec<Matrix>,
}

/// Reduce a repeated load pattern to its shortest period. At resonance
/// the lossless uniform half-lap equals −I and its eigenvector is ambiguous.
/// The cell root raised to the repeat count gives the same Floquet root
/// and uniquely identifies the forward wave through that degeneracy.
fn period(cfg: &RtwoConfig) -> usize {
    let taps = &cfg.taps;
    let mut n = taps.len();
    while n > 1 && taps[..n / 2] == taps[n / 2..n] {
        n /= 2;
    }
    n
}

/// The first primitive-cell phase lies in [0, 2π). For a lossy half-lap
/// crossing the negative axis the imaginary part changes from − to +.
/// In a lossless stop band the phase pins at π without a crossing.
fn phase(lambda: Complex) -> f64 {
    (-lambda.im).atan2(lambda.re).rem_euclid(TAU)
}

/// A diffusive RC line can accumulate π of driven phase even after its
/// natural oscillatory poles disappear. Screen for that case using the
/// homogenized telegrapher equation (s + R/L)(s + G/C) = −ω₀². This
/// criterion is exact for the unloaded line. The discrete shunts enter
/// the reference only through their means, then enter the ABCD solve
/// individually at every trial frequency.
fn reference_frequency(cfg: &RtwoConfig) -> Result<f64, &'static str> {
    let n = cfg.taps.len() as f64;
    let c = cfg.c_per_m * cfg.segment_m + cfg.taps.iter().map(|t| t.c_f).sum::<f64>() / n;
    let g = cfg.g_per_m * cfg.segment_m + cfg.taps.iter().map(|t| t.g_s).sum::<f64>() / n;
    let delay = (cfg.l_per_m * cfg.segment_m * c).sqrt();
    let hz = 0.5 / (n * delay);
    let damping = (cfg.r_per_m / cfg.l_per_m - g / c).abs() / 2.0;
    if !hz.is_normal() || !(TAU * hz).is_finite() || !damping.is_finite() {
        return Err("invalid RTWO propagation delay");
    }
    if damping >= TAU * hz {
        return Err("overdamped RTWO reference line");
    }
    Ok(hz)
}

/// Scan outward from DC, retaining the mean-load resolution up to the
/// estimate, then advancing at most 1/64 of the current frequency. Never
/// bisect the entire unloaded interval, which may include higher modes.
/// Conductive shunts can shift the crossing above the unloaded π point.
pub(super) fn fundamental(cfg: &RtwoConfig) -> Result<Mode, &'static str> {
    let n = cfg.taps.len();
    let p = period(cfg);
    let repeats = (n / p) as f64;
    let theta = |hz| {
        let cells = steps(cfg, TAU * hz)?;
        let root = chain(&cells[..p])?.forward()?;
        Ok::<_, &'static str>(phase(root) * repeats)
    };
    let estimate = reference_frequency(cfg)?;

    let length = n as f64 * cfg.segment_m;
    let unloaded = 0.5 / (length * (cfg.l_per_m * cfg.c_per_m).sqrt());
    let ceiling = unloaded * 1.25;
    if !ceiling.is_normal() {
        return Err("invalid unloaded RTWO delay");
    }

    let mut low = 0.0;
    let mut high = 0.0_f64;
    for _ in 0..4096 {
        high = (high + high.max(estimate) / 64.0).min(ceiling);
        let angle = theta(high)?;
        if angle > PI || high == ceiling {
            break;
        }
        if angle < PI {
            low = high;
        }
    }
    if low == 0.0 || theta(high)? <= PI {
        return Err("no isolated traveling-wave phase crossing");
    }
    for _ in 0..64 {
        let mid = low.midpoint(high);
        if mid == low || mid == high {
            break;
        }
        if theta(mid)? < PI {
            low = mid;
        } else {
            high = mid;
        }
    }
    let hz = low.midpoint(high);
    if high - low >= 1e-12 * hz
        || (theta(hz)? - PI).abs() > 1e-11
        || theta(hz * (1.0 - 1e-9))? >= PI
        || theta(hz * (1.0 + 1e-9))? <= PI
    {
        return Err("unresolved RTWO fundamental");
    }
    let cells = steps(cfg, TAU * hz)?;
    let primitive = chain(&cells[..p])?;
    let root = primitive.forward()?;
    let half = chain(&cells)?;
    let lambda = (0..n / p).fold(Complex::one(), |acc, _| acc * root);
    let current = primitive.current(root);
    let (v, i) = half.advance(Complex::one(), current);
    if !current.is_finite()
        || !v.is_finite()
        || !i.is_finite()
        || lambda.re >= 0.0
        || lambda.im.abs() > 1e-11
        || (v - lambda).norm() > 1e-10
        || (i - lambda * current).norm() > 1e-10 * current.norm()
    {
        return Err("invalid RTWO eigenvector");
    }
    let lossless =
        cfg.r_per_m == 0.0 && cfg.g_per_m == 0.0 && cfg.taps.iter().all(|t| t.g_s == 0.0);
    let alpha = if lossless {
        0.0
    } else {
        -root.norm().ln() * repeats
    };
    if !(0.0..PI).contains(&alpha)
        || (!lossless && (alpha == 0.0 || !(PI / (2.0 * alpha)).is_finite()))
    {
        return Err("overdamped or unresolved RTWO attenuation");
    }
    Ok(Mode {
        hz,
        alpha,
        current,
        cells,
    })
}
