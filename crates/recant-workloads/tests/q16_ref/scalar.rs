//! The range check and the nearest integer square root of the i128
//! reference (see `round.rs`).

/// v if it is an i32 value.
pub fn fit(v: i128) -> Option<i128> {
    (i128::from(i32::MIN)..=i128::from(i32::MAX))
        .contains(&v)
        .then_some(v)
}

/// √v rounded to nearest, for v < 2^126.
pub fn sqrt_nearest(v: u128) -> u128 {
    let r = v.isqrt();
    if 4 * v >= (2 * r + 1) * (2 * r + 1) {
        r + 1
    } else {
        r
    }
}
