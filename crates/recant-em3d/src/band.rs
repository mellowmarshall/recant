use crate::Result;

pub(crate) struct Band {
    data: Vec<f64>,
    stride: usize,
}

impl Band {
    pub fn new(n: usize, stride: usize) -> Result<Self> {
        let count = n
            .checked_mul(stride)
            .filter(|&x| x <= 16_000_000)
            .ok_or("mesh too large")?;
        Ok(Self {
            data: vec![0.; count],
            stride,
        })
    }

    pub fn add(&mut self, i: usize, j: usize, value: f64) {
        if j >= i {
            self.data[i * self.stride + j - i] += value;
        }
    }

    pub fn factor(&mut self) -> Result<()> {
        let s = self.stride;
        let n = self.data.len() / s;
        for i in 0..n {
            let m = (n - i).min(s);
            let (prev, next) = self.data.split_at_mut((i + 1) * s);
            let row = &mut prev[i * s..i * s + m];
            if !crate::positive(row[0]) {
                return Err("singular finite element matrix");
            }
            let inv = row[0].sqrt().recip();
            row[0] = inv;
            for v in &mut row[1..] {
                *v *= inv;
            }
            for (k, target) in (1..m).zip(next.chunks_exact_mut(s)) {
                let a = row[k];
                if a != 0. {
                    for (u, v) in target[..m - k].iter_mut().zip(&row[k..]) {
                        *u -= a * v;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn solve(&self, rhs: &mut [f64]) -> Result<()> {
        let s = self.stride;
        let n = rhs.len();
        for (i, row) in self.data.chunks_exact(s).enumerate() {
            let x = rhs[i] * row[0];
            rhs[i] = x;
            for (y, a) in rhs[i + 1..n.min(i + s)].iter_mut().zip(&row[1..]) {
                *y -= x * a;
            }
        }
        for (i, row) in self.data.chunks_exact(s).enumerate().rev() {
            let mut x = rhs[i];
            for (y, a) in rhs[i + 1..n.min(i + s)].iter().zip(&row[1..]) {
                x -= y * a;
            }
            rhs[i] = x * row[0];
        }
        if !rhs.iter().copied().all(f64::is_finite) {
            return Err("non-finite field solution");
        }
        Ok(())
    }
}
