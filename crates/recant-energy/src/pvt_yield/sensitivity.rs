use super::{PvtCorner, PvtModel, PvtSpace, Workload, sobol};
use crate::dvfs::STAGE2_ANCHOR_FREQ_HZ;
use crate::system_envelope::SystemArchKind;

/// Sampling plan for one workload or a complete suite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldConfig {
    /// Number of base draws, in 1..=65536. Each requires seven evaluations.
    pub samples: usize,
    /// Nominal reversible clock in hertz.
    pub nominal_hz: f64,
    /// Required fractional savings in [0, 1]. Zero requires a strict win.
    pub target_margin: f64,
    /// Independent uniform intervals for the five physical coordinates.
    pub space: PvtSpace,
}

impl Default for YieldConfig {
    fn default() -> Self {
        Self {
            samples: 8192,
            nominal_hz: STAGE2_ANCHOR_FREQ_HZ,
            target_margin: 0.0,
            space: PvtSpace::default(),
        }
    }
}

/// Variance fractions. Finite-sample estimates are left unclipped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sensitivity {
    /// First-order Saltelli index.
    pub s_i: f64,
    /// Total-order Jansen index including interactions.
    pub s_ti: f64,
}

/// Exact sorted sample summary, linearly interpolated at (n - 1) p.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantiles {
    /// Lowest sample.
    pub min: f64,
    /// Fifth percentile.
    pub p05: f64,
    /// Median.
    pub p50: f64,
    /// Ninety-fifth percentile.
    pub p95: f64,
    /// Highest sample.
    pub max: f64,
}

/// Replayable maximum. Ties retain the earliest point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Witness {
    /// Cost in the corresponding objective's units.
    pub value: f64,
    /// Physical inputs producing the cost.
    pub corner: PvtCorner,
}

/// Per-objective statistics. Only rows of matrix A enter the empirical rates
/// and quantiles. B and the five hybrids serve only the variance estimates.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectiveYield {
    /// Fraction of draws won outright or by canonical architecture order on a tie.
    pub win_rate: f64,
    /// Fraction strictly below CMOS times (1 - target_margin) on the same draw.
    pub yield_rate: f64,
    /// Distribution across the base sample.
    pub quantiles: Quantiles,
    /// Highest sample cost and its inputs.
    pub worst_sample: Witness,
    /// Exact worst of the 32 box vertices, independent of sampling.
    pub worst_vertex: Witness,
    /// Sensitivities in the order of [`super::FACTORS`].
    pub sensitivity: [Sensitivity; 5],
}

/// Costs per logical operation, evaluated independently.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchitectureYield {
    /// System under evaluation.
    pub arch: SystemArchKind,
    /// Energy in picojoules per operation.
    pub energy_pj_per_op: ObjectiveYield,
    /// Energy-delay product in joule-seconds per operation.
    pub edp: ObjectiveYield,
}

/// One reproducible workload comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct YieldReport {
    /// Workload and physical ledger inputs.
    pub workload: Workload,
    /// Sampling plan.
    pub config: YieldConfig,
    /// Results in canonical architecture order.
    pub architectures: Vec<ArchitectureYield>,
}

struct Row<T> {
    a: T,
    b: T,
    ab: [T; 5],
}

fn row<T: Copy>(
    a: [f64; 5],
    b: [f64; 5],
    evaluate: impl Fn([f64; 5]) -> Result<T, String>,
) -> Result<Row<T>, String> {
    let base = evaluate(a)?;
    let mut r = Row {
        a: base,
        b: evaluate(b)?,
        ab: [base; 5],
    };
    for i in 0..5 {
        let mut mixed = a;
        mixed[i] = b[i];
        r.ab[i] = evaluate(mixed)?;
    }
    Ok(r)
}

/// Center on the pooled A/B mean and divide by their population variance.
/// Work in units of the observed span to avoid squaring dimensional costs.
/// With V = sum of pooled squared deviations / (2N), accumulate
/// (B-mean)(AB_i-A)/(NV) and (AB_i-A)^2/(2NV).
fn indices(rows: &[Row<f64>]) -> Result<[Sensitivity; 5], String> {
    let values = || rows.iter().flat_map(|r| [r.a, r.b]);
    let min = values().fold(f64::INFINITY, f64::min);
    let span = values().fold(f64::NEG_INFINITY, f64::max) - min;
    let mut result = [Sensitivity::default(); 5];
    if span == 0.0 {
        return Ok(result);
    }
    let scale = |v: f64| (v - min) / span;
    let mean = values().map(scale).sum::<f64>() / (2 * rows.len()) as f64;
    let ss = values().map(|v| (scale(v) - mean).powi(2)).sum::<f64>();
    for r in rows {
        let b = scale(r.b) - mean;
        for (s, mixed) in result.iter_mut().zip(&r.ab) {
            let delta = (mixed - r.a) / span;
            s.s_i += b * delta;
            s.s_ti += delta * delta;
        }
    }
    for s in &mut result {
        s.s_i *= 2.0 / ss;
        s.s_ti /= ss;
        if !s.s_i.is_finite() || !s.s_ti.is_finite() {
            return Err("sensitivity overflow".into());
        }
    }
    Ok(result)
}

fn quantiles(values: &mut [f64]) -> Quantiles {
    values.sort_unstable_by(f64::total_cmp);
    let last = values.len() - 1;
    let percentile = |pct: usize| {
        let rank = last * pct;
        let a = values[rank / 100];
        let b = values[rank.div_ceil(100)];
        a + (b - a) * ((rank % 100) as f64 / 100.0)
    };
    Quantiles {
        min: values[0],
        p05: percentile(5),
        p50: percentile(50),
        p95: percentile(95),
        max: values[last],
    }
}

type Scores = [[f64; 5]; 2];

fn scores(model: &PvtModel, corner: PvtCorner) -> Result<Scores, String> {
    let (env, hz) = model.system(corner)?;
    let mut result = [[0.0; 5]; 2];
    for (i, arch) in SystemArchKind::ALL.into_iter().enumerate() {
        let p = env.evaluate(arch, hz)?;
        result[0][i] = p.energy_per_op_j * 1e12;
        result[1][i] = p.edp_per_op_js;
        if !result[0][i].is_finite() {
            return Err("energy conversion overflow".into());
        }
    }
    Ok(result)
}

struct Series {
    rows: Vec<Row<f64>>,
    wins: usize,
    hits: usize,
    worst_sample: Witness,
    worst_vertex: Witness,
}

impl Series {
    fn new(config: YieldConfig) -> Self {
        let initial = Witness {
            value: 0.0,
            corner: config.space.lo,
        };
        Self {
            rows: Vec::with_capacity(config.samples),
            wins: 0,
            hits: 0,
            worst_sample: initial,
            worst_vertex: initial,
        }
    }

    fn summarize(&self) -> Result<ObjectiveYield, String> {
        let mut values: Vec<_> = self.rows.iter().map(|r| r.a).collect();
        Ok(ObjectiveYield {
            win_rate: self.wins as f64 / self.rows.len() as f64,
            yield_rate: self.hits as f64 / self.rows.len() as f64,
            quantiles: quantiles(&mut values),
            worst_sample: self.worst_sample,
            worst_vertex: self.worst_vertex,
            sensitivity: indices(&self.rows)?,
        })
    }
}

/// Compare all five architectures at common corners, evaluating the full
/// box vertices even when the Sobol prefix does not reach an endpoint.
pub fn analyze_yield(workload: Workload, config: YieldConfig) -> Result<YieldReport, String> {
    if !(1..=65_536).contains(&config.samples) || !(0.0..=1.0).contains(&config.target_margin) {
        return Err("invalid sample count or target margin".into());
    }
    config.space.validate()?;
    let model = PvtModel::new(workload.system, config.nominal_hz)?;
    let mut series: [[Series; 5]; 2] =
        std::array::from_fn(|_| std::array::from_fn(|_| Series::new(config)));
    for mask in 0..32 {
        let corner = config
            .space
            .map(std::array::from_fn(|i| f64::from((mask >> i) & 1)));
        for (group, costs) in series.iter_mut().zip(scores(&model, corner)?) {
            for (s, value) in group.iter_mut().zip(costs) {
                if value > s.worst_vertex.value {
                    s.worst_vertex = Witness { value, corner };
                }
            }
        }
    }
    for (a, b) in sobol::pairs().take(config.samples) {
        let r = row(a, b, |unit| scores(&model, config.space.map(unit)))?;
        let corner = config.space.map(a);
        for (objective, group) in series.iter_mut().enumerate() {
            let costs = r.a[objective];
            let winner = (0..costs.len())
                .min_by(|&i, &j| costs[i].total_cmp(&costs[j]))
                .unwrap();
            let reference = costs[SystemArchKind::ReferenceRv32Cmos as usize];
            for (arch, s) in group.iter_mut().enumerate() {
                let value = costs[arch];
                s.wins += usize::from(arch == winner);
                s.hits += usize::from(value < reference * (1.0 - config.target_margin));
                if value > s.worst_sample.value {
                    s.worst_sample = Witness { value, corner };
                }
                s.rows.push(Row {
                    a: value,
                    b: r.b[objective][arch],
                    ab: r.ab.each_ref().map(|mixed| mixed[objective][arch]),
                });
            }
        }
    }
    let mut architectures = Vec::with_capacity(5);
    for (i, arch) in SystemArchKind::ALL.into_iter().enumerate() {
        architectures.push(ArchitectureYield {
            arch,
            energy_pj_per_op: series[0][i].summarize()?,
            edp: series[1][i].summarize()?,
        });
    }
    Ok(YieldReport {
        workload,
        config,
        architectures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For independent U[0,1] coordinates, Var(x)=1/12, Var(y²)=4/45
    /// and Var((z-1/2)(w-1/2))=1/144. The centered product contributes
    /// only to total effects. The fifth input is unused.
    #[test]
    fn closed_form_additive_and_interaction_indices() {
        let rows: Vec<_> = sobol::pairs()
            .take(32_768)
            .map(|(a, b)| {
                row(a, b, |[x, y, z, w, _]| {
                    Ok(17.0 + x + 2.0 * y * y + 6.0 * (z - 0.5) * (w - 0.5))
                })
                .unwrap()
            })
            .collect();
        let result = indices(&rows).unwrap();
        let first = [15.0, 64.0, 0.0, 0.0, 0.0];
        let total = [15.0, 64.0, 45.0, 45.0, 0.0];
        for (i, s) in result.iter().enumerate() {
            assert!((s.s_i - first[i] / 124.0).abs() < 0.0005, "{i}: {s:?}");
            assert!((s.s_ti - total[i] / 124.0).abs() < 0.0005, "{i}: {s:?}");
        }
        assert_eq!(result[4], Sensitivity::default());
    }

    #[test]
    fn quantiles_interpolate_even_and_singleton_samples() {
        let q = quantiles(&mut [11.0, 1.0, 3.0, 5.0]);
        assert_eq!(
            q,
            Quantiles {
                min: 1.0,
                p05: 1.3,
                p50: 4.0,
                p95: 10.1,
                max: 11.0
            }
        );
        let q = quantiles(&mut [7.0]);
        assert_eq!([q.min, q.p05, q.p50, q.p95, q.max], [7.0; 5]);
    }
}
