#![doc = "Exact region placement and bounded burst scheduling for Edition 2028."]

pub mod buffer;
pub(crate) mod partition;
mod report;
pub mod suite;

pub use partition::{advise_fusion, optimize};
pub use recant_mir::spatial::LinkKind as SpatialLink;
pub use report::{SpatialReport, SpatialRow};

/// Spatial regions distinguish the two ramp families and the resonant
/// preset even when they share a MIR instruction cost model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpatialDomain {
    /// Four-phase electrical logic.
    Lal2,
    /// Eight-phase electrical logic.
    S2Lal,
    /// Rotary traveling-wave oscillator.
    Rtwo,
    /// Photonic linear mesh.
    Optical,
}

impl SpatialDomain {
    /// Index order of both stage cost arrays and tie-breaking order.
    pub const ALL: [Self; 4] = [Self::Lal2, Self::S2Lal, Self::Rtwo, Self::Optical];

    /// Hard eligibility constraint for nonlinear and control stages.
    pub const ELECTRICAL: [Self; 3] = [Self::Lal2, Self::S2Lal, Self::Rtwo];

    /// Edition 2028 domain spelling.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lal2 => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::Optical => "optical",
        }
    }
}

/// Score of a complete batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objective {
    /// Total energy of all stages and transfers.
    MinEnergy,
    /// Total energy times the longest input-to-output path delay.
    MinEdp,
}

impl Objective {
    /// Stable report identifier.
    pub const fn name(self) -> &'static str {
        match self {
            Self::MinEnergy => "min_energy",
            Self::MinEdp => "min_edp",
        }
    }
}

/// One stage. Both cost arrays price an entire batch in domain order.
#[derive(Clone, Debug, PartialEq)]
pub struct StageNode {
    /// Unique graph identifier, independent of slice order.
    pub id: usize,
    /// Human-readable operation.
    pub name: String,
    /// Permitted implementations, supplied by the operation owner.
    pub eligible_domains: Vec<SpatialDomain>,
    /// Computation energy in pJ.
    pub stage_energy_pj: [f64; 4],
    /// Computation latency in ps.
    pub stage_latency_ps: [f64; 4],
    /// Number of words available per output port.
    pub words_out: u32,
}

/// Directed batch dependency. Equal endpoint domains fuse without a link.
#[derive(Clone, Debug, PartialEq)]
pub struct DataflowEdge {
    /// Producing stage ID.
    pub src_stage: usize,
    /// Consuming stage ID.
    pub dst_stage: usize,
    /// Transmitted words, at most the source port width.
    pub words_per_batch: u32,
    /// Permitted media if cut. Offer wire only for synchronous endpoints.
    /// Electrical pairs use wire, bonds or SerDes. Mixed pairs use WDM.
    pub allowed_links: Vec<SpatialLink>,
}

/// Transmission energy scales with volume. Delay is a batch latency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransferCost {
    /// Energy per word in pJ.
    pub pj_per_word: f64,
    /// Delay in ps.
    pub latency_ps: f64,
}

/// Prices for one placement search.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkCosts {
    /// Physical medium only, in link order.
    pub links: [TransferCost; 4],
    /// Additional cost for each electrical/optical boundary, either direction.
    pub eoe: TransferCost,
}

/// A physical crossing. Uncut edges do not appear in the ledger.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// Index in the supplied edge slice.
    pub edge: usize,
    /// Realized medium.
    pub link: SpatialLink,
    /// Transport alone in pJ.
    pub link_pj: f64,
    /// Converter alone in pJ.
    pub eoe_pj: f64,
    /// Whether the endpoints differ in optical character, even at zero price.
    pub eoe: bool,
}

/// Optimal assignment for one objective. Connected stages in the same
/// domain constitute one region.
#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    /// Domain per stage, in input order.
    pub domains: Vec<SpatialDomain>,
    /// Crossings in edge order.
    pub cuts: Vec<Cut>,
    /// Computation, transmission and conversion in pJ.
    pub energy_pj: f64,
    /// Critical path in ps, including links and converters.
    pub latency_ps: f64,
}

impl Partition {
    /// Number of electrical/optical boundaries.
    pub fn eoe_count(&self) -> usize {
        self.cuts.iter().filter(|cut| cut.eoe).count()
    }
}

/// Two constrained optima for one adjacent pair. Savings are split minus
/// fused across the entire graph, including any rerouted neighboring cuts.
#[derive(Clone, Debug, PartialEq)]
pub struct FusionAdvice {
    /// Optimal plan requiring equal endpoint domains.
    pub fused: Partition,
    /// Optimal plan requiring distinct endpoint domains.
    pub split: Partition,
    /// Signed change in conversion energy, pJ.
    pub eoe_saved_pj: f64,
    /// Signed change in physical transport energy, pJ.
    pub link_saved_pj: f64,
}
