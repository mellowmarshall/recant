#![doc = "[I] UNCALIBRATED spatial fabric comparison for a full traversal.
All strategies share each physical draw. Only A enters yields and quantiles.
Energy and EDP have separate heterogeneous optima. Link share always uses
the energy assignment. Sensitivity indices refer to independent innovations
before the correlated physical transform."]

/// Physical profiles, ledgers and pricing.
pub mod fabric;
mod mix;
/// Physical uncertainty space and correlation laws.
pub mod pvt;
mod report;
/// Paired Sobol net and variance estimators.
pub mod sobol;
/// Multi-island workload schedules.
pub mod workloads;

pub use crate::pvt_yield::PROJECTION;
use fabric::{Fabric, Model, Prices};
pub use mix::{Evaluation, Point};
use pvt::{Corner, Space};
pub use report::{render_json, render_markdown};
use sobol::Sensitivity;
use workloads::Workload;
pub use workloads::canonical_workloads;

/// Canonical tie order. Uniform hardware takes precedence over a tied mix.
pub const STRATEGIES: [&str; 5] = [
    Fabric::SyncWire.key(),
    Fabric::HybridBond.key(),
    Fabric::SerDes.key(),
    Fabric::OpticalWdm.key(),
    "hetero_optimal",
];

/// Sampling and cost assumptions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldConfig {
    /// Number of base points, 16 through 65536.
    pub samples: usize,
    /// Physical input bounds.
    pub space: Space,
    /// Reference prices, common to all corners.
    pub prices: Prices,
}

impl Default for YieldConfig {
    fn default() -> Self {
        Self {
            samples: 8192,
            space: Space::default(),
            prices: Prices::default(),
        }
    }
}

/// Maximum and replayable physical coordinates. Earliest draw wins a tie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Witness {
    /// Energy in pJ or EDP in J·s.
    pub value: f64,
    /// Physical coordinates after correlation.
    pub corner: Corner,
}

/// One objective across the A draws, plus a separate physical stress test.
/// A uniform winner measures savings against the cheapest of the other
/// three uniform fabrics. A strictly winning mix uses the cheapest of all four.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Objective {
    /// Percentage of draws won against the other four strategies.
    pub win_pct: f64,
    /// Percentage of all draws won with savings of at least 10%.
    pub margin_10_pct: f64,
    /// Percentage of all draws won with savings of at least 25%.
    pub margin_25_pct: f64,
    /// Arithmetic mean.
    pub mean: f64,
    /// Fifth percentile, linearly interpolated at (N-1)p.
    pub p05: f64,
    /// Median.
    pub p50: f64,
    /// Ninety-fifth percentile.
    pub p95: f64,
    /// Largest sample.
    pub worst_sample: Witness,
    /// Largest of all 64 physical box vertices, independent of the draw law.
    pub worst_vertex: Witness,
}

/// Statistics for one strategy. Indices follow [pvt::FACTORS].
#[derive(Clone, Debug, PartialEq)]
pub struct FabricYield {
    /// Energy distribution, per batch.
    pub energy_pj: Objective,
    /// Energy-delay product distribution, per batch.
    pub edp_js: Objective,
    /// Mean fraction of energy spent on links.
    pub mean_link_share: f64,
    /// Total energy effects.
    pub energy_indices: [Sensitivity; 6],
    /// Link-energy fraction effects.
    pub link_share_indices: [Sensitivity; 6],
}

/// Complete comparison for one workload.
#[derive(Clone, Debug, PartialEq)]
pub struct YieldReport {
    /// Input schedule.
    pub workload: Workload,
    /// Sampling plan.
    pub config: YieldConfig,
    /// Results in [STRATEGIES] order.
    pub fabrics: [FabricYield; 5],
}

#[derive(Clone, Copy)]
struct Scores {
    energy: [f64; 5],
    edp: [f64; 5],
    share: [f64; 5],
}

fn scores(model: &Model<'_>, corner: Corner) -> Result<Scores, String> {
    let r = model.evaluate(corner)?;
    let [a, b, c, d] = r.uniform;
    let points = [a, b, c, d, r.energy_optimal];
    Ok(Scores {
        energy: points.map(Point::energy_pj),
        edp: [a, b, c, d, r.edp_optimal].map(Point::edp_js),
        share: points.map(Point::link_share),
    })
}

struct Series {
    values: Vec<f64>,
    wins: usize,
    ten: usize,
    quarter: usize,
    sample: Witness,
    vertex: Witness,
}

impl Series {
    fn new(c: YieldConfig) -> Self {
        let empty = Witness {
            value: f64::NEG_INFINITY,
            corner: c.space.lo,
        };
        Self {
            values: Vec::with_capacity(c.samples),
            wins: 0,
            ten: 0,
            quarter: 0,
            sample: empty,
            vertex: empty,
        }
    }

    fn finish(&mut self) -> Objective {
        let n = self.values.len();
        let percent = |count: usize| 100.0 * count as f64 / n as f64;
        self.values.sort_unstable_by(f64::total_cmp);
        let quantile = |p: usize| {
            let rank = (n - 1) * p;
            let a = self.values[rank / 100];
            let b = self.values[rank.div_ceil(100)];
            a + (b - a) * ((rank % 100) as f64 / 100.0)
        };
        Objective {
            win_pct: percent(self.wins),
            margin_10_pct: percent(self.ten),
            margin_25_pct: percent(self.quarter),
            mean: self.values.iter().map(|x| x / n as f64).sum(),
            p05: quantile(5),
            p50: quantile(50),
            p95: quantile(95),
            worst_sample: self.sample,
            worst_vertex: self.vertex,
        }
    }
}

fn record(series: &mut [Series; 5], costs: [f64; 5], corner: Corner) {
    let mut order = [0, 1, 2, 3, 4];
    order.sort_by(|&i, &j| costs[i].total_cmp(&costs[j]));
    let winner = order[0];
    let runner_up = (0..4)
        .filter(|&i| i != winner)
        .map(|i| costs[i])
        .fold(f64::INFINITY, f64::min);
    series[winner].wins += 1;
    series[winner].ten += usize::from(costs[winner] <= 0.90 * runner_up);
    series[winner].quarter += usize::from(costs[winner] <= 0.75 * runner_up);
    for (s, value) in series.iter_mut().zip(costs) {
        s.values.push(value);
        if value > s.sample.value {
            s.sample = Witness { value, corner };
        }
    }
}

/// Compare four homogeneous layouts and the per-corner oracle with no
/// reconfiguration charge. Margins use the runner-up on that same draw.
pub fn analyze_yield(workload: Workload, config: YieldConfig) -> Result<YieldReport, String> {
    sobol::validate(config.samples)?;
    config.space.validate()?;
    let model = Model::new(&workload, config.prices)?;
    let mut energy = std::array::from_fn(|_| Series::new(config));
    let mut edp = std::array::from_fn(|_| Series::new(config));
    for mask in 0..64 {
        let corner = config.space.vertex(mask);
        let r = scores(&model, corner)?;
        for (group, values) in [(&mut energy, r.energy), (&mut edp, r.edp)] {
            for (s, value) in group.iter_mut().zip(values) {
                if value > s.vertex.value {
                    s.vertex = Witness { value, corner };
                }
            }
        }
    }
    let mut rows = Vec::with_capacity(config.samples);
    for (a, b) in sobol::pairs().take(config.samples) {
        let row = sobol::row(a, b, |u| scores(&model, config.space.map(u)))?;
        let corner = config.space.map(a);
        record(&mut energy, row[0].energy, corner);
        record(&mut edp, row[0].edp, corner);
        rows.push(row);
    }
    let mut results = Vec::with_capacity(5);
    let mut responses = Vec::with_capacity(config.samples);
    for i in 0..5 {
        let mut indices = |get: fn(Scores) -> [f64; 5]| {
            responses.clear();
            responses.extend(rows.iter().map(|r| r.map(|s| get(s)[i])));
            sobol::indices(&responses)
        };
        results.push(FabricYield {
            energy_pj: energy[i].finish(),
            edp_js: edp[i].finish(),
            mean_link_share: rows.iter().map(|r| r[0].share[i]).sum::<f64>()
                / config.samples as f64,
            energy_indices: indices(|s| s.energy)?,
            link_share_indices: indices(|s| s.share)?,
        });
    }
    Ok(YieldReport {
        workload,
        config,
        fabrics: results.try_into().unwrap(),
    })
}

/// Run all five spatial decompositions with the same plan.
pub fn spatial_yield_suite(config: YieldConfig) -> Result<Vec<YieldReport>, String> {
    canonical_workloads()?
        .into_iter()
        .map(|w| analyze_yield(w, config))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn savings_thresholds_include_exact_boundary() {
        let mut series = std::array::from_fn(|_| Series::new(YieldConfig::default()));
        for best in [75.0, 90.0, 91.0, 100.0] {
            record(
                &mut series,
                [100.0, 120.0, 200.0, 150.0, best],
                Corner::default(),
            );
        }
        let mix = series[4].finish();
        assert_eq!(
            (mix.win_pct, mix.margin_10_pct, mix.margin_25_pct),
            (75.0, 50.0, 25.0)
        );
        let wire = series[0].finish();
        assert_eq!(
            (wire.win_pct, wire.margin_10_pct, wire.margin_25_pct),
            (25.0, 25.0, 0.0)
        );
    }
}
