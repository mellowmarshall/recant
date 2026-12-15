//! The CORDIC part of the i128 reference (see `round.rs`): complex
//! multiplication by (1 ∓ i·2^−i) with floor division, constants
//! recomputed from f64 by the documented rules.

use crate::round::{rnd, wrap};

/// round(x·2^bits) half up, from f64 (exact for the values used).
pub fn quantize(x: f64, bits: i32) -> i128 {
    (x * 2f64.powi(bits) + 0.5).floor() as i128
}

/// The CORDIC constants by the documented rules: the atan table, π/2,
/// and 1/K (2^−32, 2^−32 and 2^−40 units).
pub fn cordic_constants(n: usize) -> (Vec<i128>, i128, i128) {
    let table = (0..n)
        .map(|i| quantize((-(i as f64)).exp2().atan(), 32))
        .collect();
    let k: f64 = (0..n)
        .map(|i| (1.0 + (-2.0 * i as f64).exp2()).sqrt())
        .product();
    (
        table,
        quantize(core::f64::consts::FRAC_PI_2, 32),
        quantize(1.0 / k, 40),
    )
}

/// (magnitude, angle) of the Q16.16 vector (x, y), both Q16.16; the
/// magnitude is not range-checked.
pub fn polar(x: i128, y: i128) -> (i128, i128) {
    if x == 0 && y == 0 {
        return (0, 0);
    }
    let (table, half_pi, inv_k) = cordic_constants(20);
    let (mut re, mut im) = (x * 65536, y * 65536);
    let mut z = 0;
    if re < 0 {
        // Multiply by −i (turn by −π/2) or by +i (turn by +π/2).
        let s = if im >= 0 { -1 } else { 1 };
        (re, im) = (-s * im, s * re);
        z = -s * half_pi;
    }
    for (i, a) in table.iter().enumerate() {
        let p = 1i128 << i;
        let s = if im >= 0 { 1 } else { -1 };
        // (re + i·im)·(1 − s·i/2^i), each shifted term floored.
        (re, im) = (re + s * im.div_euclid(p), im - s * re.div_euclid(p));
        z += s * a;
    }
    let angle = wrap(rnd(z, 1 << 16).unwrap());
    (rnd(re * inv_k, 1 << 56).unwrap(), angle)
}

/// The Q16.16 vector (x, y) turned by the Q16.16 angle `angle` in rotation
/// mode, each component Q16.16 and not range-checked.
pub fn turned(x: i128, y: i128, angle: i128) -> (i128, i128) {
    let (table, half_pi, inv_k) = cordic_constants(20);
    let (mut re, mut im) = (x * 65536, y * 65536);
    let mut z = wrap(angle) * 65536;
    let s = (z > half_pi) as i128 - (z < -half_pi) as i128;
    (re, im) = (re - s * s * re - s * im, im - s * s * im + s * re);
    z -= s * half_pi;
    for (i, a) in table.iter().enumerate() {
        let p = 1i128 << i;
        let s = if z >= 0 { 1 } else { -1 };
        (re, im) = (re - s * im.div_euclid(p), im + s * re.div_euclid(p));
        z -= s * a;
    }
    (
        rnd(re * inv_k, 1 << 56).unwrap(),
        rnd(im * inv_k, 1 << 56).unwrap(),
    )
}
