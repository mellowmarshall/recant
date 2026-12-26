//! Direct detection with equiprobable OOK levels and independent noise sources.

use super::WdmConfig;
use std::f64::consts::{FRAC_2_SQRT_PI, PI, SQRT_2};

/// Elementary charge, coulombs.
const Q_E: f64 = 1.602_176_634e-19;

/// Complementary error function for nonnegative arguments. Integrate
/// exp(−t²) term by term near zero. In the tail evaluate Laplace's
/// continued fraction for the normal Mills ratio at t = x√2, avoiding
/// cancellation from subtracting an almost-unit erf.
fn erfc(x: f64) -> f64 {
    if x < 1.25 {
        let mut term = x;
        let mut sum = term;
        for k in 1..=24 {
            term *= -x * x / f64::from(k);
            sum += term / f64::from(2 * k + 1);
        }
        1.0 - FRAC_2_SQRT_PI * sum
    } else {
        let t = x * SQRT_2;
        let mut tail = 0.0;
        for k in (1..=128).rev() {
            tail = f64::from(k) / (t + tail);
        }
        (2.0 / PI).sqrt() * (-x * x).exp() / (t + tail)
    }
}

fn ber(q: f64) -> f64 {
    0.5 * erfc(q / SQRT_2)
}

fn required_q(target: f64) -> f64 {
    let (mut low, mut high) = (0.0_f64, 40.0);
    for _ in 0..80 {
        let mid = low.midpoint(high);
        if ber(mid) > target {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

/// `[I]` Direct-detection eye and sensitivity for the worst comb channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReceiverMetrics {
    /// Mark power, watts.
    pub p_1_w: f64,
    /// Space power, watts.
    pub p_0_w: f64,
    /// Mark photocurrent, amperes.
    pub i_1_a: f64,
    /// Space photocurrent, amperes.
    pub i_0_a: f64,
    /// TIA noise variance, square amperes.
    pub thermal_a2: f64,
    /// Mark shot noise variance, square amperes.
    pub shot_1_a2: f64,
    /// Space shot noise variance, square amperes.
    pub shot_0_a2: f64,
    /// Incoherent crosstalk variance, square amperes.
    pub xtalk_a2: f64,
    /// RMS mark noise, amperes.
    pub sigma_1_a: f64,
    /// RMS space noise, amperes.
    pub sigma_0_a: f64,
    /// Electrical eye opening divided by the sum of RMS noises.
    pub q_factor: f64,
    /// 20 log₁₀(Q), decibels.
    pub snr_db: f64,
    /// Gaussian bit error probability, rounded to zero below floating-point range.
    pub ber: f64,
    /// Q at the requested error rate.
    pub target_q: f64,
    /// Required average optical power per channel, watts.
    pub p_rx_req_w: f64,
    /// Received power relative to sensitivity, decibels.
    pub link_margin_db: f64,
}

/// Invert the same two-level noise equation analytically. For mean
/// photocurrent J and shot slope b, σ₁ − σ₀ = bQ and
/// σ₁ + σ₀ = 2J contrast/Q. Adding the squared identities gives
/// A J² − b J − (thermal + b dark − b² Q²/4) = 0.
/// The larger root preserves σ₀ ≥ 0. A ≤ 0 is the crosstalk ceiling.
fn sensitivity(
    cfg: &WdmConfig,
    q: f64,
    contrast: f64,
    xtalk: f64,
    b: f64,
    thermal: f64,
) -> Result<f64, &'static str> {
    let a = (contrast / q).powi(2) - xtalk.powi(2);
    if a <= 0.0 {
        return Err("target BER is unreachable at this crosstalk level");
    }
    let discriminant = b.powi(2) * (1.0 - contrast.powi(2) + (q * xtalk).powi(2))
        + 4.0 * a * (thermal + b * cfg.i_dark_a);
    let required = (b + discriminant.sqrt()) / (2.0 * a * cfg.resp_a_per_w);
    if !required.is_normal() || required <= 0.0 {
        return Err("invalid receiver sensitivity");
    }
    Ok(required)
}

pub(super) fn evaluate(
    cfg: &WdmConfig,
    avg: f64,
    xtalk: f64,
) -> Result<ReceiverMetrics, &'static str> {
    let er = 10.0_f64.powf(cfg.er_db / 10.0);
    let p_0_w = 2.0 * avg / (er + 1.0);
    let p_1_w = p_0_w * er;
    let i_1_a = cfg.resp_a_per_w * p_1_w;
    let i_0_a = cfg.resp_a_per_w * p_0_w;
    let bw = 0.7 * cfg.bit_rate_hz;
    let b = 2.0 * Q_E * bw;
    let thermal_a2 = cfg.tia_noise_a_per_sqrt_hz.powi(2) * bw;
    let shot_1_a2 = b * (i_1_a + cfg.i_dark_a);
    let shot_0_a2 = b * (i_0_a + cfg.i_dark_a);
    let xtalk_a2 = (cfg.resp_a_per_w * avg * xtalk).powi(2);
    let sigma_1_a = (thermal_a2 + shot_1_a2 + xtalk_a2).sqrt();
    let sigma_0_a = (thermal_a2 + shot_0_a2 + xtalk_a2).sqrt();
    let q_factor = (i_1_a - i_0_a) / (sigma_1_a + sigma_0_a);
    if ![
        p_1_w, p_0_w, i_1_a, i_0_a, shot_1_a2, shot_0_a2, sigma_1_a, sigma_0_a, q_factor,
    ]
    .iter()
    .all(|x| x.is_normal() && *x > 0.0)
        || (p_1_w.midpoint(p_0_w) / avg - 1.0).abs() > 1e-12
    {
        return Err("invalid receiver eye or noise power");
    }
    let target_q = required_q(cfg.target_ber);
    let contrast = (er - 1.0) / (er + 1.0);
    let p_rx_req_w = sensitivity(cfg, target_q, contrast, xtalk, b, thermal_a2)?;
    Ok(ReceiverMetrics {
        p_1_w,
        p_0_w,
        i_1_a,
        i_0_a,
        thermal_a2,
        shot_1_a2,
        shot_0_a2,
        xtalk_a2,
        sigma_1_a,
        sigma_0_a,
        q_factor,
        snr_db: 20.0 * q_factor.log10(),
        ber: ber(q_factor),
        target_q,
        p_rx_req_w,
        link_margin_db: 10.0 * (avg.log10() - p_rx_req_w.log10()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erfc_matches_reference_through_eight() {
        for (x, expected) in [
            (0.0, 1.0),
            (0.1, 0.887537083981715),
            (0.5, 0.4795001221869535),
            (1.0, 0.15729920705028513),
            (1.25, 0.07709987174354177),
            (1.5, 0.033894853524689274),
            (2.0, 4.677734981047266e-3),
            (2.5, 4.069520174449589e-4),
            (3.0, 2.209049699858544e-5),
            (3.5, 7.430983723414128e-7),
            (4.0, 1.541725790028002e-8),
            (4.5, 1.9661604415428876e-10),
            (5.0, 1.537459794428035e-12),
            (5.5, 7.357847917974398e-15),
            (6.0, 2.1519736712498913e-17),
            (6.5, 3.8421483271206475e-20),
            (7.0, 4.183825607779414e-23),
            (7.5, 2.776649386030569e-26),
            (8.0, 1.1224297172982926e-29),
        ] {
            assert!((erfc(x) / expected - 1.0).abs() < 1e-12, "x={x}");
        }
        assert_eq!(erfc(40.0), 0.0);
        assert!((required_q(1e-12) - 7.034483825301131).abs() < 1e-12);
    }
}
