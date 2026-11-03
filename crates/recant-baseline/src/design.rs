//! The design points of Baseline A: the core's configuration, the ASAP7
//! library selection and the physical-design targets, and the two clocking
//! options of slice 2 (#109), ungated and clock-gated, both measured from
//! the same flow.

/// The clock period: 2000 ps (500 MHz).
pub const PERIOD_PS: u32 = 2000;

/// PicoRV32 parameters, RV32IM with the smallest reasonable options. The
/// rest keep their defaults: all 32 registers, dual-port register file,
/// two-stage shifter, sequential multiplier (`picorv32_pcpi_mul`) and
/// divider, no compressed ISA, no PCPI port, no IRQs. The counters are
/// off (the run counts instructions in simulation instead), and so are
/// the misalignment and illegal-instruction traps.
pub const CORE_PARAMS: [(&str, u32); 6] = [
    ("ENABLE_COUNTERS", 0),
    ("ENABLE_COUNTERS64", 0),
    ("CATCH_MISALIGN", 0),
    ("CATCH_ILLINSN", 0),
    ("ENABLE_MUL", 1),
    ("ENABLE_DIV", 1),
];

/// The top module.
pub const TOP: &str = "picorv32";

/// The ASAP7 7.5-track RVT libraries at the TT corner (0.7 V, 25 C), as
/// named in the ORFS platform's `lib/NLDM`; a `.gz` one is unpacked first.
pub const LIBS: [&str; 5] = [
    "asap7sc7p5t_AO_RVT_TT_nldm_211120.lib.gz",
    "asap7sc7p5t_INVBUF_RVT_TT_nldm_220122.lib.gz",
    "asap7sc7p5t_OA_RVT_TT_nldm_211120.lib.gz",
    "asap7sc7p5t_SIMPLE_RVT_TT_nldm_211120.lib.gz",
    "asap7sc7p5t_SEQ_RVT_TT_nldm_220123.lib",
];

/// The cells ORFS keeps out of ASAP7 designs (its `DONT_USE_CELLS`), plus
/// the x4 flop, the only one with a Q output, which yosys's `dfflibmap`
/// would otherwise choose for every flop. The clock-gated design allows
/// the integrated clock-gating cells ([`ICG_CELLS`]).
pub const DONT_USE: [&str; 5] = [
    "*x1p*_ASAP7*",
    "*xp*_ASAP7*",
    "SDF*",
    ICG_CELLS,
    "DFFHQx4_ASAP7_75t_R",
];

/// The ASAP7 integrated clock-gating cells (ICGx1, x2, ... : a latch on
/// the enable while the clock is low, ANDed with the clock;
/// `latch_posedge_precontrol` in the Liberty file).
pub const ICG_CELLS: &str = "ICG*";

/// The smallest group of flops (same clock, same enable) that gets its
/// own clock gate; smaller groups keep their enable multiplexers. A
/// choice, not a measured optimum: an ICG's clock pin toggles every cycle
/// like a flop's, so gating one or two flops saves little.
pub const ICG_MIN_FLOPS: u32 = 4;

/// How the flops are clocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gating {
    /// Every flop on the free-running clock; enables are multiplexers.
    Ungated,
    /// yosys `clockgate`: each group of at least [`ICG_MIN_FLOPS`] flops
    /// with the same enable gets an ICG cell, chosen from the flop Liberty
    /// file, and loses its enable multiplexer.
    Gated,
}

/// The design options, in report order.
pub const DESIGNS: [Gating; 2] = [Gating::Ungated, Gating::Gated];

impl Gating {
    /// The option's name (its work directory).
    pub fn name(self) -> &'static str {
        match self {
            Gating::Ungated => "ungated",
            Gating::Gated => "gated",
        }
    }

    /// The option named `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        DESIGNS.into_iter().find(|g| g.name() == name)
    }

    /// The dont-use list: [`DONT_USE`], without [`ICG_CELLS`] when gated.
    pub fn dont_use(self) -> Vec<&'static str> {
        DONT_USE
            .into_iter()
            .filter(|&c| self == Gating::Ungated || c != ICG_CELLS)
            .collect()
    }
}

/// Tie, buffer, tap and filler cells (the ORFS ASAP7 RVT choices).
pub const TIE_HI: &str = "TIEHIx1_ASAP7_75t_R";
/// Tie-low cell.
pub const TIE_LO: &str = "TIELOx1_ASAP7_75t_R";
/// The buffer `insbuf` uses.
pub const MIN_BUF: &str = "BUFx2_ASAP7_75t_R";
/// Tap and end-cap cell.
pub const TAP_CELL: &str = "TAPCELL_ASAP7_75t_R";
/// Filler and decap cells, which carry no logic.
pub const FILL_CELLS: [&str; 7] = [
    "FILLERxp5_ASAP7_75t_R",
    "FILLER_ASAP7_75t_R",
    "DECAPx1_ASAP7_75t_R",
    "DECAPx2_ASAP7_75t_R",
    "DECAPx4_ASAP7_75t_R",
    "DECAPx6_ASAP7_75t_R",
    "DECAPx10_ASAP7_75t_R",
];

/// Floorplan core utilization, percent.
pub const UTILIZATION: u32 = 45;
/// Global placement target density (the ORFS ASAP7 default).
pub const PLACE_DENSITY: f64 = 0.60;
/// Input and output delays, as a fraction of the period.
pub const IO_DELAY: f64 = 0.2;
