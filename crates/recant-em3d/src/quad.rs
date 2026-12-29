use crate::{Result, band::Band};

pub(crate) const GAUSS: [f64; 2] = [0.21132486540518713, 0.7886751345948129];
pub(crate) fn axis(
    mut stops: Vec<f64>,
    precision: f64,
    step: impl Fn(f64, f64) -> (f64, usize),
) -> Result<Vec<f64>> {
    for x in &mut stops {
        *x = (*x * precision).round_ties_even() / precision;
    }
    stops.sort_by(f64::total_cmp);
    stops.dedup();
    let mut grid = vec![stops[0]];
    for pair in stops.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span = b - a;
        if span <= if precision == 1e10 { 1e-9 } else { 1e-11 } {
            continue;
        }
        let (h, min_n) = step((a + b) * 0.5, span);
        let n = min_n.max((span / h).ceil() as usize);
        if n > 4096 - grid.len() || n == 0 {
            return Err("invalid mesh subdivision");
        }
        let dx = span / n as f64;
        grid.extend((1..n).map(|i| a + dx * i as f64));
        grid.push(b);
    }
    if grid.len() < 2 {
        return Err("degenerate mesh");
    }
    Ok(grid)
}

pub(crate) struct Grid {
    pub x: Vec<f64>,
    pub mirror_x: bool,
    pub z: Vec<f64>,
}

pub(crate) struct Point {
    pub x: f64,
    pub z: f64,
    pub weight: f64,
    pub dx: [f64; 4],
    pub dz: [f64; 4],
    shape: [f64; 4],
}

impl Grid {
    fn columns(&self) -> usize {
        if self.mirror_x {
            self.x.len().div_ceil(2)
        } else {
            self.x.len()
        }
    }

    fn index(&self, i: usize, j: usize) -> usize {
        let x = if self.mirror_x {
            (2 * i).abs_diff(self.x.len() - 1) / 2
        } else {
            i
        };
        if self.columns() <= self.z.len() {
            j * self.columns() + x
        } else {
            x * self.z.len() + j
        }
    }

    pub fn elements(&self, mut visit: impl FnMut([usize; 4], Point)) {
        for (i, x) in self.x.windows(2).enumerate() {
            let w = x[1] - x[0];
            for (j, z) in self.z.windows(2).enumerate() {
                let h = z[1] - z[0];
                let nodes = [
                    self.index(i, j),
                    self.index(i + 1, j),
                    self.index(i, j + 1),
                    self.index(i + 1, j + 1),
                ];
                for u in GAUSS {
                    for v in GAUSS {
                        visit(
                            nodes,
                            Point {
                                x: x[0] + u * w,
                                z: z[0] + v * h,
                                weight: w * h / 4.,
                                shape: [(1. - u) * (1. - v), u * (1. - v), (1. - u) * v, u * v],
                                dx: [(v - 1.) / w, (1. - v) / w, -v / w, v / w],
                                dz: [(u - 1.) / h, -u / h, (1. - u) / h, u / h],
                            },
                        );
                    }
                }
            }
        }
    }

    pub fn solve(
        &self,
        channels: usize,
        boundary: impl Fn(f64, f64) -> Option<(usize, f64)>,
        coeff: impl Fn(f64, f64) -> (f64, f64),
    ) -> Result<Vec<Vec<f64>>> {
        let count = self.columns() * self.z.len();
        if count > 400_000 {
            return Err("mesh too large");
        }
        let mut bc = vec![None; count];
        for (i, &x) in self.x.iter().enumerate() {
            for (j, &z) in self.z.iter().enumerate() {
                bc[self.index(i, j)] = boundary(x, z);
            }
        }
        let mut free = 0;
        let map: Vec<_> = bc
            .iter()
            .map(|b| {
                let idx = free;
                free += usize::from(b.is_none());
                idx
            })
            .collect();
        let mut matrix = Band::new(free, self.columns().min(self.z.len()) + 2)?;
        let mut rhs = vec![vec![0.; free]; channels];
        self.elements(|nodes, p| {
            let (k, s) = coeff(p.x, p.z);
            for (a, &i) in nodes.iter().enumerate() {
                if bc[i].is_some() {
                    continue;
                }
                let row = map[i];
                rhs[0][row] += p.weight * s * p.shape[a];
                for (b, &j) in nodes.iter().enumerate() {
                    let entry = p.weight * k * (p.dx[a] * p.dx[b] + p.dz[a] * p.dz[b]);
                    if let Some((ch, v)) = bc[j] {
                        rhs[ch][row] -= entry * v;
                    } else {
                        matrix.add(row, map[j], entry);
                    }
                }
            }
        });
        matrix.factor()?;
        rhs.into_iter()
            .enumerate()
            .map(|(ch, mut b)| {
                matrix.solve(&mut b)?;
                Ok(bc
                    .iter()
                    .enumerate()
                    .map(|(i, bc)| match bc {
                        Some((c, v)) if ch == *c => *v,
                        Some(_) => 0.,
                        None => b[map[i]],
                    })
                    .collect())
            })
            .collect()
    }

    pub fn capacitance(
        &self,
        channels: usize,
        boundary: impl Fn(f64, f64) -> Option<(usize, f64)>,
        eps: impl Fn(f64, f64) -> f64,
    ) -> Result<Vec<Vec<f64>>> {
        let potentials = self.solve(channels, boundary, |x, z| (eps(x, z), 0.))?;
        let mut c = vec![vec![0.; channels]; channels];
        self.elements(|nodes, p| {
            let mut grad = [[0.; 2]; 16];
            for (g, phi) in grad.iter_mut().zip(&potentials) {
                *g = p.gradient(nodes, phi);
            }
            let weight = crate::EPS0 * p.weight * eps(p.x, p.z);
            for (i, row) in c.iter_mut().enumerate() {
                for (j, v) in row.iter_mut().enumerate() {
                    *v += weight * (grad[i][0] * grad[j][0] + grad[i][1] * grad[j][1]);
                }
            }
        });
        Ok(c)
    }
}

impl Point {
    pub fn gradient(&self, nodes: [usize; 4], phi: &[f64]) -> [f64; 2] {
        let mut g = [0.; 2];
        for (k, i) in nodes.into_iter().enumerate() {
            g[0] += self.dx[k] * phi[i];
            g[1] += self.dz[k] * phi[i];
        }
        g
    }
}
