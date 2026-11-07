//! The pipeline's shape, made from the measured datapath and #2 §6, not
//! written by hand:
//!
//! - **EX depth D** (cycles): the #20 prefix bit-slice's measured stages
//!   per bit (`stages`, `crates/recant-energy/data/lal2_datapath.tsv`; one
//!   2LAL stage is one tick) scaled by the stage-2 level count L = 7/4 to
//!   a 32-bit tree (`recant_energy::calibrate`, assumption `levels-7/4`),
//!   in cycles of [`TICKS`] ticks, rounded up. [SIM on I]
//! - **MEM**: the longest access sequence ([`crate::mem::MAX_TICKS`], 5
//!   ramps, #2 §6), in whole cycles.
//! - **Depth** P = IF + ID + D + MEM + WB cycles.
//! - **Threads N**: the barrel issues thread `cycle mod N`. A thread's next
//!   instruction reaches ID N + 1 cycles after its previous one was
//!   fetched; that one writes back at P − 1. ID must come strictly after
//!   WB (no bypass), so N ≥ P − 1 ([`Timing::min_threads`]): then no
//!   instruction can read a register its predecessor has yet to write
//!   (RAW), and no write can land before a predecessor's source copy is
//!   uncomputed (WAR), with no forwarding.

use recant_energy::calibrate::{SLICE_LEVELS, WORD_LEVELS};
use recant_energy::measured::Table;

use crate::mem::MAX_TICKS;

/// Ticks per clock cycle (the 8-phase clock, `recant_spice::clocks`).
pub const TICKS: u32 = recant_spice::clocks::TICKS as u32;

/// The pipeline's shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// EX sub-cycles, D.
    pub ex: u32,
    /// MEM cycles.
    pub mem: u32,
    /// Barrel threads, N.
    pub threads: usize,
}

impl Timing {
    /// The shape at clock pick `hz`, with the fewest threads that remove
    /// the hazards.
    pub fn at(hz: f64) -> Result<Timing, String> {
        let t = Table::parse(recant_energy::DATAPATH_TSV, "unit")?;
        let row = t.one(&[
            ("unit", "prefix"),
            ("clock_hz", &format!("{hz}")),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])?;
        let ticks = row.num("stages")? * WORD_LEVELS / SLICE_LEVELS;
        let ex = (ticks / f64::from(TICKS)).ceil() as u32;
        let mem = MAX_TICKS.div_ceil(TICKS);
        let mut timing = Timing {
            ex,
            mem,
            threads: 0,
        };
        timing.threads = timing.min_threads();
        Ok(timing)
    }

    /// P: the cycles from IF to WB of one instruction.
    pub fn depth(&self) -> u32 {
        self.ex + self.mem + 3
    }

    /// The fewest barrel threads with no hazard and no bypass: P − 1.
    pub fn min_threads(&self) -> usize {
        (self.depth() - 1) as usize
    }

    /// The ticks the MEM stage has.
    pub fn mem_ticks(&self) -> u32 {
        self.mem * TICKS
    }
}
