//! The design points of the baselines: the ASAP7 library selection and
//! the physical-design targets, and the two clocking options of slice 2
//! (#109), ungated and clock-gated, both measured from the same flow. The
//! cores and their configurations are [`crate::core`].

/// The clock period: 2000 ps (500 MHz).
pub const PERIOD_PS: u32 = 2000;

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

/// Floorplan core utilization, percent (PicoRV32).
pub const UTILIZATION: u32 = 45;
/// Global placement target density (the ORFS ASAP7 default; PicoRV32).
pub const PLACE_DENSITY: f64 = 0.60;
/// CV32E40P's floorplan utilization, percent: at PicoRV32's 45 % its
/// detailed routing does not converge (tens of DRC markers left after
/// hours of stubborn-tile iterations), and at 30 % it still leaves
/// ~2 000 markers after its second iteration. At 25 % (27 % with the
/// repairs' cells) it reaches 0 in six iterations.
pub const CV32E40P_UTILIZATION: u32 = 25;
/// CV32E40P's placement padding, sites on each side of every cell (the
/// ORFS ASAP7 `CELL_PAD`).
pub const CV32E40P_CELL_PAD: u32 = 2;
/// CV32E40P's global placement target density: low, so that the
/// padded cells spread over the whole core area.
pub const CV32E40P_PLACE_DENSITY: f64 = 0.40;
/// Input and output delays, as a fraction of the period.
pub const IO_DELAY: f64 = 0.2;
/// The source latency of the clock that launches CV32E40P's inputs and
/// captures its outputs, ps: the instruction and data SRAMs, clocked from
/// a leaf of the same tree as the core, see the clock edge one insertion
/// delay late. On the
/// routed core the 2 469 flops' clock pins see it 266 to 302 ps after
/// the clock port, 287 ps on average (`clock_latency.rpt` has the
/// extremes of every clock pin, clock gates included); the SRAMs get
/// about the average. Without it the output delay is checked against an
/// ideal capture edge, and the prefetcher's branch-target adder to the
/// combinational `instr_addr` outputs (≈1 590 ps after the launch flop's
/// clock pin, at ABC's fastest mapping) misses 500 MHz by 106 to 153 ps.
/// The SRAMs' read data leaves them on the same late edge, so the input
/// delay is on it too (#1033): on the ideal edge the inputs had about
/// this much more time than the SRAMs give them.
pub const CV32E40P_SRAM_CLOCK_LATENCY_PS: u32 = 285;
/// The setup slack CV32E40P's timing repairs aim for, ps. Detailed
/// routing and extraction move the worst paths by up to about 50 ps from
/// their global-route estimate: repaired to 20 ps, the routed design
/// with the SRAM clock on its inputs (#1033) missed by 29.4 ps, and
/// repaired to 50 ps without the repair of slew on the global routes
/// ([`crate::pnr::script`]) it missed by 11.3 ps. With both the repairs
/// reach +36.9 ps after global routing and the routed design meets
/// +8.2 ps.
pub const CV32E40P_SETUP_MARGIN_PS: u32 = 50;
