//! The XOR differential of 32-bit modular addition, natively
//! ([`crate::differential`] states it to Z3): Lipmaa and Moriai's
//! validity test and weight (FSE 2001, "Efficient Algorithms for
//! Computing Differential Properties of Addition"), and a pair that has
//! the differential, found bit by bit.
//!
//! `xdp+(α, β → γ)` is the probability over `x, y` that
//! `((x ⊕ α) + (y ⊕ β)) ⊕ (x + y) = γ`. It is not 0 iff
//! `eq(α≪1, β≪1, γ≪1) ∧ (α ⊕ β ⊕ γ ⊕ (β≪1)) = 0`, where
//! `eq(a, b, c) = (¬a ⊕ b) ∧ (¬a ⊕ c)` is 1 where the three agree; then it
//! is `2^-w` with `w` the ones of `¬eq(α, β, γ)` below the top bit.

/// `eq(a, b, c)`: 1 in each bit where `a`, `b` and `c` agree.
pub fn eq(a: u32, b: u32, c: u32) -> u32 {
    (!a ^ b) & (!a ^ c)
}

/// Whether `xdp+(α, β → γ) > 0`.
pub fn valid(alpha: u32, beta: u32, gamma: u32) -> bool {
    eq(alpha << 1, beta << 1, gamma << 1) & (alpha ^ beta ^ gamma ^ (beta << 1)) == 0
}

/// `-log2 xdp+(α, β → γ)` of a valid differential.
pub fn weight(alpha: u32, beta: u32, gamma: u32) -> u32 {
    (!eq(alpha, beta, gamma) & 0x7fff_ffff).count_ones()
}

/// Whether the pair `(x, y)` has the differential: `((x ⊕ α) + (y ⊕ β))
/// ⊕ (x + y) = γ`.
pub fn follows(x: u32, y: u32, alpha: u32, beta: u32, gamma: u32) -> bool {
    ((x ^ alpha).wrapping_add(y ^ beta)) ^ x.wrapping_add(y) == gamma
}

/// A pair `(x, y)` that has the differential `α, β → γ`, if any: bit `i`
/// of the sum's difference is `α_i ⊕ β_i ⊕ c_i ⊕ c'_i`, `c` and `c'` the
/// two additions' carries into bit `i`, so a search over the bits from the
/// bottom with the carry pair as its state finds one when one exists.
pub fn pair(alpha: u32, beta: u32, gamma: u32) -> Option<(u32, u32)> {
    // reach[i][s]: carry pair s = 2c + c' into bit i is reachable, and by
    // which (state, x bit, y bit) from bit i - 1
    let mut from = [[None::<(usize, u32, u32)>; 4]; 33];
    let mut reach = [[false; 4]; 33];
    reach[0][0] = true;
    for i in 0..32 {
        let (a, b, g) = ((alpha >> i) & 1, (beta >> i) & 1, (gamma >> i) & 1);
        for s in 0..4 {
            let (c, c2) = ((s >> 1) as u32, (s & 1) as u32);
            if !reach[i][s] || c ^ c2 != g ^ a ^ b {
                continue;
            }
            for (x, y) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let maj = |p: u32, q: u32, r: u32| (p & q) | (p & r) | (q & r);
                let n = (2 * maj(x, y, c) + maj(x ^ a, y ^ b, c2)) as usize;
                if !reach[i + 1][n] {
                    reach[i + 1][n] = true;
                    from[i + 1][n] = Some((s, x, y));
                }
            }
        }
    }
    let mut s = (0..4).find(|&s| reach[32][s])?;
    let (mut x, mut y) = (0u32, 0u32);
    for i in (0..32).rev() {
        let (p, xb, yb) = from[i + 1][s].expect("a reached state has a parent");
        x |= xb << i;
        y |= yb << i;
        s = p;
    }
    Some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exhaustively on 4-bit words (the formula with 4-bit shifts and
    /// masks): the validity test is exact and the weight is the
    /// probability.
    #[test]
    fn lipmaa_moriai_is_exact_on_four_bits() {
        let m = 0xf;
        let eq4 = |a: u32, b: u32, c: u32| (!a ^ b) & (!a ^ c) & m;
        for a in 0..16u32 {
            for b in 0..16u32 {
                let mut count = [0u32; 16];
                for x in 0..16u32 {
                    for y in 0..16u32 {
                        count[(((x ^ a) + (y ^ b)) ^ (x + y)) as usize & 15] += 1;
                    }
                }
                for (g, &n) in count.iter().enumerate() {
                    let g = g as u32;
                    let ok = eq4(a << 1, b << 1, g << 1) & (a ^ b ^ g ^ (b << 1)) & m == 0;
                    assert_eq!(ok, n > 0, "{a} {b} {g}");
                    if ok {
                        let w = (!eq4(a, b, g) & 0x7).count_ones();
                        assert_eq!(n * (1 << w), 256, "{a} {b} {g}");
                    }
                }
            }
        }
    }

    /// On 32 bits: a pair is found exactly for the valid differentials,
    /// and has its differential.
    #[test]
    fn a_pair_is_found_exactly_for_the_valid_differentials() {
        let mut s = 0x2545_f491u32;
        let mut next = || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s
        };
        let (mut yes, mut no) = (0, 0);
        for k in 0..4000 {
            let (a, b) = (next(), next());
            let g = match k % 3 {
                0 => a ^ b,
                1 => {
                    let (x, y) = (next(), next());
                    ((x ^ a).wrapping_add(y ^ b)) ^ x.wrapping_add(y)
                }
                _ => next(),
            };
            match pair(a, b, g) {
                Some((x, y)) => {
                    assert!(valid(a, b, g) && follows(x, y, a, b, g));
                    yes += 1;
                }
                None => {
                    assert!(!valid(a, b, g));
                    no += 1;
                }
            }
        }
        assert!(yes > 1000 && no > 1000, "{yes} {no}");
        assert_eq!(weight(0x8000_0000, 0x8000_0000, 0), 0);
        assert!(valid(0x8000_0000, 0, 0x8000_0000) && !valid(0, 0, 1));
    }
}
