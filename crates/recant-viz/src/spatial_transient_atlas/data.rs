use super::AtlasError;
use crate::panel::{invalid, label, limit};
use recant_energy::spatial_thermal_yield::{YieldConfig, YieldReport, spatial_thermal_yield_suite};
use recant_sim::spatial_cosim::links::Signal;
use recant_sim::spatial_cosim::solver::RunawayCause;
use recant_sim::spatial_cosim::{self, LinkKind, SpatialSimTopology};
use recant_sim::spatial_transient::{
    TransientConfig, TransientResult, TransientStep, TransientVerdict, benchmarks, solve_with,
};

/// A benchmark in solver order. Only converged right endpoints enter the plots.
#[derive(Clone, Debug)]
pub struct Scenario {
    /// Display label, independent of output paths.
    pub name: String,
    /// Physical island and channel identities and labels.
    pub topology: SpatialSimTopology,
    /// Accepted backward Euler samples.
    pub steps: Vec<TransientStep>,
    /// Signoff, energy integrals and extrema including initial conditions.
    pub result: TransientResult,
    /// Hottest junction at constant unit load, absent without an equilibrium.
    pub steady_peak_c: Option<f64>,
    pub(super) config: TransientConfig,
}

/// Integrated trajectories and the independent reference-fabric yield suite.
pub struct Atlas {
    /// Canonical transient runs in benchmark order.
    pub scenarios: Vec<Scenario>,
    pub(super) signoff: Vec<YieldReport>,
}

impl Atlas {
    /// Run all four transients and the supplied paired Sobol sampling plan.
    pub fn capture(config: YieldConfig) -> Result<Self, AtlasError> {
        let scenarios = capture_scenarios()?;
        let signoff =
            spatial_thermal_yield_suite(config).map_err(|e| invalid("thermal yield", e))?;
        Ok(Self { scenarios, signoff })
    }
}

/// Collect the live trajectories and solve each matching steady-state topology.
pub fn capture_scenarios() -> Result<Vec<Scenario>, AtlasError> {
    benchmarks::canonical()
        .into_iter()
        .map(|(name, topology, config)| {
            let mut steps = Vec::with_capacity(config.steps);
            let result = solve_with(&topology, &config, |s| steps.push(s.clone()))
                .map_err(|e| invalid("transient", e))?;
            let steady_peak_c = spatial_cosim::solve(&topology)
                .map_err(|e| invalid("steady", e))?
                .point
                .and_then(|p| p.islands.iter().map(|a| a.junction_c).reduce(f64::max));
            let scenario = Scenario {
                name: name.into(),
                topology,
                config,
                steps,
                result,
                steady_peak_c,
            };
            scenario.validate()?;
            Ok(scenario)
        })
        .collect()
}

pub(super) fn margin(signal: Signal) -> f64 {
    match signal {
        Signal::Synchronous { margin_deg, .. } => margin_deg,
        Signal::Serial { margin_db, .. } | Signal::Optical { margin_db, .. } => margin_db,
    }
}

pub(super) fn phase(kind: LinkKind) -> bool {
    matches!(kind, LinkKind::SyncWire | LinkKind::HybridBond)
}

fn finite(values: &[f64], field: &'static str) -> Result<(), AtlasError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(invalid(field, "expected finite values"))
    }
}

impl Scenario {
    pub(super) fn peak(&self) -> f64 {
        self.result
            .islands
            .iter()
            .map(|a| a.t_max_c)
            .fold(f64::NEG_INFINITY, f64::max)
    }

    pub(super) fn ripple(&self) -> Option<f64> {
        self.result
            .islands
            .iter()
            .filter_map(|a| a.delta_t_c)
            .reduce(f64::max)
    }

    pub(super) fn verdict(&self) -> &'static str {
        match self.result.verdict {
            TransientVerdict::Pass => "Pass",
            TransientVerdict::ThermalCapViolation => "Junction limit",
            TransientVerdict::ClockQViolation => "Clock Q",
            TransientVerdict::LinkMarginViolation => "Channel margin",
            TransientVerdict::ThermalRunaway { .. } => match self.result.runaway_cause {
                Some(RunawayCause::Cutoff) => "Runaway · cutoff",
                Some(RunawayCause::Divergence) => "Runaway · divergence",
                _ => "Runaway · iteration limit",
            },
        }
    }

    pub(super) fn validate(&self) -> Result<(), AtlasError> {
        label(&self.name, "scenario")?;
        let t = &self.topology;
        let r = &self.result;
        if self.steps.is_empty() || t.islands.is_empty() {
            return Err(AtlasError::EmptySeries("trajectory"));
        }
        limit(t.islands.len(), 4)?;
        limit(t.links.len(), 5)?;
        if r.completed_steps != self.steps.len()
            || self.steps.len() > self.config.steps
            || r.islands.len() != t.islands.len()
            || r.links.len() != t.links.len()
        {
            return Err(invalid(
                "trajectory",
                "inconsistent sample or topology counts",
            ));
        }
        self.config
            .validate(t)
            .map_err(|e| invalid("topology", e))?;
        for (node, a) in t.islands.iter().zip(&r.islands) {
            label(&node.name, "island")?;
            finite(
                &[
                    a.t_min_c,
                    a.t_max_c,
                    a.t_final_c,
                    a.delta_t_c.unwrap_or(0.0),
                ],
                "junction",
            )?;
            if a.id != node.id
                || !(a.t_min_c..=a.t_max_c).contains(&a.t_final_c)
                || a.delta_t_c.is_some_and(|d| d < 0.0)
            {
                return Err(invalid("junction", "inconsistent island envelope"));
            }
        }
        for (link, bounds) in t.links.iter().zip(&r.links) {
            label(&link.name, "link")?;
            if link.id != bounds.id {
                return Err(invalid("channel", "unexpected link id"));
            }
        }
        let energy = r.energy;
        finite(
            &[
                self.steady_peak_c.unwrap_or(0.0),
                r.max_step_error_j,
                energy.error_j(),
                energy.energy_in_j,
                energy.energy_dissipated_sink_j,
                energy.energy_stored_delta_j,
            ],
            "summary",
        )?;
        let mut previous = 0.0;
        for (i, step) in self.steps.iter().enumerate() {
            let ms = step.time_s * 1000.0;
            if !ms.is_finite() || ms <= previous || step.time_s != (i + 1) as f64 * self.config.dt_s
            {
                return Err(invalid("time", format!("invalid endpoint {i}")));
            }
            previous = ms;
            if step.islands.len() != t.islands.len() || step.links.len() != t.links.len() {
                return Err(invalid("endpoint", "island or channel count changed"));
            }
            finite(&[step.energy.error_j()], "energy residual")?;
            for (a, bounds) in step.islands.iter().zip(&r.islands) {
                finite(&[a.junction_c, a.power_w(), a.q], "island")?;
                if a.id != bounds.id || !(bounds.t_min_c..=bounds.t_max_c).contains(&a.junction_c) {
                    return Err(invalid("island", "endpoint outside its island envelope"));
                }
            }
            for (sample, link) in step.links.iter().zip(&t.links) {
                if let Some(signal) = sample.signal {
                    finite(&[margin(signal)], "channel margin")?;
                    if phase(link.kind) != matches!(signal, Signal::Synchronous { .. }) {
                        return Err(invalid("channel", "inconsistent margin units"));
                    }
                }
            }
        }
        let cutoff = r.runaway_cause == Some(RunawayCause::Cutoff);
        let expected = if cutoff {
            previous
        } else {
            (r.completed_steps + 1) as f64 * self.config.dt_s * 1000.0
        };
        if r.t_runaway_ms()
            .is_some_and(|ms| !ms.is_finite() || ms != expected)
            || r.t_runaway_ms().is_some() != r.runaway_cause.is_some()
            || (r.runaway_cause.is_none() && r.completed_steps != self.config.steps)
        {
            return Err(invalid("onset", "inconsistent stop time"));
        }
        Ok(())
    }
}
