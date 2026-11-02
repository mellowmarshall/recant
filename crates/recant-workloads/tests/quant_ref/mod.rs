//! Shared test oracles for the INT8 kernels: the Numerical Recipes LCG and
//! an `i128` reference of TFLite's requantization written from its formula
//! (not from the gemmlowp mask-and-shift code).

/// The Numerical Recipes LCG s ← 1664525·s + 1013904223 (mod 2^32).
pub struct Lcg(pub u32);

impl Lcg {
    /// The next state, as `i32`.
    pub fn next_i32(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 as i32
    }

    /// The top byte of the next state, as `i8`.
    pub fn next_i8(&mut self) -> i8 {
        (self.next_i32() >> 24) as i8
    }

    /// A value in [0, n).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_i32() as u32 >> 8) as usize % n
    }
}

/// round₂(round₁(x·2^ℓ·m / 2^31) / 2^r) in `i128`, ℓ = max(shift, 0),
/// r = max(−shift, 0): round₁ half up (INT32_MIN·INT32_MIN saturating to
/// INT32_MAX), round₂ half away from zero, written with `div_euclid` and
/// magnitudes. `None` if x·2^ℓ does not fit in an i32.
pub fn mbqm_reference(x: i32, m: i32, shift: i32) -> Option<i32> {
    let (l, r) = (shift.max(0), (-shift).max(0));
    let xl = i128::from(x) << l;
    if xl < i128::from(i32::MIN) || xl > i128::from(i32::MAX) {
        return None;
    }
    let first = if xl == i128::from(i32::MIN) && m == i32::MIN {
        i128::from(i32::MAX)
    } else {
        (xl * i128::from(m) + (1 << 30)).div_euclid(1 << 31)
    };
    let second = if r == 0 {
        first
    } else {
        let mag = (first.abs() + (1 << (r - 1))).div_euclid(1 << r);
        first.signum() * mag
    };
    Some(second as i32)
}

/// clamp(mbqm_reference(acc) + Z_out, lo, hi) from an exact `i128`
/// accumulator (which must fit in an i32).
pub fn requant_reference(acc: i128, m: i32, shift: i32, zp: i8, lo: i8, hi: i8) -> i8 {
    let acc = i32::try_from(acc).expect("reference accumulator fits int32");
    let v = i128::from(mbqm_reference(acc, m, shift).expect("no overflow"));
    (v + i128::from(zp)).clamp(lo.into(), hi.into()) as i8
}
