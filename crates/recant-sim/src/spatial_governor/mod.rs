#![doc = "[I] UNCALIBRATED thermal feedback for the Edition 2028 spatial model."]

/// Setpoint sweep and non-dominated operating points.
pub mod pareto;
/// Controller parameters and validation.
pub mod policy;
/// Deterministic comparison tables.
pub mod report;
/// Closed-loop trajectories and throughput accounting.
pub mod solver;

pub use policy::GovernorPolicy;
pub use solver::{GovernorResult, GovernorStep, open_loop, solve, solve_with};
