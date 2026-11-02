//! X25519 (RFC 7748 §5): scalar multiplication on the Montgomery curve
//! Curve25519 with the Montgomery ladder, over the field GF(2^255 − 19).
//!
//! Field elements are five unsigned 51-bit limbs, least significant first:
//! the value is `l[0] + l[1]·2^51 + l[2]·2^102 + l[3]·2^153 + l[4]·2^204`.
//! Products are taken in `u128`, and the wrap-around 2^255 ≡ 19 (mod p) folds
//! the high half back into the low limbs. A limb may hold a little more than
//! 51 bits between operations; only [`Fe::to_bytes`] fully reduces modulo p.
//!
//! The ladder follows the RFC pseudocode line by line, including the
//! conditional swap done with a mask (no branch on secret bits), so a
//! hardware model can follow the same data-independent sequence of steps.

/// The u-coordinate of the base point: 9, as 32 little-endian bytes.
pub const BASEPOINT: [u8; 32] = {
    let mut b = [0u8; 32];
    b[0] = 9;
    b
};

/// The ladder constant a24 = (486662 − 2) / 4 (RFC 7748 §5).
const A24: u64 = 121_665;

const MASK51: u64 = (1 << 51) - 1;

/// An element of GF(2^255 − 19) as five 51-bit limbs (see the module docs).
#[derive(Clone, Copy)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    /// Decode 32 little-endian bytes, ignoring the top bit (bit 255), as RFC
    /// 7748 §5 requires. Values from p to 2^255 − 1 are accepted unreduced.
    fn from_bytes(b: &[u8; 32]) -> Fe {
        let word = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().expect("8 bytes"));
        // Bit offsets 0, 51, 102, 153, 204 start in bytes 0, 6, 12, 19, 25.
        Fe([
            word(0) & MASK51,
            (word(6) >> 3) & MASK51,
            (word(12) >> 6) & MASK51,
            (word(19) >> 1) & MASK51,
            (word(24) >> 12) & MASK51,
        ])
    }

    /// Encode as 32 little-endian bytes of the value fully reduced modulo p.
    fn to_bytes(self) -> [u8; 32] {
        let mut l = self.carry().carry().0;
        // Now l < 2^255 + small. Find q = 1 if l ≥ p (that is, l + 19 ≥
        // 2^255), else 0, by propagating the carry of l + 19 to the top.
        let mut q = (l[0] + 19) >> 51;
        for x in &l[1..] {
            q = (x + q) >> 51;
        }
        // l − q·p = l + 19q − q·2^255: add 19q, carry, drop bit 255.
        l[0] += 19 * q;
        for i in 0..4 {
            l[i + 1] += l[i] >> 51;
            l[i] &= MASK51;
        }
        l[4] &= MASK51;
        let mut out = [0u8; 32];
        let mut acc: u128 = 0;
        let mut bits = 0;
        let mut k = 0;
        for x in l {
            acc |= u128::from(x) << bits;
            bits += 51;
            while bits >= 8 {
                out[k] = acc as u8;
                acc >>= 8;
                bits -= 8;
                k += 1;
            }
        }
        out[k] = acc as u8; // the last 7 bits (5 · 51 = 255 = 31 · 8 + 7)
        out
    }

    /// One carry pass: each limb keeps its low 51 bits and passes the rest
    /// up; the carry out of the top limb re-enters limb 0 times 19.
    fn carry(self) -> Fe {
        let mut l = self.0;
        for i in 0..4 {
            l[i + 1] += l[i] >> 51;
            l[i] &= MASK51;
        }
        let c = l[4] >> 51;
        l[4] &= MASK51;
        l[0] += 19 * c;
        Fe(l)
    }

    fn add(self, o: Fe) -> Fe {
        Fe(core::array::from_fn(|i| self.0[i] + o.0[i])).carry()
    }

    /// `self − o`, computed as `self + 4p − o` so no limb goes negative
    /// (every operand limb stays below 2^53 between operations).
    fn sub(self, o: Fe) -> Fe {
        const FOUR_P: [u64; 5] = [
            4 * (MASK51 - 18),
            4 * MASK51,
            4 * MASK51,
            4 * MASK51,
            4 * MASK51,
        ];
        Fe(core::array::from_fn(|i| self.0[i] + FOUR_P[i] - o.0[i])).carry()
    }

    /// Schoolbook product: limb i times limb j lands at position i + j; a
    /// position of 5 or more stands for 2^255 · 2^(51(i+j−5)), which is
    /// congruent to 19 times the same term at position i + j − 5.
    fn mul(self, o: Fe) -> Fe {
        let (a, b) = (self.0, o.0);
        let mut t = [0u128; 5];
        for i in 0..5 {
            for j in 0..5 {
                let p = u128::from(a[i]) * u128::from(b[j]);
                if i + j < 5 {
                    t[i + j] += p;
                } else {
                    t[i + j - 5] += 19 * p;
                }
            }
        }
        Fe::from_wide(t)
    }

    /// Reduce five wide limbs (each below 2^115) to an element: carry up
    /// through the limbs, fold the carry out of the top back in times 19,
    /// then carry limb 0 once more so every limb fits a `u64`.
    fn from_wide(mut t: [u128; 5]) -> Fe {
        for i in 0..4 {
            t[i + 1] += t[i] >> 51;
            t[i] &= u128::from(MASK51);
        }
        let c = t[4] >> 51;
        t[4] &= u128::from(MASK51);
        t[0] += 19 * c;
        t[1] += t[0] >> 51;
        t[0] &= u128::from(MASK51);
        Fe(core::array::from_fn(|i| t[i] as u64))
    }

    fn square(self) -> Fe {
        self.mul(self)
    }

    fn mul_small(self, k: u64) -> Fe {
        let t: [u128; 5] = core::array::from_fn(|i| u128::from(self.0[i]) * u128::from(k));
        Fe::from_wide(t)
    }

    /// The inverse as `self^(p − 2)` (Fermat), by square-and-multiply over
    /// the fixed bits of p − 2 = 2^255 − 21, most significant first. The
    /// exponent is public, so the sequence does not depend on secrets.
    fn invert(self) -> Fe {
        let mut e = [0xffu8; 32];
        e[0] = 0xeb;
        e[31] = 0x7f;
        let mut r = Fe::ONE;
        for t in (0..255).rev() {
            r = r.square();
            if (e[t / 8] >> (t % 8)) & 1 == 1 {
                r = r.mul(self);
            }
        }
        r
    }
}

/// Swap `a` and `b` when `swap` is 1, leave them when it is 0, using a mask
/// rather than a branch (RFC 7748 §5, "cswap").
fn cswap(swap: u64, a: &mut Fe, b: &mut Fe) {
    let mask = 0u64.wrapping_sub(swap);
    for i in 0..5 {
        let d = mask & (a.0[i] ^ b.0[i]);
        a.0[i] ^= d;
        b.0[i] ^= d;
    }
}

/// Clamp a scalar as RFC 7748 §5 "decodeScalar25519" does: clear the low
/// three bits and bit 255, set bit 254.
pub fn clamp_scalar(k: &[u8; 32]) -> [u8; 32] {
    let mut k = *k;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    k
}

/// X25519(k, u): the u-coordinate of k times the point with u-coordinate
/// `u`, both encoded as 32 little-endian bytes (RFC 7748 §5).
pub fn x25519(k: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let k = clamp_scalar(k);
    let x1 = Fe::from_bytes(u);
    let (mut x2, mut z2) = (Fe::ONE, Fe::ZERO);
    let (mut x3, mut z3) = (x1, Fe::ONE);
    let mut swap = 0u64;
    for t in (0..255).rev() {
        let k_t = u64::from((k[t / 8] >> (t % 8)) & 1);
        swap ^= k_t;
        cswap(swap, &mut x2, &mut x3);
        cswap(swap, &mut z2, &mut z3);
        swap = k_t;

        let a = x2.add(z2);
        let aa = a.square();
        let b = x2.sub(z2);
        let bb = b.square();
        let e = aa.sub(bb);
        let c = x3.add(z3);
        let d = x3.sub(z3);
        let da = d.mul(a);
        let cb = c.mul(b);
        x3 = da.add(cb).square();
        z3 = x1.mul(da.sub(cb).square());
        x2 = aa.mul(bb);
        z2 = e.mul(aa.add(e.mul_small(A24)));
    }
    cswap(swap, &mut x2, &mut x3);
    cswap(swap, &mut z2, &mut z3);
    x2.mul(z2.invert()).to_bytes()
}

/// The public key for private key `k`: X25519(k, 9) (RFC 7748 §6.1).
pub fn public_key(k: &[u8; 32]) -> [u8; 32] {
    x25519(k, &BASEPOINT)
}
