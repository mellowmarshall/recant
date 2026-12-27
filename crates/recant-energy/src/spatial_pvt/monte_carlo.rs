use super::{
    PvtConfig, PvtCornerResult, PvtError, PvtPoint, PvtSignoffVerdict, Variation, model::Link,
};
use crate::spatial_yield::sobol;

#[doc = "Independent variation coordinates in Sobol column order."]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Driver {
    #[doc = "Device and interconnect process."]
    Process,
    #[doc = "Supply."]
    Voltage,
    #[doc = "Junction temperature."]
    Temperature,
    #[doc = "Residual electrical RC variation."]
    InterconnectRc,
}

impl Driver {
    #[doc = "First driver wins a nonzero sensitivity tie."]
    pub const ALL: [Self; 4] = [
        Self::Process,
        Self::Voltage,
        Self::Temperature,
        Self::InterconnectRc,
    ];

    #[doc = "Machine-readable driver key."]
    pub fn key(self) -> &'static str {
        match self {
            Self::Process => "process",
            Self::Voltage => "voltage",
            Self::Temperature => "temperature",
            Self::InterconnectRc => "interconnect_rc",
        }
    }
}

impl Variation {
    pub(super) fn widths(self) -> [f64; 4] {
        [
            self.process_sigma,
            self.vdd_sigma,
            self.temp_sigma,
            self.rc_sigma,
        ]
    }

    #[doc = "Require the entire uniform box to fit. No rejection sampling or clipping."]
    pub(super) fn validate(self, p: PvtPoint) -> Result<(), PvtError> {
        let centers = [p.process_z(), p.vdd_scale, p.temp_k, 1.0];
        let limits = [(-3.0, 3.0), (0.8, 1.2), (4.0, 420.0), (0.75, 1.25)];
        for (i, sigma) in self.widths().into_iter().enumerate() {
            let radius = 3.0_f64.sqrt() * sigma;
            let (lo, hi) = limits[i];
            if !sigma.is_finite()
                || sigma < 0.0
                || centers[i] - radius < lo
                || centers[i] + radius > hi
            {
                return Err(PvtError::Invalid(Driver::ALL[i].key()));
            }
        }
        Ok(())
    }
}

#[doc = "Population statistics. Quantiles interpolate at (N-1)p. Three-sigma limits are untruncated."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Statistics {
    #[doc = "Minimum observed value."]
    pub min: f64,
    #[doc = "Arithmetic mean."]
    pub mean: f64,
    #[doc = "Population standard deviation."]
    pub std_dev: f64,
    #[doc = "Median."]
    pub p50: f64,
    #[doc = "95th percentile."]
    pub p95: f64,
    #[doc = "99th percentile."]
    pub p99: f64,
    #[doc = "Maximum observed value."]
    pub max: f64,
    #[doc = "Mean minus three standard deviations."]
    pub lower_3sigma: f64,
    #[doc = "Mean plus three standard deviations."]
    pub upper_3sigma: f64,
}

impl Statistics {
    fn new(mut values: Vec<f64>) -> Self {
        values.sort_unstable_by(f64::total_cmp);
        let n = values.len();
        let min = values[0];
        let max = values[n - 1];
        let span = max - min;
        let (mean, std_dev) = if span == 0.0 {
            (min, 0.0)
        } else {
            let scaled = || values.iter().map(|x| (x - min) / span);
            let avg = scaled().sum::<f64>() / n as f64;
            let variance = scaled().map(|x| (x - avg).powi(2)).sum::<f64>() / n as f64;
            (min + span * avg, span * variance.sqrt())
        };
        let quantile = |p: f64| {
            let rank = (n - 1) as f64 * p;
            let a = values[rank.floor() as usize];
            a + (values[rank.ceil() as usize] - a) * rank.fract()
        };
        Self {
            min,
            mean,
            std_dev,
            p50: quantile(0.50),
            p95: quantile(0.95),
            p99: quantile(0.99),
            max,
            lower_3sigma: mean - 3.0 * std_dev,
            upper_3sigma: mean + 3.0 * std_dev,
        }
    }
}

#[doc = "Yield and exact empirical statistics over all draws, including failed draws."]
#[derive(Clone, Debug, PartialEq)]
pub struct PvtMonteCarloSummary {
    #[doc = "Draws within all four hard limits."]
    pub passed: usize,
    #[doc = "Total evaluated draws."]
    pub total: usize,
    #[doc = "Fraction passing, including warnings."]
    pub yield_rate: f64,
    #[doc = "Net bit energy distribution."]
    pub energy_fj_per_bit: Statistics,
    #[doc = "Word delay distribution."]
    pub delay_ps: Statistics,
    #[doc = "Leakage distribution."]
    pub leakage_mw: Statistics,
    #[doc = "Recovery distribution."]
    pub eta_recovery: Statistics,
    #[doc = "Absolute Spearman correlations with peak limit utilization in Driver::ALL order."]
    pub sensitivity: [f64; 4],
    #[doc = "Strongest rank correlation, absent if every correlation is zero."]
    pub dominant: Option<Driver>,
    #[doc = "Fail below the yield floor, warn for any other yield below one."]
    pub verdict: PvtSignoffVerdict,
}

#[doc = "Twice the centered midrank. Equal observations share one exact integer score."]
fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<_> = (0..values.len()).collect();
    order.sort_unstable_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut result = vec![0.0; values.len()];
    let mut start = 0;
    while start < order.len() {
        let mut end = start + 1;
        while end < order.len() && values[order[end]] == values[order[start]] {
            end += 1;
        }
        for &index in &order[start..end] {
            result[index] = (start + end) as f64 - order.len() as f64;
        }
        start = end;
    }
    result
}

fn sensitivity(inputs: &[f64], response: &[f64]) -> f64 {
    let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for (x, &y) in ranks(inputs).into_iter().zip(response) {
        xy += x * y;
        xx += x * x;
        yy += y * y;
    }
    if xx == 0.0 || yy == 0.0 {
        0.0
    } else {
        (xy.abs() / (xx * yy).sqrt()).min(1.0)
    }
}

pub(super) fn dominant(indices: [f64; 4]) -> Option<Driver> {
    let mut best = None;
    let mut peak = 0.0;
    for (driver, index) in Driver::ALL.into_iter().zip(indices) {
        if index > peak {
            best = Some(driver);
            peak = index;
        }
    }
    best
}

pub(super) fn verdict(rate: f64, minimum: f64) -> PvtSignoffVerdict {
    if rate < minimum {
        PvtSignoffVerdict::Fail
    } else if rate < 1.0 {
        PvtSignoffVerdict::Warn
    } else {
        PvtSignoffVerdict::Pass
    }
}

#[doc = "Use the first four shifted spatial Sobol A coordinates as independent uniforms.
Each half-width is sqrt(3) times its configured standard deviation."]
pub fn run_monte_carlo(config: &PvtConfig) -> Result<PvtMonteCarloSummary, PvtError> {
    config.validate()?;
    let link = Link::new(config)?;
    let total = config.samples;
    let mut draws = Vec::with_capacity(total);
    let mut axes = [(); 4].map(|_| Vec::with_capacity(total));
    let mut stress = Vec::with_capacity(total);
    let widths = config.variation.widths();
    let p = config.nominal;
    let mut passed = 0;
    for (a, _) in sobol::pairs().take(total) {
        let coords = std::array::from_fn(|i| {
            let x = (2.0 * a[i] - 1.0) * (3.0_f64.sqrt() * widths[i]);
            axes[i].push(x);
            x
        });
        let [process, voltage, temperature, rc] = coords;
        let point = PvtPoint {
            vdd_scale: p.vdd_scale + voltage,
            temp_k: p.temp_k + temperature,
            ..p
        };
        let draw = link.evaluate(point, p.process_z() + process, 1.0 + rc);
        passed += usize::from(draw.verdict != PvtSignoffVerdict::Fail);
        stress.push(draw.stress(config.margins));
        draws.push(draw);
    }
    let response = ranks(&stress);
    let sensitivity = axes.map(|axis| sensitivity(&axis, &response));
    let stats = |f: fn(&PvtCornerResult) -> f64| Statistics::new(draws.iter().map(f).collect());
    let yield_rate = passed as f64 / total as f64;
    Ok(PvtMonteCarloSummary {
        passed,
        total,
        yield_rate,
        energy_fj_per_bit: stats(|r| r.energy_fj_per_bit),
        delay_ps: stats(|r| r.delay_ps),
        leakage_mw: stats(|r| r.leakage_mw),
        eta_recovery: stats(|r| r.eta_recovery),
        sensitivity,
        dominant: dominant(sensitivity),
        verdict: verdict(yield_rate, config.margins.min_yield),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial_pvt::canonical_suite;

    #[test]
    fn equal_thermal_margins_share_midranks_across_process_and_supply() {
        for scenario in canonical_suite().unwrap().values() {
            let margins: Vec<_> = scenario
                .grid
                .corners
                .iter()
                .map(|r| r.thermal_margin_k)
                .collect();
            let scores = ranks(&margins);
            assert_eq!(scores, [18.0, 0.0, -18.0].repeat(9));
            assert_eq!(sensitivity(&margins, &scores), 1.0);
        }
    }
}
