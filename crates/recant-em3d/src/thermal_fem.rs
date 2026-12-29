use crate::{ALPHA, Result, band::Band, positive, quad::GAUSS};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[doc = "Quarter-die heat conduction problem with mirror symmetry in the lateral axes."]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Stack {
    #[doc = "Tier count."]
    pub tiers: usize,
    #[doc = "Full die side."]
    pub die_side_mm: f64,
    #[doc = "Silicon thickness per tier."]
    pub si_thick_um: f64,
    #[doc = "Bond thickness per tier."]
    pub beol_bond_thick_um: f64,
    #[doc = "Copper area fraction."]
    pub tsv_area_frac: f64,
    #[doc = "Thermal boundary resistance."]
    pub tbr_m2k_w: f64,
    #[doc = "Circulating power."]
    pub p_circ_per_tier_w: f64,
    #[doc = "Active power."]
    pub p_active_per_tier_w: f64,
    #[doc = "Ambient resonator Q."]
    pub q_tank_ref: f64,
    #[doc = "Leakage at ambient."]
    pub p_leak_ref_per_tier_w: f64,
    #[doc = "Leakage doubling interval."]
    pub t_double_k: f64,
    #[doc = "Central heating relative to the die average."]
    pub hotspot_ratio: f64,
    #[doc = "Bottom cooling coefficient."]
    pub h_sink_w_m2k: f64,
    #[doc = "Sink temperature."]
    pub ambient_c: f64,
    #[doc = "Fraction of device capacitance."]
    pub dev_cap_frac: f64,
    #[doc = "Injection amplitude ratio."]
    pub injection_ratio: f64,
    #[doc = "Add a top sink with 35 percent of the bottom coefficient."]
    pub dual_sided_cooling: bool,
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            tiers: 10,
            die_side_mm: 10.,
            si_thick_um: 30.,
            beol_bond_thick_um: 12.,
            tsv_area_frac: 0.06,
            tbr_m2k_w: 1.5e-8,
            p_circ_per_tier_w: 20.,
            p_active_per_tier_w: 1.5,
            q_tank_ref: 65.,
            p_leak_ref_per_tier_w: 0.14,
            t_double_k: 22.,
            hotspot_ratio: 2.,
            h_sink_w_m2k: 12000.,
            ambient_c: 25.,
            dev_cap_frac: 0.55,
            injection_ratio: 0.08,
            dual_sided_cooling: false,
        }
    }
}

#[doc = "Steady-state thermal response. Temperature differences are relative to the sink."]
#[derive(Serialize, Debug)]
pub struct Temperatures {
    #[doc = "Mean silicon temperatures."]
    pub tier_mean_dt_k: Vec<f64>,
    #[doc = "Peak silicon temperatures."]
    pub tier_peak_dt_k: Vec<f64>,
    #[doc = "Frequency drift per tier."]
    pub tier_detune_ppm: Vec<f64>,
    #[doc = "Hottest silicon."]
    pub max_dt_k: f64,
    #[doc = "Maximum frequency drift."]
    pub max_abs_detune_ppm: f64,
    #[doc = "Frequency span."]
    pub tier_detune_spread_ppm: f64,
    #[doc = "Lock range relative to half the span."]
    pub lock_margin_rel: f64,
    #[doc = "Lock range relative to the largest drift."]
    pub lock_margin_abs: f64,
    #[doc = "Heat generation across all tiers."]
    pub total_power_w: f64,
    #[doc = "Area-normalized bond resistance."]
    pub r_bond_k_mm2_per_w: f64,
    #[doc = "Last temperature update."]
    pub residual_k: f64,
    #[doc = "Nonlinear iterations."]
    pub iterations: usize,
}

pub(crate) fn silicon(temp: f64) -> f64 {
    148. * (300. / (temp + 273.15).max(220.)).powf(1.3)
}

impl Stack {
    fn validate(&self, n: usize) -> Result<()> {
        if !(1..=16).contains(&self.tiers)
            || !(1..=16).contains(&n)
            || ![
                self.die_side_mm,
                self.si_thick_um,
                self.beol_bond_thick_um,
                self.q_tank_ref,
                self.t_double_k,
                self.hotspot_ratio,
                self.h_sink_w_m2k,
            ]
            .into_iter()
            .all(positive)
            || ![
                self.tbr_m2k_w,
                self.p_circ_per_tier_w,
                self.p_active_per_tier_w,
                self.p_leak_ref_per_tier_w,
                self.injection_ratio,
            ]
            .into_iter()
            .all(|v| v.is_finite() && v >= 0.)
            || !(0.0..=0.45).contains(&self.tsv_area_frac)
            || !(0.0..=1.).contains(&self.dev_cap_frac)
            || !(-100.0..171.85).contains(&self.ambient_c)
        {
            return Err("invalid stack");
        }
        Ok(())
    }

    fn bond(&self) -> (f64, f64) {
        let f = self.tsv_area_frac;
        let cu = (1. / 385. + self.tbr_m2k_w / (self.beol_bond_thick_um * 1e-6).max(1e-7)).recip();
        let a = cu + 1.30;
        let b = f * (cu - 1.30);
        (1.30 * (a + b) / (a - b), 1.30 * (1. - f) + cu * f)
    }

    fn tank_q(&self, dt: f64) -> f64 {
        self.q_tank_ref / (1. + ALPHA * dt).max(0.5)
    }

    fn power(&self, dt: f64) -> f64 {
        let q = self.tank_q(dt);
        self.p_circ_per_tier_w * (1. - (-TAU / q.max(1.)).exp())
            + self.p_active_per_tier_w
            + self.p_leak_ref_per_tier_w * (dt / self.t_double_k).exp2()
    }
}

struct Sample {
    shape: [f64; 8],
    xy: [[f64; 8]; 8],
    z: [[f64; 8]; 8],
    u: f64,
    v: f64,
}

fn weights(t: f64) -> [f64; 2] {
    [1. - t, t]
}

fn sample(u: f64, v: f64, w: f64) -> Sample {
    let mut q = Sample {
        shape: [0.; 8],
        xy: [[0.; 8]; 8],
        z: [[0.; 8]; 8],
        u,
        v,
    };
    let grad = |i: usize| {
        let (x, y, z) = (i & 1, i >> 1 & 1, i >> 2);
        let sign = [-1., 1.];
        let (a, b, c) = (weights(u)[x], weights(v)[y], weights(w)[z]);
        (
            a * b * c,
            [sign[x] * b * c, sign[y] * a * c, sign[z] * a * b],
        )
    };
    for i in 0..8 {
        let (shape, a) = grad(i);
        q.shape[i] = shape;
        for j in 0..8 {
            let (_, b) = grad(j);
            q.xy[i][j] = (a[0] * b[0] + a[1] * b[1]) / 8.;
            q.z[i][j] = a[2] * b[2] / 8.;
        }
    }
    q
}

struct Cell {
    nodes: [usize; 8],
    layer: usize,
    heat: [f64; 8],
    multiplicity: f64,
}

impl Cell {
    fn at(&self, q: &Sample, dt: &[f64]) -> f64 {
        self.nodes
            .iter()
            .zip(q.shape)
            .map(|(&i, w)| w * dt[i])
            .sum()
    }
}

fn cells(d: &Stack, n: usize, plane: usize, samples: &[Sample]) -> Vec<Cell> {
    let mut cells = Vec::new();
    let base = ((1. - 0.45f64.powi(2) * d.hotspot_ratio) / (1. - 0.45f64.powi(2))).max(0.15);
    let mut norm = 0.;
    for y in 0..n {
        for x in 0..=y {
            let multiplicity = if x == y { 1. } else { 2. };
            let heat = std::array::from_fn(|k| {
                let hot = x as f64 + samples[k].u <= 0.45 * n as f64
                    && y as f64 + samples[k].v <= 0.45 * n as f64;
                if hot { d.hotspot_ratio } else { base }
            });
            norm += heat.iter().sum::<f64>() * multiplicity;
            for layer in 0..=2 * d.tiers {
                let nodes = std::array::from_fn(|k| {
                    let (i, j) = (x + (k & 1), y + (k >> 1 & 1));
                    let row = i.max(j);
                    (layer + (k >> 2)) * plane + row * (row + 1) / 2 + i.min(j)
                });
                cells.push(Cell {
                    nodes,
                    layer,
                    heat,
                    multiplicity,
                });
            }
        }
    }
    for c in &mut cells {
        for v in &mut c.heat {
            *v *= c.multiplicity / (4. * norm);
        }
    }
    cells
}

fn robin(matrix: &mut Band, nodes: &[usize], scale: f64) {
    for (i, &a) in nodes.iter().enumerate() {
        for (j, &b) in nodes.iter().enumerate() {
            let m = 4 >> ((i ^ j).count_ones());
            matrix.add(a, b, scale * m as f64 / 36.);
        }
    }
}

#[doc = "Solve the nonlinear anisotropic trilinear hexahedron FEM on an n by n quarter die."]
pub fn solve_stack(d: &Stack, n: usize) -> Result<Temperatures> {
    d.validate(n)?;
    let plane = (n + 1) * (n + 2) / 2;
    let count = plane * (2 * d.tiers + 2);
    let mut samples = Vec::new();
    for u in GAUSS {
        for v in GAUSS {
            for w in GAUSS {
                samples.push(sample(u, v, w));
            }
        }
    }
    let cells = cells(d, n, plane, &samples);
    let area = (d.die_side_mm * 0.5e-3 / n as f64).powi(2);
    let bond = d.bond();
    let mut dt = vec![5.; count];
    for iteration in 1..=80 {
        let mut matrix = Band::new(count, plane + n + 3)?;
        let mut rhs = vec![0.; count];
        for c in &cells {
            let si = c.layer % 2 == 1;
            let t = if c.layer == 0 {
                150e-6
            } else if si {
                d.si_thick_um * 1e-6
            } else {
                d.beol_bond_thick_um * 1e-6
            };
            let bc = area * d.h_sink_w_m2k * c.multiplicity;
            if c.layer == 0 {
                robin(&mut matrix, &c.nodes[..4], bc);
            }
            if c.layer == 2 * d.tiers && d.dual_sided_cooling {
                robin(&mut matrix, &c.nodes[4..], bc * 0.35);
            }
            for (q, &heat) in samples.iter().zip(&c.heat) {
                let (xy, z) = if si {
                    let local = c.at(q, &dt);
                    let k = silicon(d.ambient_c + local);
                    let p = d.power(local) * heat;
                    for (&i, w) in c.nodes.iter().zip(q.shape) {
                        rhs[i] += p * w;
                    }
                    (k, k)
                } else if c.layer == 0 {
                    (385., 385.)
                } else {
                    bond
                };
                let xy = xy * t * c.multiplicity;
                let z = z * area / t * c.multiplicity;
                for (i, &a) in c.nodes.iter().enumerate() {
                    for (j, &b) in c.nodes.iter().enumerate() {
                        matrix.add(a, b, xy * q.xy[i][j] + z * q.z[i][j]);
                    }
                }
            }
        }
        matrix.factor()?;
        matrix.solve(&mut rhs)?;
        if rhs.iter().any(|&x| x + d.ambient_c >= 176.85) {
            return Err("thermal runaway");
        }
        let residual = rhs
            .iter()
            .zip(&dt)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f64::max);
        if iteration > 3 && residual > 0.5 {
            for (a, b) in rhs.iter_mut().zip(&dt) {
                *a = 0.75 * *a + 0.25 * b;
            }
        }
        dt = rhs;
        if residual < 1e-4 {
            let mut mean = vec![0.; d.tiers];
            let mut peak = vec![0f64; d.tiers];
            let mut total = 0.;
            for c in cells.iter().filter(|c| c.layer % 2 == 1) {
                let i = c.layer / 2;
                for &j in &c.nodes {
                    peak[i] = peak[i].max(dt[j]);
                }
                for (q, h) in samples.iter().zip(c.heat) {
                    let local = c.at(q, &dt);
                    mean[i] += local * c.multiplicity / (8 * n * n) as f64;
                    total += 4. * d.power(local) * h;
                }
            }
            let mut qmin = f64::INFINITY;
            let alpha = 16.5 + 2.6 + 15. + 205. * d.dev_cap_frac;
            let drift: Vec<_> = mean
                .iter()
                .map(|&temp| {
                    let q = d.tank_q(temp);
                    qmin = qmin.min(q);
                    -0.5 * alpha * temp + 125000. * (d.q_tank_ref.powi(-2) - q.powi(-2))
                })
                .collect();
            let lo = drift.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = drift.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let max = lo.abs().max(hi.abs());
            let lock = 0.5e6 * d.injection_ratio / qmin.max(1.);
            if ![max, lock, total, hi, lo].into_iter().all(f64::is_finite) {
                return Err("invalid thermal response");
            }
            return Ok(Temperatures {
                max_dt_k: peak.iter().copied().fold(0., f64::max),
                tier_peak_dt_k: peak,
                tier_mean_dt_k: mean,
                tier_detune_ppm: drift,
                max_abs_detune_ppm: max,
                tier_detune_spread_ppm: hi - lo,
                lock_margin_abs: lock / max.max(1e-6),
                lock_margin_rel: lock / (0.5 * (hi - lo)).max(1e-6),
                total_power_w: total,
                r_bond_k_mm2_per_w: d.beol_bond_thick_um / bond.1,
                residual_k: residual,
                iterations: iteration,
            });
        }
    }
    Err("thermal iteration did not converge")
}
