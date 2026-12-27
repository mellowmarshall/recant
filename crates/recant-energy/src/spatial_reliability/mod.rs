//! Edition 2028 spatial reliability and temperature sweeps. All model
//! parameters, extrapolations and signoff rates are [I] UNCALIBRATED.

/// Arrhenius exposure and device and interconnect lifetime laws.
pub mod aging;
/// Isothermal energy and frequency projections.
pub mod cryo;
mod history;
mod report;

use crate::spatial_thermal_yield::{Outcome, evaluate, sobol, space::Space};
use crate::spatial_yield::sobol::MAX_SAMPLES;
use aging::Mission;
use cryo::{REGIMES_K, Regime, regime};
pub use history::{Device, Interconnect, Projection};
use recant_sim::spatial_cosim::SpatialSimTopology;
use recant_sim::spatial_transient::{TransientConfig, TransientVerdict, benchmarks};
pub use report::{render_json, render_markdown};

/// Exact SI k_B = 1.380649e-23 J/K and q = 1.602176634e-19 C.
/// Their ratio gives k_B in eV/K and thermal voltage per kelvin in V/K.
const K_EV: f64 = 1.380_649e-23 / 1.602_176_634e-19;
/// [I] UNCALIBRATED nominal threshold voltage at fixed bias.
const VTH_V: f64 = 0.22;
/// [I] UNCALIBRATED subthreshold ideality factor.
const N_ID: f64 = 1.4;

fn positive(value: f64, name: &str) -> Result<f64, String> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(format!("{name} must be finite and positive"))
    }
}

/// [I] UNCALIBRATED paired signoff on one workload.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    /// Simulator benchmark name.
    pub name: String,
    /// Nominal transient including any accepted prefix before runaway.
    pub nominal: Projection,
    /// Number of correlated Sobol A draws.
    pub samples: usize,
    /// Draws meeting steady and transient limits at beginning of life.
    pub bol_pass: usize,
    /// Initial passes that still meet steady and transient limits after aging.
    pub aged_pass: usize,
    /// Aged passes with every MTTF at least as long as the mission.
    pub eol_pass: usize,
}

impl Scenario {
    /// Beginning-of-life yield in percent of all draws.
    pub fn bol_pct(&self) -> f64 {
        100.0 * self.bol_pass as f64 / self.samples as f64
    }

    /// End-of-life yield in percent of all draws.
    pub fn eol_pct(&self) -> f64 {
        100.0 * self.eol_pass as f64 / self.samples as f64
    }
}

/// [I] UNCALIBRATED canonical trajectories, paired yields and ambient sweep.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Common mission assumptions.
    pub mission: Mission,
    /// Canonical scenarios in simulator order.
    pub scenarios: Vec<Scenario>,
    /// Isothermal data path in increasing ambient order.
    pub regimes: Vec<Regime>,
}

/// [I] UNCALIBRATED cumulative survival. Keep every initial failure in the
/// denominator. For each initial steady pass, replay the actual schedule from
/// the draw's ambient. Reuse that same draw for the aged steady and transient
/// solves. This retains the clock/process and optical/ambient correlations.
fn scenario(
    name: &str,
    base: &SpatialSimTopology,
    cfg: &TransientConfig,
    mission: Mission,
    samples: usize,
) -> Result<Scenario, String> {
    let mut result = Scenario {
        name: name.into(),
        nominal: history::project(base, cfg, mission)?,
        samples,
        bol_pass: 0,
        aged_pass: 0,
        eol_pass: 0,
    };
    let mut initial = cfg.clone();
    for (a, _) in sobol::pairs().take(samples) {
        let corner = Space::default().draw(a)?;
        if evaluate(base, corner)?.outcome != Outcome::Pass {
            continue;
        }
        initial.t0_c.fill(corner.t_amb_c);
        let run = history::project(&corner.perturb(base)?, &initial, mission)?;
        if run.bol != TransientVerdict::Pass {
            continue;
        }
        result.bol_pass += 1;
        if run.eol != Some(TransientVerdict::Pass)
            || evaluate(&run.aged_topology(base), corner)?.outcome != Outcome::Pass
        {
            continue;
        }
        result.aged_pass += 1;
        if run
            .links
            .iter()
            .all(|l| l.mttf_years >= mission.mission_years)
        {
            result.eol_pass += 1;
        }
    }
    Ok(result)
}

/// Solve the four live scenarios and five temperature regimes. One through
/// 65536 base draws are supported. Each passing draw requires two transients.
pub fn suite(mission: Mission, samples: usize) -> Result<Report, String> {
    mission.validate()?;
    if !(1..=MAX_SAMPLES).contains(&samples) {
        return Err(format!("samples must be in 1..={MAX_SAMPLES}"));
    }
    let mut scenarios = Vec::new();
    for (name, base, cfg) in benchmarks::canonical() {
        scenarios.push(scenario(name, &base, &cfg, mission, samples)?);
    }
    let regimes = REGIMES_K
        .into_iter()
        .map(regime)
        .collect::<Result<_, _>>()?;
    Ok(Report {
        mission,
        scenarios,
        regimes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_aging_alone_can_exhaust_a_live_clock_margin() {
        let (mut base, cfg) = benchmarks::planar_2lal_step();
        let a = sobol::pairs().next().unwrap().0;
        let trial = Space::default().draw(a).unwrap().perturb(&base).unwrap();
        let point = recant_sim::spatial_cosim::solve(&trial)
            .unwrap()
            .point
            .unwrap();
        base.config.min_q = point.islands[0].q * 0.999;
        let m = Mission::default();
        let stressed = scenario("planar", &base, &cfg, m, 1).unwrap();
        assert_eq!((stressed.bol_pass, stressed.aged_pass), (1, 0));
        let idle = Mission { duty: 0.0, ..m };
        let control = scenario("planar", &base, &cfg, idle, 1).unwrap();
        assert_eq!((control.bol_pass, control.aged_pass), (1, 1));
    }
}
