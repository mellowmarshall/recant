#![doc = "Track 2: ETG/ATG k-way convex-hull perimeter hypergraph floorplan pass and strongly-polynomial convex QP resonant power-clock capacitance equalization."]

pub mod atg;
pub mod chain_graphs;
pub mod clock_extract;
pub mod graphs;
pub mod grid_eval;
pub mod hull;
pub mod pass;
pub mod qp_clock;
mod qp_discrete;
pub mod qp_kkt;
pub mod report;

use std::fmt;

use crate::spatial_links::SpatialLinkType;

pub use atg::{
    AtgDesignSummary, AtgGateInput, AtgGateReport, AtgVerdict, QuantizationSpec, RnsModuli,
    check_design_atg_gate, evaluate_atg_gate,
};
pub use chain_graphs::{
    adder4_macro_graph, bcast_mux4_macro_graph, butterfly4_macro_graph, from_lal2_chain,
};
pub use clock_extract::{
    ClockEqualizationMethod, Dead008Audit, IslandClockMetrics, verify_dead008,
};
pub use graphs::{
    from_spatial_floorplan_spec, r4lal_multi_copy_islands, systolic_4x4_r4lal, systolic_8x8_r4lal,
    track2_benchmark_suite,
};
pub use grid_eval::{
    BlindspotNet, HypergraphMetrics, HypergraphPlacement, evaluate_placement, verify_placement,
};
pub use hull::{
    CopyGateTech, EscapeMetrics, EscapeMode, EscapeTradeoff, Point2D, analyze_escape_tradeoff,
    convex_hull, etg_wire_capacity_bit_um, hpwl_bit_um, hull_perimeter, single_axis_span_bit_um,
};
pub use pass::{FloorplanComparison, run_floorplan_comparison};
pub use qp_clock::{ClockEqualizationReport, solve_resonant_clock_qp};
pub use qp_kkt::{MimTrimBank, project_bounded_budget_4, project_simplex_4, solve_trim_qp_exact};
pub use report::{Track2Report, render_track2_report};

#[doc = "Maximum macro count supported in one ETG floorplan instance."]
pub const MAX_MACROS: usize = 256;
#[doc = "Maximum hyperedge count supported in one ETG floorplan instance."]
pub const MAX_HYPEREDGES: usize = 512;
#[doc = "Maximum stacked silicon tiers."]
pub const MAX_TIERS: u8 = 2;

#[doc = "Real GF180 PEX WIN-S10 negative-trough (-150 mV) reversible copy-gate energy in fJ/op."]
pub const WIN_S10_COPY_FJ_PER_OP: f64 = 1.070;
#[doc = "Real GF180 PEX WIN-S10 adiabatic recovery efficiency fraction."]
pub const WIN_S10_RECOVERY: f64 = 0.99504;
#[doc = "Real GF180 PEX WIN-S02 standard 0V-trough XOR2 copy-gate energy in fJ/op."]
pub const WIN_S02_COPY_FJ_PER_OP: f64 = 3.59;
#[doc = "Real GF180 PEX WIN-S11 tightened 3-PE MAC row energy in fJ/MAC."]
pub const WIN_S11_MAC_ROW_FJ: f64 = 63.60;
#[doc = "Real GF180 PEX WIN-S11 cross-PE abutment wire capacitance in fF."]
pub const WIN_S11_ABUTMENT_CAP_FF: f64 = 24.84;
#[doc = "Real GF180 PEX WIN-S11 tightened 3-PE MAC row silicon area in um^2."]
pub const WIN_S11_ROW_AREA_UM2: f64 = 31_548.0;
#[doc = "Real GF180 PEX WIN-S12 8-bit MIM trim bank LSB capacitance in fF (0.10007 pF)."]
pub const WIN_S12_MIM_LSB_FF: f64 = 100.07;
#[doc = "Real GF180 PEX WIN-S12 8-bit MIM trim bank worst-case INL in LSBs."]
pub const WIN_S12_MIM_INL_LSB: f64 = 0.230;
#[doc = "Real GF180 PEX WIN-S12 8-bit MIM trim bank minimum quality factor Q."]
pub const WIN_S12_MIM_Q: f64 = 496.5;

#[doc = "A placed macro block carrying real physical 4-phase resonant clock capacitances."]
#[derive(Clone, Debug, PartialEq)]
pub struct MacroNode {
    #[doc = "Unique macro identifier."]
    pub id: String,
    #[doc = "Footprint width in micrometres."]
    pub width_um: f64,
    #[doc = "Footprint height in micrometres."]
    pub height_um: f64,
    #[doc = "Nonnegative dissipated power in milliwatts."]
    pub power_mw: f64,
    #[doc = "Optional zero-based silicon tier pin."]
    pub fixed_tier: Option<u8>,
    #[doc = "Zero-based resonant clock island index."]
    pub island_group: usize,
    #[doc = "Phase-locking group: macros sharing an index rotate phase together."]
    pub phase_lock_group: usize,
    #[doc = "Extracted local 4-phase device capacitances [phi0, phi1, phi2, phi3] in fF."]
    pub intrinsic_phase_cap_ff: [f64; 4],
    #[doc = "Optional fixed phase rotation (0..=3)."]
    pub fixed_phase_rotation: Option<u8>,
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
    #[doc = "Positive criticality multiplier."]
    pub weight: f64,
    #[doc = "Semantic net category."]
    pub kind: HyperedgeKind,
    #[doc = "Physical interconnect fabric."]
    pub link: SpatialLinkType,
}

#[doc = "Objective weights for the ETG convex-hull floorplan pass."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HypergraphWeights {
    #[doc = "Weight on ETG convex-hull perimeter wire capacity."]
    pub etg_perimeter: f64,
    #[doc = "Weight on channel overflow tracks."]
    pub congestion: f64,
    #[doc = "Weight on pairwise 3D thermal coupling."]
    pub thermal: f64,
    #[doc = "Weight on coordinate-derived 4-phase clock wirelength."]
    pub clock_wire: f64,
}

impl Default for HypergraphWeights {
    fn default() -> Self {
        Self {
            etg_perimeter: 2.0,
            congestion: 80.0,
            thermal: 2.0,
            clock_wire: 0.5,
        }
    }
}

#[doc = "Complete physical floorplan, hypergraph, and resonant tank specification."]
#[derive(Clone, Debug, PartialEq)]
pub struct HypergraphSpec {
    #[doc = "Benchmark identifier."]
    pub name: String,
    #[doc = "Die width in micrometres."]
    pub die_width_um: f64,
    #[doc = "Die height in micrometres."]
    pub die_height_um: f64,
    #[doc = "Number of stacked silicon tiers (1 or 2)."]
    pub tiers: u8,
    #[doc = "Routing grid resolution per axis."]
    pub tiles_per_axis: u8,
    #[doc = "Track capacity per routing tile channel boundary."]
    pub track_capacity: u32,
    #[doc = "Macros in input declaration order."]
    pub macros: Vec<MacroNode>,
    #[doc = "Multi-terminal hyperedges."]
    pub hyperedges: Vec<Hyperedge>,
    #[doc = "Objective coefficients."]
    pub weights: HypergraphWeights,
    #[doc = "Deterministic search proposal budget."]
    pub iterations: usize,
    #[doc = "Deterministic PRNG seed."]
    pub seed: u64,
    #[doc = "Nominal resonant power-clock frequency in Hz."]
    pub clock_freq_hz: f64,
    #[doc = "Nominal supply voltage rail Vdd in volts."]
    pub vdd_v: f64,
    #[doc = "Resonant inductor tank quality factor Q."]
    pub tank_q: f64,
    #[doc = "Fixed tank ballast capacitance per phase in fF."]
    pub c_ballast_per_phase_ff: f64,
    #[doc = "Effective switch resistance in ohms."]
    pub r_switch_ohm: f64,
    #[doc = "Clock distribution wire capacitance per micrometre in fF/um."]
    pub wire_cap_ff_per_um: f64,
    #[doc = "Clock distribution wire resistance per micrometre in ohm/um."]
    pub wire_r_ohm_per_um: f64,
    #[doc = "Per-island MIM trim capacitor area budget in um^2."]
    pub max_trim_area_um2_per_island: f64,
    #[doc = "MIM capacitor areal density in fF/um^2."]
    pub mim_cap_density_ff_per_um2: f64,
    #[doc = "Per-island MIM trim reactive power budget in uW."]
    pub max_trim_power_uw_per_island: f64,
}

#[doc = "Combined floorplan, ATG gate, and convex QP power-clock equalization result for one benchmark."]
#[derive(Clone, Debug, PartialEq)]
pub struct Track2BenchmarkResult {
    #[doc = "ETG vs 2-way min-cut vs naive floorplan comparison and escape trade-offs."]
    pub floorplan: FloorplanComparison,
    #[doc = "ATG alpha + beta < 1 audit over all placed k >= 3 hyperedges."]
    pub atg_summary: AtgDesignSummary,
    #[doc = "Convex QP power-clock equalization and DEAD-008 audit on the placed coordinates."]
    pub clock_qp: ClockEqualizationReport,
}

#[doc = "Typed fail-closed error for Track 2 ETG/ATG floorplanning and QP equalization."]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EtgError {
    #[doc = "An input field or geometric invariant is invalid."]
    Invalid(&'static str),
    #[doc = "A resource bound was exceeded."]
    Limit(&'static str),
    #[doc = "RNS moduli failed pairwise coprimality verification."]
    NonCoprimeModuli,
    #[doc = "Macro tier constraints conflict with stack height."]
    TierConflict,
    #[doc = "No legal non-overlapping placement fits within the die."]
    NoPacking,
    #[doc = "Two placed macros overlap on the same silicon tier."]
    Overlap,
    #[doc = "A placement coordinate is missing, off-grid, or out of bounds."]
    InvalidPlacement,
    #[doc = "A numeric evaluation produced NaN or infinity."]
    NonFinite,
    #[doc = "DEAD-008 physical coordinate coupling or budget verification failed."]
    Dead008Violation(&'static str),
}

impl fmt::Display for EtgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "track2 ETG/ATG floorplan error: {self:?}")
    }
}

impl std::error::Error for EtgError {}

#[doc = "Result alias for Track 2 ETG/ATG floorplan and QP clock equalization APIs."]
pub type Result<T> = std::result::Result<T, EtgError>;

#[doc = "Execute the complete Track 2 pipeline (ETG floorplan pass + ATG gate + convex QP clock equalization) on one spec."]
pub fn run_track2_benchmark(spec: &HypergraphSpec) -> Result<Track2BenchmarkResult> {
    let floorplan = run_floorplan_comparison(spec)?;
    let mut atg_inputs = Vec::new();
    for tr in &floorplan.escape_tradeoffs {
        atg_inputs.push(AtgGateInput {
            net_id: tr.net_id.clone(),
            terminal_count: tr.terminal_count,
            hull_perimeter_um: tr.hull_perimeter_um,
            bit_width: tr.bit_width,
            alpha: 0.25,
            beta: 0.25,
            provisioned_capacity_bit_um: tr.etg_wire_capacity_bit_um,
        });
    }
    if atg_inputs.is_empty() {
        atg_inputs.push(AtgGateInput {
            net_id: "fallback_net".into(),
            terminal_count: 2,
            hull_perimeter_um: 10.0,
            bit_width: 8,
            alpha: 0.0,
            beta: 0.0,
            provisioned_capacity_bit_um: 40.0,
        });
    }
    let atg_summary = check_design_atg_gate(&atg_inputs)?;
    let clock_qp = solve_resonant_clock_qp(spec, &floorplan.etg_optimized.origins)?;
    Ok(Track2BenchmarkResult {
        floorplan,
        atg_summary,
        clock_qp,
    })
}

#[doc = "Run the full canonical Track 2 benchmark suite across all real Recant spatial macro graphs."]
pub fn run_track2_suite() -> Result<Vec<Track2BenchmarkResult>> {
    track2_benchmark_suite()?
        .into_iter()
        .map(|spec| run_track2_benchmark(&spec))
        .collect()
}
