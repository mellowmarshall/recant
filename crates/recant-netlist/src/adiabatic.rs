#![doc = "Dual-rail 4-phase adiabatic CMOS (2LAL/S2LAL) netlist types, transistor models, and fail-closed limits."]

pub use crate::adiabatic_error::AdiabaticError;

#[doc = "Fail-closed maximum number of pipeline stages allowed in an adiabatic netlist."]
pub const MAX_STAGES: usize = 16_384;

#[doc = "Fail-closed maximum number of adiabatic cells allowed in an adiabatic netlist."]
pub const MAX_CELLS: usize = 250_000;

#[doc = "Fail-closed maximum number of dual-rail wires allowed in an adiabatic netlist."]
pub const MAX_WIRES: usize = 500_000;

#[doc = "Adiabatic dual-rail CMOS logic family."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdiabaticFamily {
    #[doc = "2-wire dual-rail 2LAL transmission-gate adiabatic CMOS with helper clamps."]
    Lal2,
    #[doc = "Split-level static dual-rail S2LAL adiabatic CMOS with mirrored hold networks."]
    S2lal,
}

impl AdiabaticFamily {
    #[doc = "Both supported adiabatic CMOS families."]
    pub const ALL: [Self; 2] = [Self::Lal2, Self::S2lal];

    #[doc = "Canonical family display name."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lal2 => "2LAL",
            Self::S2lal => "S2LAL",
        }
    }

    #[doc = "Lowercase SPICE cell library prefix for this family."]
    pub const fn cell_prefix(self) -> &'static str {
        match self {
            Self::Lal2 => "lal2",
            Self::S2lal => "s2lal",
        }
    }
}

#[doc = "4-phase adiabatic trapezoidal clock phase (`Phi0` through `Phi3`)."]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ClockPhase {
    #[doc = "Clock phase 0 (primary inputs enter at stage 0 on `Phi0`)."]
    Phi0 = 0,
    #[doc = "Clock phase 1."]
    Phi1 = 1,
    #[doc = "Clock phase 2."]
    Phi2 = 2,
    #[doc = "Clock phase 3."]
    Phi3 = 3,
}

impl ClockPhase {
    #[doc = "All four adiabatic clock phases in cyclic order."]
    pub const ALL: [Self; 4] = [Self::Phi0, Self::Phi1, Self::Phi2, Self::Phi3];

    #[doc = "Clock phase assigned to pipeline stage `stage` (`stage % 4`)."]
    pub const fn from_stage(stage: usize) -> Self {
        match stage & 3 {
            0 => Self::Phi0,
            1 => Self::Phi1,
            2 => Self::Phi2,
            _ => Self::Phi3,
        }
    }

    #[doc = "Zero-based phase index (`0..=3`)."]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[doc = "Immediate succeeding clock phase (`(phase + 1) % 4`)."]
    pub const fn next(self) -> Self {
        Self::from_stage(self.index() + 1)
    }

    #[doc = "Immediate preceding clock phase (`(phase + 3) % 4`)."]
    pub const fn prev(self) -> Self {
        Self::from_stage(self.index() + 3)
    }

    #[doc = "SPICE clock pin name (`phi0`..`phi3`)."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Phi0 => "phi0",
            Self::Phi1 => "phi1",
            Self::Phi2 => "phi2",
            Self::Phi3 => "phi3",
        }
    }
}

#[doc = "Physical single-rail net identifier within a dual-rail signal pair."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RailId(pub usize);

#[doc = "Logical dual-rail wire identifier within an `AdiabaticNetlist`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WireId(pub usize);

#[doc = "Unique cell instance identifier within an `AdiabaticNetlist`."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellId(pub usize);

#[doc = "A phase-tagged dual-rail signal wire with complementary physical rails `(q, qb)`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DualRailWire {
    #[doc = "Dense wire index matching its position in `AdiabaticNetlist::wires`."]
    pub id: WireId,
    #[doc = "True (active-high) physical rail identifier."]
    pub q: RailId,
    #[doc = "Complementary physical rail identifier."]
    pub qb: RailId,
    #[doc = "Pipeline stage index at which this wire is valid (`0` for primary inputs)."]
    pub stage: usize,
    #[doc = "4-phase clock tag (`ClockPhase::from_stage(stage)`)."]
    pub phase: ClockPhase,
    #[doc = "True when this wire carries an ancilla or internal scratch signal."]
    pub is_ancilla: bool,
}

#[doc = "Standard dual-rail adiabatic CMOS cell primitive kind."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdiabaticCellKind {
    #[doc = "Dual-rail 1-stage adiabatic buffer advancing a wire by one clock phase."]
    Buffer,
    #[doc = "Dual-rail inverter implemented as a zero-transistor rail swap `(q, qb) -> (qb, q)`."]
    Inv,
    #[doc = "Dual-rail transmission-gate AND/OR cell (`q = a & b`, `qb = !a | !b`)."]
    AndOr,
    #[doc = "Dual-rail transmission-gate NAND/NOR cell (`q = !a | !b`, `qb = a & b`)."]
    NandNor,
    #[doc = "Dual-rail pass-gate XOR/XNOR cell (`q = a ^ b`, `qb = !(a ^ b)`)."]
    XorXnor,
    #[doc = "Dual-rail 2:1 multiplexer (`q = s ? x : y`, `qb = !(s ? x : y)`)."]
    Mux2,
    #[doc = "Dual-rail Fredkin controlled-swap (`(c, a, b) -> (c, c ? b : a, c ? a : b)`)."]
    Fredkin,
}

impl AdiabaticCellKind {
    #[doc = "Number of dual-rail input wires consumed by this cell kind."]
    pub const fn input_arity(self) -> usize {
        match self {
            Self::Buffer | Self::Inv => 1,
            Self::AndOr | Self::NandNor | Self::XorXnor => 2,
            Self::Mux2 | Self::Fredkin => 3,
        }
    }

    #[doc = "Number of dual-rail output wires driven by this cell kind."]
    pub const fn output_arity(self) -> usize {
        match self {
            Self::Fredkin => 3,
            Self::Buffer | Self::Inv | Self::AndOr | Self::NandNor | Self::XorXnor | Self::Mux2 => {
                1
            }
        }
    }

    #[doc = "Exact MOSFET count for this cell kind in `family` (`Inv` rail swap is 0 transistors)."]
    pub const fn transistor_count(self, family: AdiabaticFamily) -> u64 {
        match (self, family) {
            (Self::Inv, _) => 0,
            (Self::Buffer, AdiabaticFamily::Lal2) => 8,
            (Self::Buffer, AdiabaticFamily::S2lal) => 12,
            (Self::AndOr | Self::NandNor, AdiabaticFamily::Lal2) => 19,
            (Self::AndOr | Self::NandNor, AdiabaticFamily::S2lal) => 30,
            (Self::XorXnor | Self::Mux2, AdiabaticFamily::Lal2) => 44,
            (Self::XorXnor | Self::Mux2, AdiabaticFamily::S2lal) => 72,
            (Self::Fredkin, AdiabaticFamily::Lal2) => 96,
            (Self::Fredkin, AdiabaticFamily::S2lal) => 156,
        }
    }

    #[doc = "Canonical SPICE subcircuit model name for this cell kind and family."]
    pub const fn spice_cell_name(self, family: AdiabaticFamily) -> &'static str {
        match (family, self) {
            (AdiabaticFamily::Lal2, Self::Buffer) => "lal2_buf",
            (AdiabaticFamily::Lal2, Self::Inv) => "lal2_inv",
            (AdiabaticFamily::Lal2, Self::AndOr) => "lal2_and_or",
            (AdiabaticFamily::Lal2, Self::NandNor) => "lal2_nand_nor",
            (AdiabaticFamily::Lal2, Self::XorXnor) => "lal2_xor_xnor",
            (AdiabaticFamily::Lal2, Self::Mux2) => "lal2_mux2",
            (AdiabaticFamily::Lal2, Self::Fredkin) => "lal2_fredkin",
            (AdiabaticFamily::S2lal, Self::Buffer) => "s2lal_buf",
            (AdiabaticFamily::S2lal, Self::Inv) => "s2lal_inv",
            (AdiabaticFamily::S2lal, Self::AndOr) => "s2lal_and_or",
            (AdiabaticFamily::S2lal, Self::NandNor) => "s2lal_nand_nor",
            (AdiabaticFamily::S2lal, Self::XorXnor) => "s2lal_xor_xnor",
            (AdiabaticFamily::S2lal, Self::Mux2) => "s2lal_mux2",
            (AdiabaticFamily::S2lal, Self::Fredkin) => "s2lal_fredkin",
        }
    }
}

#[doc = "An instantiated dual-rail adiabatic cell executing at a single pipeline stage."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdiabaticCell {
    #[doc = "Unique cell identifier."]
    pub id: CellId,
    #[doc = "Cell primitive kind."]
    pub kind: AdiabaticCellKind,
    #[doc = "Pipeline stage index (`>= 1`)."]
    pub stage: usize,
    #[doc = "Clock phase matching `ClockPhase::from_stage(stage)`."]
    pub phase: ClockPhase,
    #[doc = "Input dual-rail wires, each produced at `stage - 1`."]
    pub inputs: Vec<WireId>,
    #[doc = "Output dual-rail wires, each valid at `stage`."]
    pub outputs: Vec<WireId>,
}

#[doc = "One 4-phase clock stage containing all adiabatic cells clocked on `phase`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdiabaticStage {
    #[doc = "Zero-based pipeline stage index (`0` holds primary inputs and no active cells)."]
    pub index: usize,
    #[doc = "4-phase clock assigned to this stage (`ClockPhase::from_stage(index)`)."]
    pub phase: ClockPhase,
    #[doc = "Cells evaluated during this stage."]
    pub cells: Vec<AdiabaticCell>,
}

#[doc = "Exact per-kind cell count breakdown for an adiabatic netlist."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdiabaticCellCounts {
    #[doc = "Dual-rail `Buffer` cells."]
    pub buffer: u64,
    #[doc = "Zero-transistor rail-swap `Inv` cells."]
    pub inv: u64,
    #[doc = "Dual-rail `AndOr` cells."]
    pub and_or: u64,
    #[doc = "Dual-rail `NandNor` cells."]
    pub nand_nor: u64,
    #[doc = "Dual-rail `XorXnor` cells."]
    pub xor_xnor: u64,
    #[doc = "Dual-rail `Mux2` cells."]
    pub mux2: u64,
    #[doc = "Dual-rail `Fredkin` CSWAP cells."]
    pub fredkin: u64,
}

impl AdiabaticCellCounts {
    #[doc = "Total cells across all cell kinds."]
    pub const fn total(self) -> u64 {
        self.buffer
            + self.inv
            + self.and_or
            + self.nand_nor
            + self.xor_xnor
            + self.mux2
            + self.fredkin
    }

    pub(crate) fn record(&mut self, kind: AdiabaticCellKind) {
        match kind {
            AdiabaticCellKind::Buffer => self.buffer += 1,
            AdiabaticCellKind::Inv => self.inv += 1,
            AdiabaticCellKind::AndOr => self.and_or += 1,
            AdiabaticCellKind::NandNor => self.nand_nor += 1,
            AdiabaticCellKind::XorXnor => self.xor_xnor += 1,
            AdiabaticCellKind::Mux2 => self.mux2 += 1,
            AdiabaticCellKind::Fredkin => self.fredkin += 1,
        }
    }
}

#[doc = "Exact structural, transistor, and per-phase resource metrics for an `AdiabaticNetlist`."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdiabaticMetrics {
    #[doc = "Total stages including input stage 0."]
    pub stage_count: usize,
    #[doc = "Active clock-phase depth (`stage_count.saturating_sub(1)`)."]
    pub stage_depth: usize,
    #[doc = "Total phase-tagged dual-rail wires."]
    pub wire_count: usize,
    #[doc = "Total dual-rail wires tagged as ancilla or scratch signals."]
    pub ancilla_wires: usize,
    #[doc = "Total adiabatic cells across all stages."]
    pub cell_count: u64,
    #[doc = "Total inserted dual-rail `Buffer` cells."]
    pub buffer_count: u64,
    #[doc = "Total MOSFET count across all cells for the selected family."]
    pub transistor_count: u64,
    #[doc = "Cell count per 4-phase clock `[Phi0, Phi1, Phi2, Phi3]`."]
    pub phase_histogram: [u64; 4],
    #[doc = "Per-kind cell breakdown."]
    pub cell_counts: AdiabaticCellCounts,
}

#[doc = "A 4-phase pipelined dual-rail adiabatic CMOS netlist (2LAL or S2LAL)."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdiabaticNetlist {
    #[doc = "Top-level subcircuit identifier."]
    pub name: String,
    #[doc = "Adiabatic CMOS logic family (`Lal2` or `S2lal`)."]
    pub family: AdiabaticFamily,
    #[doc = "Store variable names in declaration order."]
    pub vars: Vec<String>,
    #[doc = "Word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Store variable indices constrained to start at 0."]
    pub zero_vars: Vec<usize>,
    #[doc = "All dual-rail wires indexed by `WireId`."]
    pub wires: Vec<DualRailWire>,
    #[doc = "Ordered 4-phase pipeline stages (`0..stage_count`)."]
    pub stages: Vec<AdiabaticStage>,
    #[doc = "Primary store input wires at stage 0 (`vars.len() * width`)."]
    pub inputs: Vec<WireId>,
    #[doc = "Primary store output wires at the terminal stage (`vars.len() * width`)."]
    pub outputs: Vec<WireId>,
    #[doc = "Internal scratch ancilla input wires at stage 0 (fixed to 0)."]
    pub scratch_inputs: Vec<WireId>,
    #[doc = "Internal scratch ancilla output wires at the terminal stage (0 on zero-garbage nets)."]
    pub scratch_outputs: Vec<WireId>,
    #[doc = "Stage-0 constant tie wires `(wire, logical_value)`."]
    pub const_wires: Vec<(WireId, bool)>,
    #[doc = "True when every scratch ancilla uncomputes cleanly to 0 with no irreversible erasure."]
    pub zero_garbage: bool,
    #[doc = "Exact structural, transistor, and per-phase metrics."]
    pub metrics: AdiabaticMetrics,
}

impl AdiabaticNetlist {
    #[doc = "Index of the terminal pipeline stage where all outputs become valid."]
    pub fn terminal_stage(&self) -> usize {
        self.stages.len().saturating_sub(1)
    }

    #[doc = "Bitmask covering the low `width` bits of a store word."]
    pub fn mask(&self) -> u32 {
        if self.width >= 32 {
            u32::MAX
        } else {
            (1u32 << self.width) - 1
        }
    }

    #[doc = "Look up dual-rail wire metadata by `WireId`."]
    pub fn wire(&self, id: WireId) -> Option<&DualRailWire> {
        self.wires.get(id.0)
    }
}
