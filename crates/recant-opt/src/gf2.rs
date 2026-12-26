//! Bit vectors and bit matrices over GF(2): the meaning of a linear region
//! (`crate::region`) and the algebra of its synthesis (`crate::synth`).
//! Bit `i` of a word is its bit of weight 2^i; bit `32 j + i` of a region
//! vector is bit `i` of the region's slot `j`.

/// A vector of `len` bits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bits {
    len: usize,
    w: Vec<u64>,
}

impl Bits {
    /// `len` zero bits.
    pub fn zero(len: usize) -> Bits {
        Bits {
            len,
            w: vec![0; len.div_ceil(64)],
        }
    }

    /// The vector with only bit `i` set.
    pub fn unit(len: usize, i: usize) -> Bits {
        let mut b = Bits::zero(len);
        b.flip(i);
        b
    }

    /// The number of bits.
    pub fn width(&self) -> usize {
        self.len
    }

    pub(crate) fn as_words(&self) -> &[u64] {
        &self.w
    }

    /// Is every bit 0?
    pub fn is_zero(&self) -> bool {
        self.w.iter().all(|w| *w == 0)
    }

    /// Bit `i`.
    pub fn get(&self, i: usize) -> bool {
        self.w[i / 64] >> (i % 64) & 1 == 1
    }

    /// Flip bit `i`.
    pub fn flip(&mut self, i: usize) {
        self.w[i / 64] ^= 1 << (i % 64);
    }

    /// `self ^= o`.
    pub fn xor(&mut self, o: &Bits) {
        debug_assert_eq!(self.len, o.len, "bit vectors of one length");
        for (a, b) in self.w.iter_mut().zip(&o.w) {
            *a ^= b;
        }
    }

    /// The parity of `self & o`: their inner product over GF(2).
    pub fn dot(&self, o: &Bits) -> bool {
        self.w
            .iter()
            .zip(&o.w)
            .fold(0, |p, (a, b)| p ^ (a & b).count_ones())
            & 1
            == 1
    }

    /// The 32 bits `32 j .. 32 j + 32` as a word (`len` is a multiple of 32).
    pub fn word(&self, j: usize) -> u32 {
        (self.w[j / 2] >> (32 * (j % 2))) as u32
    }

    /// Set bits `32 j .. 32 j + 32` to the word `v`.
    pub fn set_word(&mut self, j: usize, v: u32) {
        let sh = 32 * (j % 2);
        let w = &mut self.w[j / 2];
        *w = (*w & !(0xffff_ffff_u64 << sh)) | (u64::from(v) << sh);
    }

    /// The indices of the set bits, in order.
    pub fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        let len = self.len;
        self.w
            .iter()
            .enumerate()
            .flat_map(|(wi, &word)| {
                let mut rem = word;
                let base = wi * 64;
                std::iter::from_fn(move || {
                    if rem == 0 {
                        return None;
                    }
                    let tz = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    Some(base + tz)
                })
            })
            .take_while(move |&i| i < len)
    }
}

/// A matrix of rows of bits, all of one length (the columns).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mat {
    /// The rows.
    pub rows: Vec<Bits>,
}

impl Mat {
    /// The `n × n` identity.
    pub fn identity(n: usize) -> Mat {
        Mat {
            rows: (0..n).map(|i| Bits::unit(n, i)).collect(),
        }
    }

    /// `self · o`: row `r` is the sum of the rows of `o` that row `r` of
    /// `self` selects.
    pub fn mul(&self, o: &Mat) -> Mat {
        let cols = o.rows.first().map_or(0, Bits::width);
        Mat {
            rows: self
                .rows
                .iter()
                .map(|r| combine(r, &o.rows, cols))
                .collect(),
        }
    }

    /// `self · v`.
    pub fn apply(&self, v: &Bits) -> Bits {
        let mut out = Bits::zero(self.rows.len());
        for (i, r) in self.rows.iter().enumerate() {
            if r.dot(v) {
                out.flip(i);
            }
        }
        out
    }

    /// The inverse of a square matrix, by Gauss–Jordan elimination; `None`
    /// when it is singular.
    pub fn inverse(&self) -> Option<Mat> {
        let n = self.rows.len();
        let mut a = self.rows.clone();
        let mut inv = Mat::identity(n).rows;
        for col in 0..n {
            let pivot = (col..n).find(|r| a[*r].get(col))?;
            a.swap(col, pivot);
            inv.swap(col, pivot);
            let (a_hi, a_rest) = a.split_at_mut(col);
            let (a_piv, a_lo) = a_rest.split_first_mut().unwrap();
            let (i_hi, i_rest) = inv.split_at_mut(col);
            let (i_piv, i_lo) = i_rest.split_first_mut().unwrap();
            for (ar, ir) in a_hi.iter_mut().zip(i_hi.iter_mut()) {
                if ar.get(col) {
                    ar.xor(a_piv);
                    ir.xor(i_piv);
                }
            }
            for (ar, ir) in a_lo.iter_mut().zip(i_lo.iter_mut()) {
                if ar.get(col) {
                    ar.xor(a_piv);
                    ir.xor(i_piv);
                }
            }
        }
        Some(Mat { rows: inv })
    }

    /// The inverse of a square matrix whose rows outside `active` are identity
    /// rows (`e_r`): only eliminates the `active` rows and columns, yielding
    /// the exact same inverse as [`Mat::inverse`].
    pub fn inverse_active(&self, active: &[usize]) -> Option<Mat> {
        let n = self.rows.len();
        let k = active.len();
        debug_assert!({
            let mut seen = vec![false; n];
            let mut ok = true;
            for &r in active {
                if r >= n || seen[r] {
                    ok = false;
                    break;
                }
                seen[r] = true;
            }
            ok && (0..n).all(|r| seen[r] || self.rows[r] == Bits::unit(n, r))
        });
        let mut inv_all = Mat::identity(n).rows;
        if k == 0 {
            return Some(Mat { rows: inv_all });
        }
        let mut a: Vec<Bits> = active.iter().map(|&r| self.rows[r].clone()).collect();
        let mut inv: Vec<Bits> = active.iter().map(|&r| Bits::unit(n, r)).collect();
        for (ci, &col) in active.iter().enumerate() {
            let pivot = (ci..k).find(|&r| a[r].get(col))?;
            a.swap(ci, pivot);
            inv.swap(ci, pivot);
            let (a_hi, a_rest) = a.split_at_mut(ci);
            let (a_piv, a_lo) = a_rest.split_first_mut().unwrap();
            let (i_hi, i_rest) = inv.split_at_mut(ci);
            let (i_piv, i_lo) = i_rest.split_first_mut().unwrap();
            for (ar, ir) in a_hi.iter_mut().zip(i_hi.iter_mut()) {
                if ar.get(col) {
                    ar.xor(a_piv);
                    ir.xor(i_piv);
                }
            }
            for (ar, ir) in a_lo.iter_mut().zip(i_lo.iter_mut()) {
                if ar.get(col) {
                    ar.xor(a_piv);
                    ir.xor(i_piv);
                }
            }
        }
        for (ci, &r) in active.iter().enumerate() {
            // `a[ci]` has `e_r` on active columns and `A^{-1} B` on inactive columns;
            // `inv[ci]` has `A^{-1}` on active columns and 0 on inactive columns.
            a[ci].flip(r);
            inv[ci].xor(&a[ci]);
            inv_all[r] = std::mem::replace(&mut inv[ci], Bits::zero(0));
        }
        Some(Mat { rows: inv_all })
    }
}

/// The sum of the rows of `rows` that `sel` selects, `cols` bits long.
fn combine(sel: &Bits, rows: &[Bits], cols: usize) -> Bits {
    let mut out = Bits::zero(cols);
    for j in sel.ones() {
        out.xor(&rows[j]);
    }
    out
}

/// An affine map `x ↦ M x ⊕ c` on bit vectors.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Affine {
    /// The linear part.
    pub m: Mat,
    /// The constant.
    pub c: Bits,
}

/// A 32 × 32 bit matrix on words: `t[r]` is the set of input bits that
/// output bit `r` sums.
pub type Mat32 = [u32; 32];

/// The identity on words.
pub fn identity32() -> Mat32 {
    std::array::from_fn(|r| 1 << r)
}

/// The rotation left by `k` (bit `r` of the result is bit `r - k mod 32`).
pub fn rotl32(k: u32) -> Mat32 {
    std::array::from_fn(|r| 1 << ((r as u32 + 32 - k % 32) % 32))
}

/// `a ∘ b`: first `b`, then `a`.
pub fn compose32(a: &Mat32, b: &Mat32) -> Mat32 {
    std::array::from_fn(|r| {
        (0..32)
            .filter(|j| a[r] >> j & 1 == 1)
            .fold(0, |acc, j| acc ^ b[j])
    })
}

/// The rotation `t` is, as its left amount in `0..32`, if it is one.
pub fn rotation(t: &Mat32) -> Option<u32> {
    let row0 = t[0];
    if row0.count_ones() != 1 {
        return None;
    }
    let k = (32 - row0.trailing_zeros()) & 31;
    (1..32)
        .all(|r| t[r] == 1u32 << ((r as u32 + 32 - k) & 31))
        .then_some(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_active_matches_full_inverse() {
        let n = 96;
        let mut m = Mat::identity(n);
        let active: Vec<usize> = (0..32).chain(64..96).collect();
        // Mix active rows into both active and inactive columns (keeping invertible).
        for (idx, &r) in active.iter().enumerate() {
            m.rows[r].flip(32 + (idx % 32));
            if idx + 1 < active.len() {
                m.rows[r].flip(active[idx + 1]);
            }
        }
        let full = m.inverse().expect("full inverse");
        let fast = m.inverse_active(&active).expect("active inverse");
        assert_eq!(fast, full);
        assert_eq!(fast.mul(&m), Mat::identity(n));
    }

    #[test]
    fn ones_matches_bit_scan() {
        let mut b = Bits::zero(130);
        for i in [0, 1, 31, 32, 63, 64, 65, 127, 129] {
            b.flip(i);
        }
        let got: Vec<usize> = b.ones().collect();
        assert_eq!(got, vec![0, 1, 31, 32, 63, 64, 65, 127, 129]);
    }
}
