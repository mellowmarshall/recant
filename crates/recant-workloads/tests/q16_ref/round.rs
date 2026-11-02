//! An independent i128 reference for the Q16.16 EKF of `ekf_q16`, written
//! from the module-doc formulas of `q16`, `qmatrix`, `cordic` and
//! `ekf_q16` with different code: rounding as quotient and remainder of
//! `div_euclid` / `rem_euclid` with a remainder test instead of the
//! library's ⌊(2n + d) / 2d⌋ and shifts; the integer square root from
//! `u128::isqrt` with the nearest root chosen by 4v ≥ (2r + 1)²; CORDIC as
//! complex multiplication by (1 ∓ i·2^−i) with floor division, and with
//! its constants recomputed from f64 by the documented rules; the angle
//! wrap by repeated ±2π; matrices as `Vec<Vec<i128>>` with every value
//! range-checked where the docs round it. `None` stands for any error.

/// ⌊n/d + ½⌋ for d ≠ 0.
pub fn rnd(n: i128, d: i128) -> Option<i128> {
    if d == 0 {
        return None;
    }
    let (n, d) = if d > 0 { (n, d) } else { (-n, -d) };
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    Some(if 2 * r >= d { q + 1 } else { q })
}

/// The Q16.16 π.
pub const PI_Q: i128 = 205_887;

/// a moved into [−π, π) by whole turns of 2·π.
pub fn wrap(mut a: i128) -> i128 {
    while a >= PI_Q {
        a -= 2 * PI_Q;
    }
    while a < -PI_Q {
        a += 2 * PI_Q;
    }
    a
}
