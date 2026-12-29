#![doc = "Bounded Edition 2028 island placement on the ASAP7 database grid."]

mod benchmarks;
mod cost;
mod etg_gate;
pub mod fm;
mod fm_balance;
mod fm_pass;
mod geometry;
mod hpwl_ils;
mod hpwl_refine;
mod legalize_2d;
mod place_2d;
mod report;
mod search;
mod v2;

use std::collections::BTreeMap;
use std::fmt;

use crate::spatial_links::{SpatialLinkType, TierCoord};
pub use benchmarks::canonical_suite;
pub use etg_gate::{
    VerifiedFloorplanSolution, analyze_with_etg_gate, optimize_floorplan_analyzed,
    optimize_floorplan_verified, verify_with_etg_gate,
};
pub use fm::{
    FmConfig, FmGraph, FmHyperedge, FmResult, MAX_BALANCE_TOL_BPS, MAX_FM_PASSES, MAX_FM_STARTS,
    bipartition_fm,
};
use geometry::Problem;
pub use report::{FloorplanReport, render_report};
pub use v2::{FmHpwlConfig, HypergraphFloorplanResult, optimize_hypergraph};

#[doc = "Maximum number of rectangles in a placement."]
pub const MAX_ISLANDS: usize = 64;
#[doc = "Maximum number of two-terminal channels."]
pub const MAX_NETS: usize = 256;
#[doc = "A planar die or a two-tier stack."]
pub const MAX_TIERS: u8 = 2;
#[doc = "Maximum number of search proposals."]
pub const MAX_ITERATIONS: usize = 4_096;
#[doc = "Maximum routing grid size per axis and tier."]
pub const MAX_TILES: u8 = 32;

#[doc = "A rectangular island. The legalizer rounds its footprint up to whole database units."]
#[derive(Clone, Debug, PartialEq)]
pub struct IslandBox {
    #[doc = "Unique island identifier."]
    pub id: String,
    #[doc = "Width in micrometres."]
    pub width_um: f64,
    #[doc = "Height in micrometres."]
    pub height_um: f64,
    #[doc = "Nonnegative dissipated power in milliwatts."]
    pub power_mw: f64,
    #[doc = "Optional zero-based tier constraint."]
    pub fixed_tier: Option<u8>,
}

#[doc = "A fabric-specific bus between island centres."]
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    #[doc = "Unique channel identifier."]
    pub id: String,
    #[doc = "Source island identifier."]
    pub src: String,
    #[doc = "Destination island identifier."]
    pub dst: String,
    #[doc = "Only hybrid bonds span different tiers."]
    pub link: SpatialLinkType,
    #[doc = "Positive criticality multiplier for wirelength."]
    pub weight: f64,
    #[doc = "Number of parallel lanes."]
    pub bus_width: u16,
}

#[doc = "Nonnegative objective coefficients. At least one must be positive."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorplanWeights {
    #[doc = "Cost per fabric- and criticality-weighted lane micrometre."]
    pub wirelength: f64,
    #[doc = "Cost per excess channel track."]
    pub congestion: f64,
    #[doc = "Cost per unit of thermal coupling (mW²/µm)."]
    pub thermal: f64,
    #[doc = "Cost per ps of summed per-net Elmore delay."]
    pub delay: f64,
}

impl Default for FloorplanWeights {
    fn default() -> Self {
        Self {
            wirelength: 1.,
            congestion: 100.,
            thermal: 20.,
            delay: 1.,
        }
    }
}

#[doc = "Physical constraints, routing resource limits and deterministic search controls."]
#[derive(Clone, Debug, PartialEq)]
pub struct FloorplanSpec {
    #[doc = "Width shared by all tiers in micrometres."]
    pub die_width_um: f64,
    #[doc = "Height shared by all tiers in micrometres."]
    pub die_height_um: f64,
    #[doc = "Number of silicon tiers."]
    pub tiers: u8,
    #[doc = "Routing tile rows and columns per tier."]
    pub tiles_per_axis: u8,
    #[doc = "Available tracks per directed-axis channel between adjacent tiles."]
    pub track_capacity: u32,
    #[doc = "Input order determines the naive row packing."]
    pub islands: Vec<IslandBox>,
    #[doc = "Two-terminal channels in accumulation order."]
    pub nets: Vec<Net>,
    #[doc = "Objective coefficients."]
    pub weights: FloorplanWeights,
    #[doc = "Proposal budget for clusters larger than six. Small clusters enumerate row permutations."]
    pub iterations: usize,
    #[doc = "Initial state of the deterministic move generator."]
    pub seed: u64,
}

#[doc = "Physical estimates using the default spatial link rules, without detailed routing."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    #[doc = "Sum of Manhattan centre distances and vertical spans in micrometres."]
    pub wirelength_um: f64,
    #[doc = "Fabric-, lane- and criticality-weighted length in micrometres."]
    pub weighted_wirelength_um: f64,
    #[doc = "Maximum demand on any one channel."]
    pub peak_tracks: u32,
    #[doc = "Sum of demand above capacity over all channels."]
    pub overflow_tracks: u64,
    #[doc = "Sum of pairwise power products divided by regularized 3D distance."]
    pub thermal_coupling: f64,
    #[doc = "Total capacitance over all lanes including loads in fF."]
    pub capacitance_ff: f64,
    #[doc = "Sum of per-net Elmore delays in ps, counting parallel lanes once."]
    pub elmore_ps: f64,
}

#[doc = "A scored placement indexed by island identifier."]
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    #[doc = "Lower-left corners in micrometres and zero-based tiers."]
    pub origins: BTreeMap<String, TierCoord>,
    #[doc = "Physical cost components."]
    pub metrics: Metrics,
    #[doc = "Scalar objective minimized by the search."]
    pub total_cost: f64,
}

#[doc = "A reproducible comparison including the input for independent verification."]
#[derive(Clone, Debug, PartialEq)]
pub struct FloorplanSolution {
    #[doc = "Input used to score both placements."]
    pub spec: FloorplanSpec,
    #[doc = "First legal row packing."]
    pub baseline: Placement,
    #[doc = "Best legal placement including the baseline."]
    pub optimized: Placement,
    #[doc = "Number of attempted proposals, including rejected moves."]
    pub iterations: usize,
}

#[doc = "Errors detected before emitting geometry or reporting results."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FloorplanError {
    #[doc = "An input exceeds a fixed resource bound."]
    Limit(&'static str),
    #[doc = "A field or identifier is invalid."]
    Invalid(&'static str),
    #[doc = "The tier constraints are contradictory."]
    TierConflict,
    #[doc = "The bounded packer found no legal placement."]
    NoPacking,
    #[doc = "A supplied origin is missing, off grid or outside the die."]
    InvalidPlacement,
    #[doc = "Two footprints intersect on one tier."]
    Overlap,
    #[doc = "An arithmetic result is non-finite."]
    NonFinite,
    #[doc = "A reported value is inconsistent with the placement or search bounds."]
    Inconsistent,
}

impl fmt::Display for FloorplanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "spatial floorplan error {self:?}")
    }
}

impl std::error::Error for FloorplanError {}

type Result<T> = std::result::Result<T, FloorplanError>;

#[doc = "Check exact grid alignment, coverage, tier constraints, die bounds and disjoint interiors."]
pub fn verify_legal(spec: &FloorplanSpec, placement: &Placement) -> Result<()> {
    Problem::new(spec)?.import(&placement.origins).map(|_| ())
}

#[doc = "Independently validate and score a placement from its lower-left corners."]
pub fn evaluate(spec: &FloorplanSpec, origins: &BTreeMap<String, TierCoord>) -> Result<Placement> {
    let problem = Problem::new(spec)?;
    let sites = problem.import(origins)?;
    problem.placement(&sites)
}

#[doc = "Find a legal placement with cost at most that of the baseline."]
pub fn optimize_floorplan(spec: &FloorplanSpec) -> Result<FloorplanSolution> {
    let problem = Problem::new(spec)?;
    let solution = search::optimize(&problem)?;
    verify_legal(spec, &solution.baseline)?;
    verify_legal(spec, &solution.optimized)?;
    Ok(solution)
}

#[doc = "Optimize the five canonical Edition 2028 benchmarks in name order."]
pub fn run_suite() -> Result<BTreeMap<String, FloorplanSolution>> {
    canonical_suite()
        .into_iter()
        .map(|(name, spec)| Ok((name, optimize_floorplan(&spec)?)))
        .collect()
}
