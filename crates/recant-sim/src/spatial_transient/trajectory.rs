use super::TransientConfig;
use crate::spatial_cosim::SpatialSimTopology;
use crate::spatial_cosim::links::Signal;
use crate::spatial_cosim::solver::{IslandBudget, RunawayCause};

/// [I] UNCALIBRATED decision. Runaway takes precedence over an island
/// temperature violation, followed by clock Q and then channel margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransientVerdict {
    /// No limit was exceeded.
    Pass,
    /// At least one island exceeded its specified junction limit.
    ThermalCapViolation,
    /// At least one loaded clock Q was below the minimum or overdamped.
    ClockQViolation,
    /// At least one active channel had negative margin.
    LinkMarginViolation,
    /// Cutoff, loss of stability or unresolved Newton solve.
    ThermalRunaway {
        /// First cutoff sample or first failed step on the time grid, ms.
        onset_ms: f64,
    },
}

/// [I] UNCALIBRATED energy integral over one step or the accepted trajectory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Energy {
    /// Work deposited as heat in joules.
    pub energy_in_j: f64,
    /// Heat flow to ambient in joules, signed.
    pub energy_dissipated_sink_j: f64,
    /// Change in the islands' internal energy in joules, signed.
    pub energy_stored_delta_j: f64,
    scale_j: f64,
}

impl Energy {
    /// Absolute Kirchhoff imbalance in joules.
    pub fn error_j(self) -> f64 {
        (self.energy_in_j - (self.energy_dissipated_sink_j + self.energy_stored_delta_j)).abs()
    }

    /// Accumulate magnitudes before opposing island flows can cancel.
    pub(super) fn deposit(&mut self, input: f64, sink: f64, stored: f64) {
        self.energy_in_j += input;
        self.energy_dissipated_sink_j += sink;
        self.energy_stored_delta_j += stored;
        self.scale_j += input.abs().max(sink.abs()).max(stored.abs());
    }

    pub(super) fn balanced(self) -> bool {
        self.scale_j.is_finite() && self.error_j() <= 1e-10 * self.scale_j
    }

    /// Kahan summation keeps all three integrals independent during long runs.
    fn add(&mut self, step: Self, lost: &mut Self) {
        let accumulate = |sum: &mut f64, sample: f64, correction: &mut f64| {
            let y = sample - *correction;
            let next = *sum + y;
            *correction = (next - *sum) - y;
            *sum = next;
        };
        accumulate(
            &mut self.energy_in_j,
            step.energy_in_j,
            &mut lost.energy_in_j,
        );
        accumulate(
            &mut self.energy_dissipated_sink_j,
            step.energy_dissipated_sink_j,
            &mut lost.energy_dissipated_sink_j,
        );
        accumulate(
            &mut self.energy_stored_delta_j,
            step.energy_stored_delta_j,
            &mut lost.energy_stored_delta_j,
        );
        accumulate(&mut self.scale_j, step.scale_j, &mut lost.scale_j);
    }
}

/// Channel state, including tracking retained with zero traffic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelSample {
    /// Signal integrity at the scheduled payload rate, absent while parked.
    pub signal: Option<Signal>,
    /// Total TX and RX tuning power, watts.
    pub heater_w: f64,
    /// Larger absolute uncorrected ring shift at the two ends, nm.
    pub shift_nm: f64,
}

/// One converged right endpoint. Samples are delivered in increasing time order.
#[derive(Clone, Debug, PartialEq)]
pub struct TransientStep {
    /// Elapsed seconds.
    pub time_s: f64,
    /// Number of Newton iterations.
    pub iterations: usize,
    /// Final local powers and temperatures in topology order.
    pub islands: Vec<IslandBudget>,
    /// Scheduled channels in topology order.
    pub links: Vec<ChannelSample>,
    /// Integral over this step alone.
    pub energy: Energy,
}

/// Full-run junction envelope including the initial condition.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandExtrema {
    /// Island identifier.
    pub id: u32,
    /// Lowest junction temperature, degrees Celsius.
    pub t_min_c: f64,
    /// Highest junction temperature, degrees Celsius.
    pub t_max_c: f64,
    /// Last accepted temperature, degrees Celsius.
    pub t_final_c: f64,
    /// Peak-to-valley swing in the final complete common grid period, kelvin.
    /// Absent for aperiodic, unresolved or interrupted cycles. Choose a
    /// duration long enough to let startup decay for steady-cycle ripple.
    pub delta_t_c: Option<f64>,
}

/// Link envelope across the entire run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkExtrema {
    /// Channel identifier.
    pub id: u32,
    /// Signal at minimum margin. None if the channel never carried data.
    pub worst: Option<Signal>,
    /// Peak combined ring-bank power in watts.
    pub peak_heater_w: f64,
    /// Peak-to-valley combined ring-bank power in watts.
    pub heater_excursion_w: f64,
    /// Peak absolute uncorrected detuning in nanometres.
    pub peak_shift_nm: f64,
}

pub(super) fn margin(s: Signal) -> f64 {
    match s {
        Signal::Synchronous { margin_deg, .. } => margin_deg,
        Signal::Serial { margin_db, .. } | Signal::Optical { margin_db, .. } => margin_db,
    }
}

/// [I] UNCALIBRATED summary. No unconverged step contributes heat or extrema.
#[derive(Clone, Debug, PartialEq)]
pub struct TransientResult {
    /// Worst signoff outcome.
    pub verdict: TransientVerdict,
    /// Distinguish a physical cutoff from numerical failure.
    pub runaway_cause: Option<RunawayCause>,
    /// Number of accepted steps.
    pub completed_steps: usize,
    /// Per-island extrema in topology order.
    pub islands: Vec<IslandExtrema>,
    /// Per-link extrema in topology order.
    pub links: Vec<LinkExtrema>,
    /// Independent cumulative integrals.
    pub energy: Energy,
    /// Largest accepted step imbalance, joules.
    pub max_step_error_j: f64,
}

impl TransientResult {
    /// Onset time in milliseconds, when present.
    pub fn t_runaway_ms(&self) -> Option<f64> {
        match self.verdict {
            TransientVerdict::ThermalRunaway { onset_ms } => Some(onset_ms),
            _ => None,
        }
    }
}

pub(super) struct Trace {
    pub result: TransientResult,
    lost: Energy,
    window: Option<usize>,
    cycle: Vec<(f64, f64)>,
    min_heater: Vec<f64>,
}

impl Trace {
    pub fn new(topology: &SpatialSimTopology, cfg: &TransientConfig) -> Self {
        let islands = topology
            .islands
            .iter()
            .zip(&cfg.t0_c)
            .map(|(a, &t)| IslandExtrema {
                id: a.id,
                t_min_c: t,
                t_max_c: t,
                t_final_c: t,
                delta_t_c: None,
            })
            .collect();
        let links = topology
            .links
            .iter()
            .map(|l| LinkExtrema {
                id: l.id,
                worst: None,
                peak_heater_w: 0.0,
                heater_excursion_w: 0.0,
                peak_shift_nm: 0.0,
            })
            .collect();
        Self {
            result: TransientResult {
                verdict: TransientVerdict::Pass,
                runaway_cause: None,
                completed_steps: 0,
                islands,
                links,
                energy: Energy::default(),
                max_step_error_j: 0.0,
            },
            lost: Energy::default(),
            window: cfg.cycle_steps().map(|count| cfg.steps - count),
            cycle: vec![(f64::INFINITY, f64::NEG_INFINITY); topology.islands.len()],
            min_heater: vec![f64::INFINITY; topology.links.len()],
        }
    }

    pub fn observe(
        &mut self,
        topology: &SpatialSimTopology,
        islands: &[IslandBudget],
        links: &[ChannelSample],
    ) {
        let r = &mut self.result;
        for (i, (island, bounds)) in islands.iter().zip(&mut r.islands).enumerate() {
            let t = island.junction_c;
            bounds.t_min_c = bounds.t_min_c.min(t);
            bounds.t_max_c = bounds.t_max_c.max(t);
            bounds.t_final_c = t;
            if topology.islands[i].t_max_c.is_some_and(|cap| t > cap) {
                r.verdict = TransientVerdict::ThermalCapViolation;
            } else if (island.q < topology.config.min_q || island.q <= 0.5)
                && r.verdict != TransientVerdict::ThermalCapViolation
            {
                r.verdict = TransientVerdict::ClockQViolation;
            }
            if self.window.is_some_and(|start| r.completed_steps >= start) {
                let (lo, hi) = &mut self.cycle[i];
                *lo = lo.min(t);
                *hi = hi.max(t);
            }
        }
        for (i, (sample, link)) in links.iter().zip(&mut r.links).enumerate() {
            link.peak_heater_w = link.peak_heater_w.max(sample.heater_w);
            self.min_heater[i] = self.min_heater[i].min(sample.heater_w);
            link.heater_excursion_w = link.peak_heater_w - self.min_heater[i];
            link.peak_shift_nm = link.peak_shift_nm.max(sample.shift_nm);
            if let Some(s) = sample.signal {
                if link.worst.is_none_or(|old| margin(s) < margin(old)) {
                    link.worst = Some(s);
                }
                if margin(s) < 0.0 && r.verdict == TransientVerdict::Pass {
                    r.verdict = TransientVerdict::LinkMarginViolation;
                }
            }
        }
    }

    pub fn accept(&mut self, energy: Energy) {
        self.result.completed_steps += 1;
        self.result.energy.add(energy, &mut self.lost);
        self.result.max_step_error_j = self.result.max_step_error_j.max(energy.error_j());
    }

    pub fn finish(
        mut self,
        stop: Option<(RunawayCause, f64)>,
    ) -> Result<TransientResult, &'static str> {
        if !self.result.energy.balanced() {
            return Err("cumulative energy imbalance");
        }
        if let Some((cause, time_s)) = stop {
            self.result.verdict = TransientVerdict::ThermalRunaway {
                onset_ms: time_s * 1000.0,
            };
            self.result.runaway_cause = Some(cause);
        } else if self.window.is_some() {
            for (a, (lo, hi)) in self.result.islands.iter_mut().zip(self.cycle) {
                a.delta_t_c = Some(hi - lo);
            }
        }
        Ok(self.result)
    }
}
