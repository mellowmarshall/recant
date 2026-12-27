use super::model::{IslandNode, LinkKind, SpatialSimTopology, positive};

/// Grounded graph Laplacian in W/K. Each edge contributes g(x_i − x_j)²
/// to the quadratic form and every component has a positive sink term.
/// The dense storage and factorization cost O(n²) and O(n³), respectively.
#[derive(Debug)]
pub struct ThermalNetwork {
    g: Vec<Vec<f64>>,
    sink: Vec<f64>,
    factor: Cholesky,
    pub(super) endpoints: Vec<(usize, usize)>,
}

fn overlap(a: &IslandNode, b: &IslandNode) -> f64 {
    let (width, height) = (a.area_mm2.sqrt(), b.area_mm2.sqrt());
    let span = |d: f64| (width.midpoint(height) - d.abs() * 1e-3).clamp(0.0, width.min(height));
    span(a.x_um - b.x_um) * span(a.y_um - b.y_um)
}

fn connect(g: &mut [Vec<f64>], i: usize, j: usize, w: f64) -> Result<(), &'static str> {
    if !positive(w) {
        return Err("invalid thermal conductance or coincident centres");
    }
    g[i][i] += w;
    g[j][j] += w;
    g[i][j] -= w;
    g[j][i] -= w;
    Ok(())
}

impl ThermalNetwork {
    /// All pairs in one tier spread heat laterally. Adjacent tiers exchange
    /// heat through overlapping oxide and any explicit parallel metal paths.
    pub fn new(topology: &SpatialSimTopology) -> Result<Self, &'static str> {
        let index = topology.indices()?;
        let nodes = &topology.islands;
        let n = nodes.len();
        let c = topology.config;
        let mut g = vec![vec![0.0; n]; n];
        let mut sink = vec![0.0; n];
        let mut grounded = [false; 256];
        for (i, a) in nodes.iter().enumerate() {
            if a.tier == 0 {
                sink[i] = a.area_mm2 / c.sink_k_mm2_per_w;
                if !positive(sink[i]) {
                    return Err("invalid sink conductance");
                }
                g[i][i] = sink[i];
                grounded[0] = true;
            }
            for (j, b) in nodes[..i].iter().enumerate() {
                match a.tier.abs_diff(b.tier) {
                    0 => {
                        let mm = (a.x_um - b.x_um).hypot(a.y_um - b.y_um) * 1e-3;
                        connect(&mut g, i, j, 1.0 / (c.lateral_k_per_w_mm * mm))?;
                    }
                    1 => {
                        let area = overlap(a, b);
                        if area > 0.0 {
                            connect(&mut g, i, j, area / c.oxide_k_mm2_per_w)?;
                            grounded[usize::from(a.tier.max(b.tier))] = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut endpoints = Vec::with_capacity(topology.links.len());
        for link in &topology.links {
            let (i, j) = (index[&link.src], index[&link.dst]);
            endpoints.push((i, j));
            if link.kind == LinkKind::HybridBond {
                connect(&mut g, i, j, link.bond_conductance_w_per_k())?;
                grounded[usize::from(nodes[i].tier.max(nodes[j].tier))] = true;
            }
        }
        let top = nodes.iter().map(|a| a.tier).max().unwrap();
        if !grounded[..=usize::from(top)].iter().all(|&x| x) {
            return Err("unanchored tier or missing vertical heat path");
        }
        let factor = Cholesky::new(g.clone())?;
        Ok(Self {
            g,
            sink,
            factor,
            endpoints,
        })
    }

    /// Symmetric matrix in input order.
    pub fn matrix(&self) -> &[Vec<f64>] {
        &self.g
    }

    /// Boundary conductances in W/K, zero above tier zero.
    pub fn sink_w_per_k(&self) -> &[f64] {
        &self.sink
    }

    /// Solve G ΔT = P for temperature rises in kelvin.
    pub fn rises(&self, power_w: &[f64]) -> Result<Vec<f64>, &'static str> {
        self.factor.solve(power_w)
    }
}

#[derive(Debug)]
pub(super) struct Cholesky(Vec<Vec<f64>>);

impl Cholesky {
    pub(super) fn new(mut a: Vec<Vec<f64>>) -> Result<Self, &'static str> {
        for i in 0..a.len() {
            for j in 0..=i {
                let mut v = a[i][j];
                for k in 0..j {
                    v -= a[i][k] * a[j][k];
                }
                a[i][j] = if i == j {
                    if !positive(v) {
                        return Err("thermal matrix is singular or not positive definite");
                    }
                    v.sqrt()
                } else {
                    v / a[j][j]
                };
            }
        }
        Ok(Self(a))
    }

    pub(super) fn solve(&self, rhs: &[f64]) -> Result<Vec<f64>, &'static str> {
        let a = &self.0;
        if rhs.len() != a.len() {
            return Err("thermal vector length mismatch");
        }
        let mut x = rhs.to_vec();
        for (i, row) in a.iter().enumerate() {
            for j in 0..i {
                x[i] -= row[j] * x[j];
            }
            x[i] /= row[i];
        }
        for i in (0..a.len()).rev() {
            for j in i + 1..a.len() {
                x[i] -= a[j][i] * x[j];
            }
            x[i] /= a[i][i];
        }
        if !x.iter().all(|v| v.is_finite()) {
            return Err("non-finite thermal result");
        }
        Ok(x)
    }
}
