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
        (0..self.len).filter(|i| self.get(*i))
    }
}

/// A matrix of rows of bits, all of one length (the columns).
#[derive(Clone, Debug, PartialEq, Eq)]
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
            for r in 0..n {
                if r != col && a[r].get(col) {
                    let (pa, pi) = (a[col].clone(), inv[col].clone());
                    a[r].xor(&pa);
                    inv[r].xor(&pi);
                }
            }
        }
        Some(Mat { rows: inv })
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
    (0..32).find(|k| *t == rotl32(*k))
}
