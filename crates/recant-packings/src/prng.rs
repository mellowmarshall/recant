//! Deterministic Mersenne Twister (MT19937) + Box-Muller Gaussian PRNG matching Python `random.Random`.

use std::f64::consts::TAU;

/// Deterministic MT19937 + Box-Muller PRNG matching Python 3's `random.Random`.
#[derive(Clone, Debug)]
pub struct PyRandom {
    mt: [u32; 624],
    index: usize,
    gauss_next: Option<f64>,
}

impl PyRandom {
    /// Seed MT19937 using Python's exact `init_by_array` expansion of an arbitrary `u128` integer.
    #[must_use]
    pub fn from_u128(seed: u128) -> Self {
        let mut key = Vec::with_capacity(4);
        if seed == 0 {
            key.push(0u32);
        } else {
            let mut s = seed;
            while s > 0 {
                key.push((s & 0xffff_ffff) as u32);
                s >>= 32;
            }
        }
        Self {
            mt: init_by_array(&key),
            index: 624,
            gauss_next: None,
        }
    }

    /// Seed MT19937 using Python's exact `init_by_array` expansion of a `u64` integer.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self::from_u128(u128::from(seed))
    }

    fn next_u32(&mut self) -> u32 {
        const MAG01: [u32; 2] = [0x0, 0x9908_b0df];
        if self.index >= 624 {
            for kk in 0..(624 - 397) {
                let y = (self.mt[kk] & 0x8000_0000) | (self.mt[kk + 1] & 0x7fff_ffff);
                self.mt[kk] = self.mt[kk + 397] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
            }
            for kk in (624 - 397)..623 {
                let y = (self.mt[kk] & 0x8000_0000) | (self.mt[kk + 1] & 0x7fff_ffff);
                self.mt[kk] = self.mt[kk - (624 - 397)] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
            }
            let y = (self.mt[623] & 0x8000_0000) | (self.mt[0] & 0x7fff_ffff);
            self.mt[623] = self.mt[396] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// Uniform `f64` in `[0.0, 1.0)` matching Python `Random.random()`.
    pub fn random(&mut self) -> f64 {
        let a = self.next_u32() >> 5;
        let b = self.next_u32() >> 6;
        ((f64::from(a)) * 67_108_864.0 + f64::from(b)) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Normal variate `N(mu, sigma^2)` matching Python `Random.gauss(mu, sigma)`.
    pub fn gauss(&mut self, mu: f64, sigma: f64) -> f64 {
        let z = if let Some(cached) = self.gauss_next.take() {
            cached
        } else {
            let x2pi = self.random() * TAU;
            let g2rad = (-2.0 * (1.0 - self.random()).ln()).sqrt();
            let (s, c) = x2pi.sin_cos();
            self.gauss_next = Some(s * g2rad);
            c * g2rad
        };
        mu + z * sigma
    }
}

fn init_genrand(s: u32) -> [u32; 624] {
    let mut mt = [0u32; 624];
    mt[0] = s;
    for i in 1..624 {
        mt[i] = 1_812_433_253u32
            .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
            .wrapping_add(i as u32);
    }
    mt
}

fn init_by_array(key: &[u32]) -> [u32; 624] {
    let mut mt = init_genrand(19_650_218u32);
    let mut i = 1usize;
    let mut j = 0usize;
    let k = 624.max(key.len());
    for _ in 0..k {
        mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1_664_525u32)))
            .wrapping_add(key[j])
            .wrapping_add(j as u32);
        i += 1;
        j += 1;
        if i >= 624 {
            mt[0] = mt[623];
            i = 1;
        }
        if j >= key.len() {
            j = 0;
        }
    }
    for _ in 0..623 {
        mt[i] = (mt[i] ^ ((mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(1_566_083_941u32)))
            .wrapping_sub(i as u32);
        i += 1;
        if i >= 624 {
            mt[0] = mt[623];
            i = 1;
        }
    }
    mt[0] = 0x8000_0000;
    mt
}
