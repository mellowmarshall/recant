//! Reproducible SplitMix64 draws for analytical perturbations.

pub(crate) struct SplitMix64(pub(crate) u64);

impl SplitMix64 {
    /// Center a 53-bit uniform draw and scale to the requested standard deviation.
    pub(crate) fn offset(&mut self, sigma: f64) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        if sigma == 0.0 {
            return 0.0;
        }
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let u = ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64;
        (2.0 * u - 1.0) * 3.0_f64.sqrt() * sigma
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_sigma_returns_positive_zero_and_advances_state() {
        let mut zero = SplitMix64(0);
        let mut unit = SplitMix64(0);
        for _ in 0..64 {
            let v = zero.offset(0.0);
            let _ = unit.offset(1.0);
            assert!(!v.is_sign_negative() && v == 0.0);
        }
        assert_eq!(zero.offset(1.0), unit.offset(1.0));
    }
}
