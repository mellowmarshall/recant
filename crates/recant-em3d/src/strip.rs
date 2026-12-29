use crate::{Loop, Result, peec::mutual, positive, sigma, skin_depth};
use std::{
    f64::consts::TAU,
    ops::{Add, Mul, Sub},
};

#[derive(Clone, Copy, Default)]
pub(crate) struct Z {
    pub re: f64,
    pub im: f64,
}

impl Add for Z {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self {
            re: self.re + b.re,
            im: self.im + b.im,
        }
    }
}

impl Sub for Z {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self {
            re: self.re - b.re,
            im: self.im - b.im,
        }
    }
}

impl Mul for Z {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        Self {
            re: self.re * b.re - self.im * b.im,
            im: self.re * b.im + self.im * b.re,
        }
    }
}

impl Z {
    fn inv(self) -> Result<Self> {
        let mag = self.re * self.re + self.im * self.im;
        if !positive(mag) {
            return Err("singular filament network");
        }
        Ok(Self {
            re: self.re / mag,
            im: -self.im / mag,
        })
    }
}

fn eliminate(mut z: Vec<Vec<Z>>, mut rhs: Vec<Z>) -> Result<Vec<Z>> {
    let n = rhs.len();
    for k in 0..n {
        let (prev, tail) = z.split_at_mut(k + 1);
        let pivot = &prev[k];
        let inv = pivot[k].inv()?;
        for (i, row) in (k + 1..n).zip(tail) {
            let scale = row[k] * inv;
            for (v, &p) in row[k + 1..].iter_mut().zip(&pivot[k + 1..]) {
                *v = *v - scale * p;
            }
            rhs[i] = rhs[i] - scale * rhs[k];
        }
    }
    for k in (0..n).rev() {
        let mut b = rhs[k];
        for (&x, &a) in rhs[k + 1..].iter().zip(&z[k][k + 1..]) {
            b = b - x * a;
        }
        rhs[k] = b * z[k][k].inv()?;
    }
    Ok(rhs)
}

pub(crate) struct Strip {
    reactance: Vec<Vec<f64>>,
    pub filaments: Vec<Loop>,
    bins: usize,
    width: f64,
    thickness: f64,
    omega: f64,
}

impl Strip {
    pub fn new(turns: &[Loop], width: f64, thickness: f64, f: f64, bins: usize) -> Self {
        let step = width / bins as f64;
        let omega = TAU * f;
        let mut loops = Vec::new();
        for &ring in turns {
            for i in 0..bins {
                loops.push(Loop {
                    radius: ring.radius - 0.5 * width + (i as f64 + 0.5) * step,
                    z: 0.,
                    wire: step * (-1.5f64).exp(),
                });
            }
        }
        let mut reactance = vec![vec![0.; loops.len()]; loops.len()];
        for (i, &a) in loops.iter().enumerate() {
            reactance[i][i] = omega * a.external();
            for (j, &b) in loops[..i].iter().enumerate() {
                let x = omega * mutual(a, b);
                reactance[i][j] = x;
                reactance[j][i] = x;
            }
        }
        Self {
            reactance,
            filaments: loops,
            bins,
            width: step,
            thickness,
            omega,
        }
    }

    pub fn solve(&self, temp: f64) -> Result<(f64, f64, Vec<Z>)> {
        let x = self.thickness / skin_depth(self.omega / TAU, temp)?;
        let dowell = if x > 50. {
            x * 0.5
        } else if x < 1e-3 {
            1. + x.powi(4) / 180.
        } else {
            x * 0.5 * (x.sinh() + x.sin()) / (x.cosh() - x.cos())
        };
        let per_m = dowell / (sigma(temp) * self.width * self.thickness);
        let z = |i: usize, j: usize| Z {
            re: if i == j {
                TAU * self.filaments[i].radius * per_m
            } else {
                0.
            },
            im: self.reactance[i][j],
        };
        let n = self.filaments.len();
        let refs: Vec<_> = (0..n).step_by(self.bins).collect();
        let remaining: Vec<_> = (0..n).filter(|i| !i.is_multiple_of(self.bins)).collect();
        let base = |i: usize| i / self.bins * self.bins;
        let mut rhs = Vec::new();
        let mut matrix = Vec::new();
        for &i in &remaining {
            let drop = |j: usize| z(i, j) - z(base(i), j);
            rhs.push(refs.iter().fold(Z::default(), |v, &j| v - drop(j)));
            matrix.push(remaining.iter().map(|&j| drop(j) - drop(base(j))).collect());
        }
        let solution = eliminate(matrix, rhs)?;
        let mut currents = vec![Z::default(); n];
        for &i in &refs {
            currents[i].re = 1.;
        }
        for (&i, v) in remaining.iter().zip(solution) {
            currents[i] = v;
            currents[base(i)] = currents[base(i)] - v;
        }
        let mut port = Z::default();
        for i in refs {
            for (j, &v) in currents.iter().enumerate() {
                port = port + v * z(i, j);
            }
        }
        if !positive(port.re) || !positive(port.im) {
            return Err("non-passive filament network");
        }
        Ok((port.im / self.omega, port.re, currents))
    }
}
