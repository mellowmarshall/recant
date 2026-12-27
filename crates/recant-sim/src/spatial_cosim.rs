/// Canonical [I] UNCALIBRATED signoff cases.
pub mod benchmarks;
/// Signal integrity and local power budgets.
pub mod links;
/// Physical inputs and validation.
pub mod model;
/// Deterministic signoff tables.
pub mod report;
/// Steady state, backward Euler steps and thermal limits.
pub mod solver;
/// Grounded thermal network and Cholesky solver.
pub mod thermal;

pub use model::{
    ClockArch, IslandNode, LinkKind, SpatialConfig, SpatialLinkChannel, SpatialSimTopology,
};
pub use solver::{SignoffVerdict, Simulation, Violation, solve, transient_step};
