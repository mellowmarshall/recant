#![doc = "Track 2: ETG/ATG k-way convex-hull perimeter hypergraph floorplan pass and projected-gradient / active-set convex QP resonant power-clock capacitance equalization."]

pub mod atg;
pub mod chain_graphs;
pub mod clock_extract;
pub mod escape;
mod fm_partition;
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
    ADDER4_CHAIN, BCAST_MUX4_CHAIN, BUTTERFLY4_CHAIN, adder4_macro_graph, bcast_mux4_macro_graph,
    butterfly4_macro_graph, from_lal2_chain, verify_chain_rotations,
};
pub use clock_extract::{
    ClockEqualizationMethod, Dead008Audit, IslandClockMetrics, verify_dead008,
};
pub use escape::{
    CopyGateTech, EscapeContext, EscapeMetrics, EscapeMode, EscapeSuiteSummary, EscapeTradeoff,
    analyze_escape_tradeoff, summarize_escape_tradeoffs,
};
pub use graphs::{
    from_spatial_floorplan_spec, hybrid_3d_8_hypergraph, r4lal_multi_copy_islands,
    systolic_4x4_r4lal, systolic_8x8_r4lal, track2_benchmark_suite,
};
pub use grid_eval::{
    BlindspotNet, HypergraphMetrics, HypergraphPlacement, evaluate_placement, verify_placement,
};
pub use hull::{
    Point2D, convex_hull, etg_wire_capacity_bit_um, hpwl_bit_um, hull_perimeter,
    single_axis_span_bit_um,
};
pub use pass::{FloorplanComparison, run_floorplan_comparison};
pub use qp_clock::{ClockEqualizationReport, solve_resonant_clock_qp};
pub use qp_kkt::{
    KktCertificate, MimTrimBank, project_bounded_budget_4, project_simplex_4, solve_trim_qp_exact,
};
pub use report::{Track2Report, render_track2_report};

#[doc = "Maximum macro count supported in one ETG floorplan instance."]
pub const MAX_MACROS: usize = 256;
#[doc = "Maximum hyperedge count supported in one ETG floorplan instance."]
pub const MAX_HYPEREDGES: usize = 512;
#[doc = "Maximum stacked silicon tiers."]
pub const MAX_TIERS: u8 = 2;
#[doc = "Maximum search proposal iterations accepted by the floorplan pass."]
pub const MAX_ITERATIONS: usize = 16_384;

#[doc = "Configurable GF180 silicon PEX benchmark parameters (WIN-S02, WIN-S10, WIN-S11, WIN-S12)."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiliconBenchmarks {
    #[doc = "WIN-S10 negative-trough (-150 mV) reversible XOR/copy gate energy in fJ/op."]
    pub win_s10_copy_fj_per_op: f64,
    #[doc = "WIN-S10 adiabatic charge-recovery efficiency fraction."]
    pub win_s10_recovery: f64,
    #[doc = "WIN-S02 standard 0 V-trough PEX XOR2 copy gate energy in fJ/op."]
    pub win_s02_copy_fj_per_op: f64,
    #[doc = "WIN-S11 tightened 3-PE MAC row energy in fJ/MAC (R4LAL_2S_MAC_ROW_HIER_V2)."]
    pub win_s11_mac_row_fj: f64,
    #[doc = "WIN-S11 cross-PE abutment wire capacitance in fF."]
    pub win_s11_abutment_cap_ff: f64,
    #[doc = "WIN-S11 tightened 3-PE MAC row area in um^2."]
    pub win_s11_row_area_um2: f64,
    #[doc = "WIN-S12 8-bit non-clipping MIM trim bank LSB capacitance in fF (MIM_TRIM_8B: 0.10007 pF)."]
    pub win_s12_mim_lsb_ff: f64,
    #[doc = "WIN-S12 8-bit MIM trim bank worst-case INL in LSBs."]
    pub win_s12_mim_inl_lsb: f64,
    #[doc = "WIN-S12 8-bit MIM trim bank minimum quality factor Q."]
    pub win_s12_mim_q: f64,
}

impl Default for SiliconBenchmarks {
    fn default() -> Self {
        Self {
            win_s10_copy_fj_per_op: 1.070,
            win_s10_recovery: 0.99504,
            win_s02_copy_fj_per_op: 3.59,
            win_s11_mac_row_fj: 63.60,
            win_s11_abutment_cap_ff: 24.84,
            win_s11_row_area_um2: 31_548.0,
            win_s12_mim_lsb_ff: 100.07,
            win_s12_mim_inl_lsb: 0.230,
            win_s12_mim_q: 496.5,
        }
    }
}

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

#[doc = "Complete physical floorplan, hypergraph, ATG design gate, and resonant tank specification."]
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
    #[doc = "Deterministic search proposal budget (1..=MAX_ITERATIONS)."]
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
    #[doc = "Design quantization specification checked by the integrated ATG gate."]
    pub atg_quant: QuantizationSpec,
    #[doc = "Design RNS modular truncation specification checked by the integrated ATG gate."]
    pub atg_rns: RnsModuli,
    #[doc = "Configurable measured silicon PEX benchmark parameters."]
    pub silicon: SiliconBenchmarks,
}

#[doc = "Combined floorplan, independent ATG gate, and convex QP power-clock equalization result."]
#[derive(Clone, Debug, PartialEq)]
pub struct Track2BenchmarkResult {
    #[doc = "ETG vs 2D FM min-cut vs naive floorplan comparison and escape trade-offs."]
    pub floorplan: FloorplanComparison,
    #[doc = "ATG alpha + beta < 1 audit driven by independent physical tile-channel track availability."]
    pub atg_summary: AtgDesignSummary,
    #[doc = "Convex QP power-clock equalization and DEAD-008 audits on the placed coordinates."]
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
    #[doc = "DEAD-008 physical coordinate coupling, metric integrity, or budget verification failed."]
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

#[doc = "Execute the complete Track 2 pipeline (ETG floorplan pass + independent ATG channel gate + convex QP clock equalization)."]
pub fn run_track2_benchmark(spec: &HypergraphSpec) -> Result<Track2BenchmarkResult> {
    if spec.hyperedges.is_empty() {
        return Err(EtgError::Invalid("no_hyperedges_for_atg"));
    }
    let floorplan = run_floorplan_comparison(spec)?;
    let alpha = spec.atg_quant.alpha()?;
    let beta = spec.atg_rns.beta()?;
    let opt = &floorplan.etg_optimized;
    let mut atg_inputs = Vec::with_capacity(spec.hyperedges.len());
    for (idx, he) in spec.hyperedges.iter().enumerate() {
        let mut pts = Vec::with_capacity(he.terminals.len());
        for tid in &he.terminals {
            let m = spec
                .macros
                .iter()
                .find(|x| &x.id == tid)
                .ok_or(EtgError::Invalid("terminal"))?;
            let o = opt.origins.get(tid).ok_or(EtgError::InvalidPlacement)?;
            pts.push(Point2D::new(
                o.x_um + 0.5 * m.width_um,
                o.y_um + 0.5 * m.height_um,
            ));
        }
        let perim = hull_perimeter(&pts)?;
        let peak_demand = opt.net_peak_demand_tracks[idx].max(1);
        let avail_ratio = (f64::from(spec.track_capacity) / f64::from(peak_demand)).min(1.0);
        let provisioned = 0.5 * perim * f64::from(he.bit_width) * avail_ratio;
        atg_inputs.push(AtgGateInput {
            net_id: he.id.clone(),
            terminal_count: he.terminals.len(),
            hull_perimeter_um: perim,
            bit_width: he.bit_width,
            alpha,
            beta,
            provisioned_capacity_bit_um: provisioned,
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
