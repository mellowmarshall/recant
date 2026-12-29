//! Native Rust bilinear tile packing engine: exact dyadic proofs, shear-orbit search,
//! guarded fixed-point replay, Cuccaro reversible gate/workspace analysis, and coherent
//! optical MZI noise modeling.

pub mod cli;
pub mod constructions;
pub mod csv_export;
pub mod dyadic;
pub mod energy;
mod error;
pub mod fixed;
pub mod int256;
pub mod linear;
pub mod photonic;
pub mod prng;
pub mod proof;
pub mod rank48;
pub mod report;
pub mod resource_model;
pub mod reversible;
pub mod search;
pub mod short_schedule;

pub use constructions::{bilinear, polynomial, power, schoolbook, strassen, winograd};
pub use csv_export::write_csv;
pub use dyadic::{Dyadic, I256};
pub use energy::{CNOT_AJ, EnergyEntry, FirstWinBits, PriceBasis, REPORT_BITS, crossover};
pub use error::PackingError;
pub use fixed::{
    FixedBench, Layout, checked_bounds, checked_layout, evaluate, execute, extremes, fixed_bench,
    layout,
};
pub use linear::{Linear, SparseRow, Tap, Tile, compose, synthesize};
pub use photonic::{
    Complex64, MAX_TRIALS, MziMetrics, Receiver, SampleTriple, SimulationRun,
    analytical_l1_noise_factor, detect, field, noise_metrics, quantize, samples, simulate,
    validate_trials,
};
pub use prng::PyRandom;
pub use proof::{TileMetrics, exact_rows, metrics, prove, residual_blocks};
pub use report::{PackingsReport, SchemeRow, benchmark, build_report, to_json_pretty};
pub use resource_model::{
    CopyProfile, GateCounts, ReplayCounts, WorkspaceCounts, copy_profile, gate_counts, workspace,
};
pub use reversible::{
    CuccaroGate, cuccaro, linear as reversible_linear, multiplier as reversible_multiplier, replay,
};
pub use search::{candidates, descend, frontier_rank_f64, frontier_u64, neighbors, score, shear};
pub use short_schedule::{PLINOPT_SCHEDULE, short_schedule};
