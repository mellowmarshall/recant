/// Canonical step, burst and runaway cases.
pub mod benchmarks;
/// Damped implicit integration and streaming observations.
pub mod integrator;
/// Thermal inertia, initial conditions and workload timing.
pub mod model;
/// Deterministic [I] UNCALIBRATED summaries.
pub mod report;
/// Converged samples and whole-run extrema.
pub mod trajectory;

pub use integrator::{solve, solve_with};
pub use model::{DutySchedule, TransientConfig};
pub use trajectory::{TransientResult, TransientStep, TransientVerdict};
