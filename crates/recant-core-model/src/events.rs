//! The event counts of a run, the inputs of the energy ledger
//! ([`crate::energy`]), and the bits the core holds every cycle.

use crate::timing::Timing;
use crate::uop::Class;

/// What a run did, counted cycle by cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Events {
    /// Clock cycles.
    pub cycles: u64,
    /// IF: IMEM word reads.
    pub fetches: u64,
    /// ID: words decoded (a trapped one included).
    pub decodes: u64,
    /// Branches and come-froms resolved in ID.
    pub resolves: u64,
    /// EX sub-cycles holding an instruction, by [`Class`] (D per
    /// instruction; Control instructions pass EX with no operation).
    pub ex_subcycles: [u64; 6],
    /// Instructions through EX, by [`Class`]: one datapath pass each,
    /// except Control.
    pub passes: [u64; 6],
    /// MEM accesses (EXCH, MXOR).
    pub mem_accesses: u64,
    /// MEM ticks (ramps) of those accesses.
    pub mem_ticks: u64,
    /// WB un-decodes from the carried instruction bits.
    pub unfetch_carried: u64,
    /// WB un-decodes from a second IMEM read (the fallback).
    pub imem_rereads: u64,
    /// Instructions retired.
    pub retired: u64,
    /// Instructions that trapped (at IF or ID).
    pub traps: u64,
    /// Stage-cycles holding an instruction (IF to WB).
    pub occupied: u64,
}

impl Events {
    /// The datapath passes (every class but Control).
    pub fn data_passes(&self) -> u64 {
        Class::ALL
            .iter()
            .filter(|c| **c != Class::Control)
            .map(|c| self.passes[c.index()])
            .sum()
    }
}

/// The width of the IF/ID latch: the word and its PC. [I] (this model's
/// latches)
pub const IF_LATCH_BITS: u64 = 2 * 32;

/// The width of each later stage latch: the word, the PC, three operand
/// copies and two results. [I] (this model's latches)
pub const STAGE_LATCH_BITS: u64 = 7 * 32;

/// The architectural bits of one thread with `nregs` registers: r1..
/// (32 bits each, r0 is not stored), their park flags (2 bits), PC, BR and
/// DIR.
pub fn thread_bits(nregs: usize) -> u64 {
    let regs = nregs.saturating_sub(1) as u64;
    regs * 32 + regs * 2 + 32 + 32 + 1
}

/// The bits the core holds every cycle (2LAL clocks every held bit each
/// cycle): `threads` contexts of `nregs` registers and the stage latches.
/// Data memory is counted apart ([`mem_bits`]).
pub fn core_bits(t: &Timing, nregs: usize) -> u64 {
    let stages = u64::from(t.depth() - 1);
    t.threads as u64 * thread_bits(nregs) + IF_LATCH_BITS + stages * STAGE_LATCH_BITS
}

/// The data-memory bits of banks holding `words` live words each (the
/// words a run reaches, `Thread::touched`: a bank's other words hold no
/// live data and are left out, as a domain stop would).
pub fn mem_bits(words: &[usize]) -> u64 {
    words.iter().map(|w| *w as u64 * 32).sum()
}
