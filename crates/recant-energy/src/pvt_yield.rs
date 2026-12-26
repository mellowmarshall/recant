#![doc = "Correlated process, voltage and temperature projections for the system energy ledger.
Each independent Sobol coordinate is uniform within the supplied bounds, including the
bounded process coordinate in sigma units. A single process draw drives all device
changes for all architectures. Rates describe this assumed distribution only.
`[A]` identifies nominal TT 0.70 V input anchors. System costs, optical assumptions,
sensitivity estimates and yields are always `[I] UNCALIBRATED`."]

mod model;
mod render;
mod sensitivity;
mod sobol;
mod suite;

pub use crate::dvfs::ProcessCorner;
pub use model::{PvtCorner, PvtModel, PvtSpace};
pub use render::{render_json, render_markdown};
pub use sensitivity::{
    ArchitectureYield, ObjectiveYield, Quantiles, Sensitivity, Witness, YieldConfig, YieldReport,
    analyze_yield,
};
pub use sobol::Sobol;
pub use suite::{Workload, canonical_workloads, pvt_yield_suite};

/// Order of the physical coordinates and corresponding sensitivity indices.
pub const FACTORS: [&str; 5] = [
    "process_sigma",
    "vdd_v",
    "temp_c",
    "tank_q_scale",
    "optical_loss_scale",
];

/// All projected costs, statistics and optical parameters share this disclosure.
pub const PROJECTION: &str = "[I] UNCALIBRATED";
