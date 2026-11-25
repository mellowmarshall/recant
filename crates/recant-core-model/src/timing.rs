//! The pipeline's shape, made from 2LAL level counts and #2 §6, not
//! written by hand:
//!
//! - **EX depth D** (cycles): derived from 2LAL logic levels (`[I]`, one
//!   level is one tick as `recant_spice::lal2_chain` defines it; a cell
//!   count such as `lal2_datapath.tsv`'s `stages = 9` is not a depth):
//!   [`WORD_LEVELS`] (7 ticks for the 32-bit prefix adder, `assume
//!   levels-7/4`) plus [`EX_SELECT_LEVELS`] (2 ticks `[I]` for operand
//!   select and result select), in cycles of [`TICKS`] ticks, rounded up
//!   (`ceil(9 / 8) = 2`). The MAC and the shifter in [`crate::exec`] are
//!   not counted here.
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

use recant_energy::calibrate::{PICKS, WORD_LEVELS};

use crate::mem::MAX_TICKS;

/// Ticks per clock cycle (the 8-phase clock, `recant_spice::clocks`).
pub const TICKS: u32 = recant_spice::clocks::TICKS as u32;

/// `[I]` level allowance in EX beyond the 32-bit prefix adder: one level
/// for operand select (immediate / complement / direction) and one level
/// for result select.
pub const EX_SELECT_LEVELS: f64 = 2.0;

/// `[I]` total EX depth in 2LAL levels (ticks): [`WORD_LEVELS`] plus
/// [`EX_SELECT_LEVELS`]. The MAC and shifter are not counted.
pub const EX_LEVELS: f64 = WORD_LEVELS + EX_SELECT_LEVELS;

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
    /// the hazards. Refuses any frequency that is not in [`PICKS`].
    pub fn at(hz: f64) -> Result<Timing, String> {
        if !PICKS.iter().any(|&(pick_hz, ..)| pick_hz == hz) {
            return Err(format!("unknown clock pick {hz} Hz"));
        }
        let ex = (EX_LEVELS / f64::from(TICKS)).ceil() as u32;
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
