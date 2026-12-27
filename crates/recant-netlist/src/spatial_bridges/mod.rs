#![doc = "Bounded, reversible dual-clock bridges. Reset both domains together.
Change direction only after both synchronized pointers have settled at empty
and one more sending edge has cleared the bank. Hold direction constant through
each drain. Reset after a fault.
The caller retains received words and presents them last first for reversal.
In reverse the destination sends and the source receives. The sending domain
owns send_valid and the input rails. The receiving domain owns recv_ready,
the link monitors and commit_req. Sample q on accepted && !bad before its
rising edge. A successful external commit locks reversal until reset."]

mod report;
mod sim;
mod spice;
mod tb;
mod verilog;
mod verilog_lint;

pub use report::{BridgeReport, run_suite, suite_specs};
pub use sim::{BridgeRun, Simulation, simulate_bridge};

#[doc = "Maximum slots per direction."]
pub const MAX_DEPTH: usize = 64;
#[doc = "Maximum payload width."]
pub const MAX_WORD_BITS: usize = 64;
#[doc = "Maximum designs in a report."]
pub const MAX_BRIDGES: usize = 32;
#[doc = "Maximum distinct rising-edge times per simulation."]
pub const MAX_SIM_CYCLES: usize = 2_048;

#[doc = "Physical framing and interconnect."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BridgeFabric {
    #[doc = "Parallel electrical pairs."]
    Wire,
    #[doc = "Guarded vertical pads."]
    HybridBond,
    #[doc = "One pair per beat followed by odd parity."]
    SerDes,
    #[doc = "Interleaved optical wavelengths and a parity channel."]
    Wdm,
}

impl BridgeFabric {
    #[doc = "Stable matrix order."]
    pub const ALL: [Self; 4] = [Self::Wire, Self::HybridBond, Self::SerDes, Self::Wdm];

    fn link(self) -> crate::spatial_bridge::BridgeLinkKind {
        use crate::spatial_bridge::BridgeLinkKind::*;
        match self {
            Self::Wire => SyncWire,
            Self::HybridBond => HybridBond,
            Self::SerDes => SerDes,
            Self::Wdm => OpticalWdm,
        }
    }

    #[doc = "Canonical fabric name."]
    pub fn name(self) -> &'static str {
        self.link().as_str()
    }
}

#[doc = "Relative edge rates. Both clocks start with an edge at time zero."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClockRatio {
    #[doc = "Source edges per common interval."]
    pub src_ticks: u16,
    #[doc = "Destination edges per common interval."]
    pub dst_ticks: u16,
}

#[doc = "Static shape and external clocks."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BridgeSpec {
    #[doc = "Physical transport."]
    pub fabric: BridgeFabric,
    #[doc = "Power of two including a single-slot mailbox."]
    pub depth: usize,
    #[doc = "Payload bits, excluding parity."]
    pub word_bits: usize,
    #[doc = "Rates used by the bench and simulator."]
    pub ratio: ClockRatio,
}

impl BridgeSpec {
    fn validate(self) -> Result<()> {
        if !self.depth.is_power_of_two() || self.depth > MAX_DEPTH {
            return Err(BridgeError::Depth);
        }
        if !(1..=MAX_WORD_BITS).contains(&self.word_bits) {
            return Err(BridgeError::Width);
        }
        if self.ratio.src_ticks == 0 || self.ratio.dst_ticks == 0 {
            return Err(BridgeError::Clock);
        }
        Ok(())
    }

    fn mask(self) -> u64 {
        u64::MAX >> (64 - self.word_bits)
    }

    #[doc = "Unique module name and export stem."]
    pub fn name(self) -> String {
        format!(
            "recant_cdc_{}_w{}_d{}_{}_{}",
            self.fabric.name(),
            self.word_bits,
            self.depth,
            self.ratio.src_ticks,
            self.ratio.dst_ticks
        )
    }
}

#[doc = "A single corruption at the first receiving transaction."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BridgeFault {
    #[doc = "Both rails low."]
    SpacerStuck,
    #[doc = "Both rails high."]
    ShortFault,
    #[doc = "Invert the check bit."]
    ParityBitFlip,
    #[doc = "Present more visible words than physical slots."]
    CreditOverflow,
    #[doc = "Present a spacer with an otherwise admissible commit."]
    CommitWithFault,
}

impl BridgeFault {
    #[doc = "Stable fault matrix order."]
    pub const ALL: [Self; 5] = [
        Self::SpacerStuck,
        Self::ShortFault,
        Self::ParityBitFlip,
        Self::CreditOverflow,
        Self::CommitWithFault,
    ];
}

#[doc = "Validation, structural and execution errors."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    #[doc = "Invalid slot count."]
    Depth,
    #[doc = "Invalid payload width."]
    Width,
    #[doc = "A clock cannot advance."]
    Clock,
    #[doc = "Empty, duplicate or oversized design set."]
    Suite,
    #[doc = "Invalid or exhausted execution budget."]
    Cycles,
    #[doc = "Empty, oversized or out-of-range stimulus."]
    Stimulus,
    #[doc = "A transfer crossed the commit horizon."]
    Locked,
    #[doc = "A circuit failed a structural check."]
    Structure(&'static str),
    #[doc = "The reference machine violated an invariant."]
    Invariant(&'static str),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial bridge {self:?}")
    }
}

impl std::error::Error for BridgeError {}

type Result<T> = std::result::Result<T, BridgeError>;

#[doc = "Structural counts for the emitted circuit."]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeCounts {
    #[doc = "Instantiated transmission gates in the SPICE datapath."]
    pub gates: usize,
    #[doc = "Expanded MOSFETs in the SPICE datapath."]
    pub transistors: usize,
    #[doc = "Expanded SPICE primitive elements including MOSFETs."]
    pub elements: usize,
    #[doc = "Declared RTL state bits, including both storage banks."]
    pub flip_flops: usize,
}

#[doc = "Standalone artifacts for one validated specification."]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeBundle {
    #[doc = "Source parameters."]
    pub spec: BridgeSpec,
    #[doc = "Synthesizable Verilog-2001."]
    pub verilog: String,
    #[doc = "Self-checking Verilog-2001 bench."]
    pub testbench: String,
    #[doc = "Clocked physical datapath."]
    pub spice: String,
    #[doc = "Structural accounting."]
    pub counts: BridgeCounts,
}

#[doc = "Lower and structurally verify both representations."]
pub fn compile_bridge(spec: &BridgeSpec) -> Result<BridgeBundle> {
    spec.validate()?;
    let bundle = BridgeBundle {
        spec: *spec,
        verilog: verilog::emit(*spec),
        testbench: tb::emit(*spec),
        spice: spice::emit(*spec),
        counts: spice::counts(*spec),
    };
    lint_bridge(&bundle)?;
    Ok(bundle)
}

#[doc = "Recheck structure, counts, bindings and model values against the source."]
pub fn lint_bridge(bundle: &BridgeBundle) -> Result<()> {
    let s = bundle.spec;
    s.validate()?;
    verilog_lint::check(bundle)?;
    spice::check(bundle)?;
    if bundle.testbench != tb::emit(s) || bundle.counts != spice::counts(s) {
        return Err(BridgeError::Structure("bench or counts"));
    }
    Ok(())
}
