use crate::spatial_cosim::links::wdm_config;
use crate::spatial_cosim::model::{positive, temperature};
use crate::spatial_cosim::solver::workload;
use crate::spatial_cosim::thermal::ThermalNetwork;
use crate::spatial_cosim::{LinkKind, SpatialSimTopology};

/// Nonnegative workload multiplier sampled at the right endpoint of a step.
/// Island schedules multiply switching and fixed workload watts. The clock
/// and leakage stay live. Link schedules multiply payload words per second.
/// At zero traffic a WDM link keeps its pump and thermal tracking enabled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DutySchedule {
    /// Time-independent multiplier.
    Constant(f64),
    /// Active on the half-open interval from start to end.
    StepPulse {
        /// Start in seconds, inclusive.
        start_s: f64,
        /// End in seconds, exclusive.
        end_s: f64,
        /// Active multiplier.
        active_scale: f64,
        /// Parked multiplier.
        idle_scale: f64,
    },
    /// Active at the start of every period for a fraction of that period.
    PeriodicBurst {
        /// Period in seconds.
        period_s: f64,
        /// Fraction between zero and one, inclusive.
        duty: f64,
        /// Active multiplier.
        active_scale: f64,
        /// Parked multiplier.
        idle_scale: f64,
    },
}

/// Treat boundaries computed by different floating-point products alike.
fn reached(x: f64, edge: f64) -> bool {
    x >= edge || edge - x <= 4.0 * f64::EPSILON * edge
}

impl DutySchedule {
    fn valid(self, duration: f64) -> bool {
        let scale = |s: f64| s.is_finite() && s >= 0.0;
        match self {
            Self::Constant(s) => scale(s),
            Self::StepPulse {
                start_s,
                end_s,
                active_scale,
                idle_scale,
            } => {
                scale(start_s)
                    && end_s.is_finite()
                    && start_s < end_s
                    && scale(active_scale)
                    && scale(idle_scale)
            }
            Self::PeriodicBurst {
                period_s,
                duty,
                active_scale,
                idle_scale,
            } => {
                positive(period_s)
                    && duration / period_s <= 2.0_f64.powi(24)
                    && (0.0..=1.0).contains(&duty)
                    && scale(active_scale)
                    && scale(idle_scale)
            }
        }
    }

    fn reachable_scales(self, duration: f64) -> impl Iterator<Item = f64> {
        let other = match self {
            Self::Constant(_) => None,
            Self::StepPulse {
                start_s,
                end_s,
                active_scale,
                idle_scale,
            } => {
                if start_s == 0.0 {
                    reached(duration, end_s).then_some(idle_scale)
                } else {
                    reached(duration, start_s).then_some(active_scale)
                }
            }
            Self::PeriodicBurst {
                period_s,
                duty,
                idle_scale,
                ..
            } => (duty > 0.0 && duty < 1.0 && reached(duration / period_s, duty))
                .then_some(idle_scale),
        };
        std::iter::once(self.scale_at(0.0)).chain(other)
    }

    /// Evaluate a validated schedule at nonnegative elapsed time.
    pub fn scale_at(self, t_s: f64) -> f64 {
        match self {
            Self::Constant(s) => s,
            Self::StepPulse {
                start_s,
                end_s,
                active_scale,
                idle_scale,
            } => {
                if reached(t_s, start_s) && !reached(t_s, end_s) {
                    active_scale
                } else {
                    idle_scale
                }
            }
            Self::PeriodicBurst {
                period_s,
                duty,
                active_scale,
                idle_scale,
            } => {
                let cycles = t_s / period_s;
                let start = cycles.floor();
                if duty > 0.0
                    && (duty == 1.0
                        || cycles == start
                        || reached(cycles, start + 1.0)
                        || !reached(cycles, start + duty))
                {
                    active_scale
                } else {
                    idle_scale
                }
            }
        }
    }
}

/// [I] UNCALIBRATED time-domain inputs. All vectors follow topology order.
#[derive(Clone, Debug, PartialEq)]
pub struct TransientConfig {
    /// Thermal capacitance per island, J/K.
    pub c_th_j_per_k: Vec<f64>,
    /// Initial junction temperatures, degrees Celsius.
    pub t0_c: Vec<f64>,
    /// Uniform step duration in seconds.
    pub dt_s: f64,
    /// Number of steps unless a runaway stops the run early.
    pub steps: usize,
    /// Maximum absolute Newton correction in kelvin at acceptance.
    pub tol_k: f64,
    /// Maximum Newton evaluations per step.
    pub max_iters: usize,
    /// Absolute junction cutoff in degrees Celsius.
    pub t_runaway_c: f64,
    /// One multiplier for each island.
    pub island_duty: Vec<DutySchedule>,
    /// One multiplier for each link.
    pub link_duty: Vec<DutySchedule>,
}

impl TransientConfig {
    /// Start at ambient with unit load. Areal heat capacity represents
    /// silicon thickness times volumetric heat capacity in J/(K mm²).
    /// Replace individual entries to model other thicknesses or materials.
    pub fn new(topology: &SpatialSimTopology, dt_s: f64, steps: usize) -> Self {
        let c = topology.config;
        let n = topology.islands.len();
        Self {
            c_th_j_per_k: topology
                .islands
                .iter()
                .map(|a| a.area_mm2 * c.heat_capacity_j_per_k_mm2)
                .collect(),
            t0_c: vec![c.ambient_c; n],
            dt_s,
            steps,
            tol_k: c.tol_k,
            max_iters: c.max_iters,
            t_runaway_c: c.t_runaway_c,
            island_duty: vec![DutySchedule::Constant(1.0); n],
            link_duty: vec![DutySchedule::Constant(1.0); topology.links.len()],
        }
    }

    /// Check both the base topology and the transient inputs.
    pub fn validate(&self, topology: &SpatialSimTopology) -> Result<(), &'static str> {
        self.network(topology).map(drop)
    }

    pub(super) fn network(
        &self,
        topology: &SpatialSimTopology,
    ) -> Result<ThermalNetwork, &'static str> {
        let n = topology.islands.len();
        let duration = self.dt_s * self.steps as f64;
        if !positive(self.dt_s)
            || self.steps == 0
            || self.steps as f64 >= 2.0_f64.powi(53)
            || !(duration * 1000.0).is_finite()
            || !positive(self.tol_k)
            || self.max_iters == 0
            || !temperature(self.t_runaway_c)
            || self.c_th_j_per_k.len() != n
            || self.t0_c.len() != n
            || self.island_duty.len() != n
            || self.link_duty.len() != topology.links.len()
            || self
                .c_th_j_per_k
                .iter()
                .any(|&c| !positive(c) || !positive(c / self.dt_s))
            || self
                .t0_c
                .iter()
                .any(|&t| !temperature(t) || !positive(topology.config.copper(t)))
            || self
                .island_duty
                .iter()
                .chain(&self.link_duty)
                .any(|s| !s.valid(duration))
        {
            return Err("invalid transient configuration");
        }
        let net = ThermalNetwork::new(topology)?;
        for (node, duty) in topology.islands.iter().zip(&self.island_duty) {
            let (_, active) = workload(node, &topology.config);
            if duty
                .reachable_scales(duration)
                .any(|s| !(active * s).is_finite())
            {
                return Err("invalid scheduled island power");
            }
        }
        for (link, duty) in topology.links.iter().zip(&self.link_duty) {
            let mut scaled = link.clone();
            for scale in duty.reachable_scales(duration).filter(|&s| s != 0.0) {
                scaled.words_per_sec = link.words_per_sec * scale;
                if !positive(scaled.bit_rate()) {
                    return Err("invalid scheduled link throughput");
                }
                if scaled.kind == LinkKind::OpticalWdm {
                    wdm_config(&scaled).validate()?;
                }
            }
        }
        Ok(net)
    }

    /// Count grid intervals in the last complete period. For different
    /// grid-aligned periods use their least common multiple. For a single
    /// period between grid points take only samples inside that window.
    pub(super) fn cycle_steps(&self) -> Option<usize> {
        let schedules = self.island_duty.iter().chain(&self.link_duty);
        let mut periods = schedules.clone().filter_map(|s| {
            if let DutySchedule::PeriodicBurst { period_s, .. } = s {
                Some(period_s / self.dt_s)
            } else {
                None
            }
        });
        let first = periods.next()?;
        let aligned = |ratio: f64| (ratio - ratio.round()).abs() <= 4.0 * f64::EPSILON * ratio;
        let mut length = if aligned(first) {
            first.round()
        } else {
            first.floor()
        } as usize;
        for ratio in periods {
            if ratio == first {
                continue;
            }
            if !aligned(first) || !aligned(ratio) {
                return None;
            }
            let count = ratio.round() as usize;
            if count < 2 || length < 2 {
                return None;
            }
            let (mut a, mut b) = (length, count);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            length = (length / a).checked_mul(count)?;
        }
        if !(2..=self.steps).contains(&length) {
            return None;
        }
        let end = self.steps as f64 * self.dt_s;
        let start = if aligned(first) {
            (self.steps - length) as f64 * self.dt_s
        } else {
            end - first * self.dt_s
        };
        for schedule in schedules {
            if let DutySchedule::StepPulse {
                start_s,
                end_s,
                active_scale,
                idle_scale,
            } = *schedule
                && active_scale != idle_scale
                && [start_s, end_s]
                    .into_iter()
                    .any(|edge| !reached(start, edge) && reached(end, edge))
            {
                return None;
            }
        }
        Some(length)
    }
}
