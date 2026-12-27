#![doc = "[I] UNCALIBRATED closed-loop spatial PVT projections.
Each Sobol pair costs seven spatial solves. Only matrix A contributes to
yield, witnesses and distributions. The sensitivity analysis uses all seven
responses and assigns the absolute cutoff to runaway for the temperature
observable. This keeps the sampling law intact without inventing an
equilibrium for failed draws."]

mod eval;
mod report;
/// Paired Sobol sampling and scalar sensitivity estimates.
pub mod sobol;
/// Physical assumptions and correlated perturbations.
pub mod space;
mod suite;

pub use crate::pvt_yield::PROJECTION;
pub use eval::{Draw, Outcome, Solved, evaluate};
pub use report::{render_json, render_markdown};
use sobol::Sensitivity;
use space::{Corner, Space};
pub use suite::{analyze_yield, spatial_thermal_yield_suite, stressed_3d_near_bifurcation};

/// Sampling plan shared across reference topologies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldConfig {
    /// Number of paired base draws, 1 through 65536. Prefer powers of two.
    pub samples: usize,
    /// Bounds on the physical perturbations.
    pub space: Space,
}

impl Default for YieldConfig {
    fn default() -> Self {
        Self {
            samples: 8192,
            space: Space::default(),
        }
    }
}

/// Percentages of all base draws. The first four categories partition the sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    /// Full signoff yield.
    pub yield_pct: f64,
    /// No stable solution.
    pub runaway_pct: f64,
    /// Stable but above at least one junction limit.
    pub thermal_cap_pct: f64,
    /// Stable and within caps but outside a signal or clock limit.
    pub link_margin_pct: f64,
    /// Any signal or clock failure, including concurrent junction violations.
    pub any_link_margin_pct: f64,
    /// Clock quality failures.
    pub clock_q_pct: f64,
    /// Synchronous wire or bond skew failures.
    pub phase_pct: f64,
    /// Serial BER failures.
    pub serdes_ber_pct: f64,
    /// WDM receiver sensitivity failures.
    pub optical_budget_pct: f64,
}

/// Exact statistics of converged base draws, including stable failures.
/// Percentiles interpolate linearly at rank (N-1)p.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distribution {
    /// Number of stable base draws.
    pub converged: usize,
    /// Arithmetic mean peak temperature, degrees Celsius.
    pub mean_c: f64,
    /// Fifth percentile of peak temperature, degrees Celsius.
    pub p05_c: f64,
    /// Median peak temperature, degrees Celsius.
    pub p50_c: f64,
    /// Ninety-fifth percentile of peak temperature, degrees Celsius.
    pub p95_c: f64,
    /// Hottest converged junction, degrees Celsius.
    pub worst_c: f64,
    /// First physical corner attaining that maximum.
    pub worst_corner: Corner,
    /// Mean of the per-draw power ratios.
    pub mean_amplification: f64,
    /// Ninety-fifth percentile of the per-draw power ratios.
    pub p95_amplification: f64,
}

/// [I] UNCALIBRATED results for one topology.
#[derive(Clone, Debug, PartialEq)]
pub struct YieldReport {
    /// Topology label.
    pub name: String,
    /// Sampling plan.
    pub config: YieldConfig,
    /// Solver cutoff used only in the temperature response for runaway.
    pub cutoff_c: f64,
    /// Base draws in net order for replay and audit.
    pub draws: Vec<Draw>,
    /// Mutually exclusive and overlapping failure rates.
    pub rates: Rates,
    /// Absent if all base draws ran away.
    pub distribution: Option<Distribution>,
    /// Peak temperature effects in [space::FACTORS] order, censored at cutoff.
    pub peak_indices: [Sensitivity; 5],
    /// Effects on the smallest nonnegative thermal margin, zero on runaway.
    pub headroom_indices: [Sensitivity; 5],
    /// Binary signoff effects in [space::FACTORS] order.
    pub pass_indices: [Sensitivity; 5],
}
