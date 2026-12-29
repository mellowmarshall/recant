#![doc = "Static ETG k-way convex-hull perimeter and fail-closed ATG alpha + beta < 1 routing-bound analyzer."]

pub mod atg;
pub mod chain_graphs;
pub mod graphs;
pub mod grid_eval;
pub mod hull;
pub mod report;
pub mod static_pack;

use std::collections::BTreeMap;
use std::fmt;

use crate::spatial_links::{SpatialLinkType, TierCoord};

pub use atg::{
    AtgDesignSummary, AtgGateInput, AtgGateReport, AtgVerdict, QuantizationSpec, RnsModuli,
    check_design_atg_gate, evaluate_atg_gate,
};
pub use chain_graphs::{
    ADDER4_CHAIN, BCAST_MUX4_CHAIN, BUTTERFLY4_CHAIN, adder4_macro_graph, bcast_mux4_macro_graph,
    butterfly4_macro_graph, from_lal2_chain,
};
pub use graphs::{
    from_spatial_floorplan_spec, hybrid_3d_8_hypergraph, mesh_3x3_hypergraph,
    static_etg_benchmark_suite, systolic_4x4_r4lal, systolic_8x8_r4lal,
};
pub use grid_eval::{
    HypergraphEvaluation, HypergraphMetrics, NetEtgAnalysis, evaluate_placement, verify_placement,
};
pub use hull::{
    Point2D, convex_hull, etg_wire_capacity_bit_um, hpwl_bit_um, hull_perimeter,
    single_axis_span_bit_um,
};
pub use report::{StaticEtgReport, render_static_etg_report};
pub use static_pack::pack_legal_placement;

#[doc = "Maximum macro count supported in one static ETG/ATG instance."]
pub const MAX_MACROS: usize = 256;
#[doc = "Maximum hyperedge count supported in one static ETG/ATG instance."]
pub const MAX_HYPEREDGES: usize = 512;
#[doc = "Maximum stacked silicon tiers."]
pub const MAX_TIERS: u8 = 2;

#[doc = "A placed macro block footprint on the ASAP7 grid."]
#[derive(Clone, Debug, PartialEq)]
pub struct MacroNode {
    #[doc = "Unique macro identifier."]
    pub id: String,
    #[doc = "Footprint width in micrometres."]
    pub width_um: f64,
    #[doc = "Footprint height in micrometres."]
    pub height_um: f64,
    #[doc = "Optional zero-based silicon tier pin."]
    pub fixed_tier: Option<u8>,
}

#[doc = "Architectural class of a multi-terminal spatial hyperedge."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperedgeKind {
    #[doc = "Multi-sink fan-out tree (k >= 3)."]
    Fanout,
    #[doc = "Shared weight broadcast bus across MAC columns/rows."]
    SharedWeight,
    #[doc = "Broadcast select or control signal shared across bit slices."]
    BroadcastSelect,
    #[doc = "Multi-phase resonant power-clock distribution spine."]
    ClockPhase,
    #[doc = "Point-to-point datapath link (k = 2)."]
    Datapath,
}

#[doc = "A multi-terminal hyperedge connecting two or more spatial macros."]
#[derive(Clone, Debug, PartialEq)]
pub struct Hyperedge {
    #[doc = "Unique hyperedge identifier."]
    pub id: String,
    #[doc = "Distinct connected macro identifiers."]
    pub terminals: Vec<String>,
    #[doc = "Logical word width log2(d) in bits."]
    pub bit_width: u16,
    #[doc = "Semantic net category."]
    pub kind: HyperedgeKind,
    #[doc = "Physical interconnect fabric."]
    pub link: SpatialLinkType,
}

#[doc = "Complete physical hypergraph and ATG quantization/RNS specification."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphSpec {
    #[doc = "Benchmark or design identifier."]
    pub name: String,
    #[doc = "Die width in micrometres."]
    pub die_width_um: f64,
    #[doc = "Die height in micrometres."]
    pub die_height_um: f64,
    #[doc = "Number of stacked silicon tiers (1 or 2)."]
    pub tiers: u8,
    #[doc = "Routing grid resolution per axis."]
    pub tiles_per_axis: u8,
    #[doc = "Track capacity per routing tile channel boundary (planar and vertical)."]
    pub track_capacity: u32,
    #[doc = "Macros in input declaration order."]
    pub macros: Vec<MacroNode>,
    #[doc = "Multi-terminal hyperedges."]
    pub hyperedges: Vec<Hyperedge>,
    #[doc = "Design quantization specification checked by the integrated ATG gate."]
    pub atg_quant: QuantizationSpec,
    #[doc = "Design RNS modular truncation specification checked by the integrated ATG gate."]
    pub atg_rns: RnsModuli,
}

#[doc = "Combined verified placement evaluation and fail-closed ATG wire-bound audit."]
#[derive(Clone, Debug, PartialEq)]
pub struct StaticEtgAtgResult {
    #[doc = "Design identifier."]
    pub name: String,
    #[doc = "Macro count."]
    pub macro_count: usize,
    #[doc = "Total hyperedge count."]
    pub hyperedge_count: usize,
    #[doc = "Count of k >= 3 multi-way hyperedges."]
    pub k3_hyperedge_count: usize,
    #[doc = "Configured track capacity per channel boundary."]
    pub track_capacity: u32,
    #[doc = "Static ETG, HPWL, 1D-excess, and channel demand metrics on verified coordinates."]
    pub evaluation: HypergraphEvaluation,
    #[doc = "Fail-closed ATG alpha + beta < 1 audit including 2D planar and 3D vertical ETG demand."]
    pub atg_summary: AtgDesignSummary,
}

#[doc = "Typed fail-closed error for static ETG/ATG geometry, fabric legality, and routing bounds."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EtgError {
    #[doc = "An input field or geometric invariant is invalid."]
    Invalid(&'static str),
    #[doc = "A resource bound was exceeded."]
    Limit(&'static str),
    #[doc = "RNS moduli failed pairwise coprimality verification."]
    NonCoprimeModuli,
    #[doc = "Macro tier constraints conflict with stack height or tier pins."]
    TierConflict,
    #[doc = "Placement violates interconnect fabric tier legality (planar crossing tiers or hybrid bond on one tier)."]
    FabricConflict(&'static str),
    #[doc = "No legal non-overlapping placement fits within the die."]
    NoPacking,
    #[doc = "Two placed macros overlap on the same silicon tier."]
    Overlap,
    #[doc = "A placement coordinate is missing, off-grid, or out of bounds."]
    InvalidPlacement,
    #[doc = "A numeric evaluation produced NaN or infinity."]
    NonFinite,
}

impl fmt::Display for EtgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "static ETG/ATG analysis error: {self:?}")
    }
}

impl std::error::Error for EtgError {}

#[doc = "Result alias for static ETG/ATG analysis APIs."]
pub type Result<T> = std::result::Result<T, EtgError>;

#[doc = "Verify placement and fabric legality, evaluate static ETG/HPWL/congestion metrics, and run the integrated ATG gate including 3D vertical ETG demand."]
pub fn analyze_placement(
    spec: &HypergraphSpec,
    origins: &BTreeMap<String, TierCoord>,
) -> Result<StaticEtgAtgResult> {
    if spec.hyperedges.is_empty() {
        return Err(EtgError::Invalid("empty_hyperedges"));
    }
    let evaluation = evaluate_placement(spec, origins)?;
    let alpha = spec.atg_quant.alpha()?;
    let beta = spec.atg_rns.beta()?;
    let mut atg_inputs = Vec::with_capacity(evaluation.nets.len());
    for net in &evaluation.nets {
        let effective_perimeter_um = net.planar_perimeter_um + 2.0 * net.vertical_span_um;
        let total_etg = 0.5 * effective_perimeter_um * f64::from(net.bit_width);
        if !effective_perimeter_um.is_finite() || !total_etg.is_finite() {
            return Err(EtgError::NonFinite);
        }
        let peak_demand = net.peak_channel_demand_tracks.max(1);
        let avail_ratio = (f64::from(spec.track_capacity) / f64::from(peak_demand)).min(1.0);
        let provisioned = total_etg * avail_ratio;
        if !provisioned.is_finite() {
            return Err(EtgError::NonFinite);
        }
        atg_inputs.push(AtgGateInput {
            net_id: net.net_id.clone(),
            terminal_count: net.terminal_count,
            hull_perimeter_um: effective_perimeter_um,
            bit_width: net.bit_width,
            alpha,
            beta,
            provisioned_capacity_bit_um: provisioned,
        });
    }
    let atg_summary = check_design_atg_gate(&atg_inputs)?;
    Ok(StaticEtgAtgResult {
        name: spec.name.clone(),
        macro_count: spec.macros.len(),
        hyperedge_count: spec.hyperedges.len(),
        k3_hyperedge_count: evaluation.metrics.k3_net_count,
        track_capacity: spec.track_capacity,
        evaluation,
        atg_summary,
    })
}

#[doc = "Deterministically row-pack a legal placement satisfying die, tier, overlap, and fabric rules, then run full static ETG/ATG analysis."]
pub fn analyze_packed_spec(spec: &HypergraphSpec) -> Result<StaticEtgAtgResult> {
    let origins = pack_legal_placement(spec)?;
    analyze_placement(spec, &origins)
}

#[doc = "Execute static ETG/ATG analysis across the canonical benchmark suite."]
pub fn run_static_etg_suite() -> Result<Vec<StaticEtgAtgResult>> {
    static_etg_benchmark_suite()?
        .iter()
        .map(analyze_packed_spec)
        .collect()
}
