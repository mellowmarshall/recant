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
    /// Context-cycles of live threads: each cycle, the threads with work
    /// left or an instruction in flight.
    pub live_contexts: u64,
    /// The idle intervals that ended: for each of the N contexts, each
    /// run of consecutive cycles in which it had no live thread (a context
    /// with no thread loaded is idle every cycle), in cycles.
    pub idle_ended: Vec<u64>,
    /// Each context's idle run still open at the last cycle counted (0 if
    /// it was live then), by context.
    pub idle_open: Vec<u64>,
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

    /// Every idle interval of the run, ended or still open, in cycles:
    /// together they cover the N · cycles − live context-cycles.
    pub fn idle_intervals(&self) -> impl Iterator<Item = u64> + '_ {
        let open = self.idle_open.iter().filter(|n| **n > 0);
        self.idle_ended.iter().chain(open).copied()
    }

    /// Count one cycle of the N contexts, `live[t]` whether context `t`
    /// had a live thread in it.
    pub fn count_idle(&mut self, live: &[bool]) {
        self.idle_open.resize(live.len(), 0);
        for (run, &l) in self.idle_open.iter_mut().zip(live) {
            match l {
                false => *run += 1,
                true if *run > 0 => self.idle_ended.push(std::mem::take(run)),
                true => {}
            }
        }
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

/// The bits a run holds, by kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bits {
    /// The stage latches (IF/ID and every later stage), held every cycle.
    pub latches: u64,
    /// One thread context's architectural bits.
    pub context: u64,
    /// The contexts the core has (N).
    pub contexts: u64,
    /// The data banks' live words (each thread's `touched` words), in bits.
    pub mem: u64,
    /// One copy of the program's IMEM words, in bits: not held (IMEM is
    /// taken as an unclocked ROM), priced apart if it were.
    pub imem: u64,
}

impl Bits {
    /// The bits of a core of shape `t` running programs of `nregs`
    /// registers and `prog_words` words whose threads reached `touched`
    /// data words each.
    pub fn of(t: &Timing, nregs: usize, touched: &[usize], prog_words: usize) -> Bits {
        let stages = u64::from(t.depth() - 1);
        Bits {
            latches: IF_LATCH_BITS + stages * STAGE_LATCH_BITS,
            context: thread_bits(nregs),
            contexts: t.threads as u64,
            mem: touched.iter().map(|w| *w as u64 * 32).sum(),
            imem: prog_words as u64 * 32,
        }
    }

    /// The core's bits held every cycle when every context is held (2LAL
    /// clocks every held bit each cycle): N contexts and the latches.
    pub fn core(&self) -> u64 {
        self.latches + self.contexts * self.context
    }
}
