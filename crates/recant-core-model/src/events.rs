//! The event counts of a run, the inputs of the energy ledger
//! ([`crate::energy`]), and the bits the core holds every cycle.

use recant_emu::encoding::decode as decode_word;
use recant_emu::isa::Instr;
use recant_energy::WORD_BITS;

use crate::front::Front;
use crate::timing::Timing;
use crate::uop::{Class, Uop};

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
    /// MEM accesses (EXCH, MXOR) of the data banks: every access but the
    /// ROM reads.
    pub mem_accesses: u64,
    /// ROM word reads: the MXORs from the read-only region (#392,
    /// [`crate::mem::Rom`]), apart from `mem_accesses`.
    pub rom_reads: u64,
    /// MEM ticks (ramps) of every access, the ROM reads' included.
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
    /// The released intervals that ended: for each of the N contexts, each
    /// run of consecutive cycles in which it had no live thread and its
    /// state was released (no thread loaded, or the host took its result
    /// and has not loaded or restarted it: `Core::take`), in cycles.
    pub released_ended: Vec<u64>,
    /// Bundles issued (dual issue, #404): slots that issued two
    /// instructions. Issue slots used are `retired − bundles` (traps aside).
    pub bundles: u64,
    /// Second words fetched and not issued: the pair failed the rule or a
    /// limit, the first trapped, or the second trapped in ID (decoded, it
    /// stops the thread after the first). IMEM reads counted in `fetches`.
    pub unpaired: u64,
    /// Each context's released run still open at the last cycle counted
    /// (0 if it was not released then), by context.
    pub released_open: Vec<u64>,
    /// Operand reads in ID (#410): the registers each decoded word names,
    /// read by gate coupling before its checks.
    pub id_reads: u64,
    /// Source uncomputes in WB (#2 §6 invariant 3): each retired
    /// instruction's read-only operands.
    pub wb_uncomputes: u64,
    /// Register writes in WB: each retired instruction's write targets.
    pub rf_writes: u64,
}

impl Events {
    /// Count one decode of `word` (a trapped one included) and its operand
    /// reads.
    pub fn count_decode(&mut self, word: u32) {
        self.count_decode_instr(decode_word(word));
    }

    pub(crate) fn count_decode_instr(&mut self, i: Instr) {
        self.decodes += 1;
        self.id_reads += i.operands().len() as u64;
    }

    /// Count one retired instruction `u`, its uncomputes and its writes.
    pub fn count_retire(&mut self, u: &Uop) {
        self.retired += 1;
        self.wb_uncomputes += u.reads.len() as u64;
        self.rf_writes += u.writes.len() as u64;
    }

    /// The share of retired instructions issued in a bundle (dual issue);
    /// 0 when nothing retired.
    pub fn pairing_rate(&self) -> f64 {
        match self.retired {
            0 => 0.0,
            n => 2.0 * self.bundles as f64 / n as f64,
        }
    }

    /// Instructions per issue slot used: 1 with single issue (or nothing
    /// retired), up to 2.
    pub fn per_slot(&self) -> f64 {
        match self.bundles {
            0 => 1.0,
            b => self.retired as f64 / (self.retired - b) as f64,
        }
    }

    /// The datapath passes (every class but Control).
    pub fn data_passes(&self) -> u64 {
        Class::ALL
            .iter()
            .filter(|c| **c != Class::Control)
            .map(|c| self.passes[c.index()])
            .sum()
    }

    /// Every released interval of the run, ended or still open, in
    /// cycles: a part of the N · cycles − live idle context-cycles.
    pub fn released_intervals(&self) -> impl Iterator<Item = u64> + '_ {
        let open = self.released_open.iter().filter(|n| **n > 0);
        self.released_ended.iter().chain(open).copied()
    }

    /// Count one cycle of the N contexts, `released[t]` whether context
    /// `t` was idle with its state released.
    pub fn count_released(&mut self, released: &[bool]) {
        self.count_released_iter(released.iter().copied());
    }

    pub(crate) fn count_released_iter(&mut self, released: impl ExactSizeIterator<Item = bool>) {
        self.released_open.resize(released.len(), 0);
        for (run, r) in self.released_open.iter_mut().zip(released) {
            match r {
                true => *run += 1,
                false if *run > 0 => self.released_ended.push(std::mem::take(run)),
                false => {}
            }
        }
    }
}

/// The width of the IF/ID latch: the word and its PC. [I] (this model's
/// latches)
pub const IF_LATCH_BITS: u64 = 2 * WORD_BITS;

/// The width of each later stage latch: the word, the PC, three operand
/// copies and two results. [I] (this model's latches)
pub const STAGE_LATCH_BITS: u64 = 7 * WORD_BITS;

/// The second lane's register-file ports (dual issue): three read ports
/// (the second member's operand copies) and two write ports (its two
/// results). [I] (this model's register file)
pub const SECOND_LANE_PORTS: u64 = 5;

/// The bundle check's register comparisons: each member's two write
/// targets against the other's three operands, both ways. [I]
pub const BUNDLE_COMPARES: u64 = 2 * 2 * 3;

/// The bundle check's per-member class flags: BR write, memory access,
/// memory write, horizon, input, output. [I]
pub const BUNDLE_FLAGS: u64 = 2 * 6;

/// A register's park flag, in bits (0 live, 1 peak, 2 NullZero).
pub const PARK_FLAG_BITS: u64 = 2;

/// The bits the second lane of a dual-issue core of shape `t` holds every
/// cycle, for programs of `nregs` registers, all [I] (no simulation of any
/// of them exists; each is priced as held bits, 2LAL clocking every one
/// every cycle): its latches ([`second_lane_latch_bits`]) and the proxy
/// for its ports and bundle check ([`second_lane_proxy_bits`]):
///
/// - its stage latches, as wide as the first lane's: the second word and
///   its PC in IF/ID, and each later stage's word, PC, three operand
///   copies and two results;
/// - the register file's extra ports ([`SECOND_LANE_PORTS`]), each its
///   32-bit data latch and its word-line decode of the `nregs − 1` stored
///   registers;
/// - the bundle check in ID: [`BUNDLE_COMPARES`] register-index compares,
///   each its index bits (⌈log2 nregs⌉) and its equal bit, and
///   [`BUNDLE_FLAGS`] class flags.
///
/// In the core figure the first lane's register ports and ID logic are
/// not priced, so there the second lane is priced more fully than the
/// first. This is #404's figure as merged, kept and pinned. The restated
/// core (#410, [`crate::front`]) prices both lanes' front ends alike and
/// takes this proxy off; #413's core figure
/// ([`crate::energy::Ledger::core_lane2`]) takes it off and prices only the
/// second lane's front end the same way.
pub fn second_lane_bits(t: &Timing, nregs: usize) -> u64 {
    second_lane_latch_bits(t) + second_lane_proxy_bits(nregs)
}

/// The second lane's stage latches, as wide as the first lane's. [I]
pub fn second_lane_latch_bits(t: &Timing) -> u64 {
    let stages = u64::from(t.depth() - 1);
    IF_LATCH_BITS + stages * STAGE_LATCH_BITS
}

/// #404's proxy for the second lane's ports and bundle check, as held
/// bits: [`SECOND_LANE_PORTS`] × (a 32-bit data latch + the `nregs − 1`
/// word lines), and each bundle compare's index and equal bits and each
/// class flag. [I] Its data latches are the second lane's stage latches'
/// operand copies and results again, and it has neither the barrel's
/// thread select nor the WB uncomputes: the restated core and #413's
/// figure replace it.
pub fn second_lane_proxy_bits(nregs: usize) -> u64 {
    let ports = SECOND_LANE_PORTS * (WORD_BITS + nregs.saturating_sub(1) as u64);
    let index = u64::from(usize::BITS - nregs.saturating_sub(1).leading_zeros());
    ports + BUNDLE_COMPARES * (index + 1) + BUNDLE_FLAGS
}

/// The architectural bits of one thread with `nregs` registers: r1..
/// (32 bits each, r0 is not stored), their park flags (2 bits), PC, BR and
/// DIR.
pub fn thread_bits(nregs: usize) -> u64 {
    let regs = nregs.saturating_sub(1) as u64;
    regs * WORD_BITS + regs * PARK_FLAG_BITS + WORD_BITS + WORD_BITS + 1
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
    /// The data banks' live words (each thread's `touched` words: the
    /// read-only region's are never among them, wherever it lies), in bits.
    pub mem: u64,
    /// One copy of the program's IMEM words, in bits: not held (IMEM is
    /// taken as an unclocked ROM), priced apart if it were.
    pub imem: u64,
    /// The second lane's bits, held every cycle: 0 for single issue
    /// ([`second_lane_bits`], all [I]).
    pub lane2: u64,
    /// Of `lane2`, #404's proxy for its ports and bundle check
    /// ([`second_lane_proxy_bits`]): the restated core takes it off.
    pub lane2_proxy: u64,
    /// The front end's counts (#410, [I]): ID, the ports, the control.
    pub front: Front,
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
            mem: touched.iter().map(|w| *w as u64 * WORD_BITS).sum(),
            imem: prog_words as u64 * WORD_BITS,
            lane2: 0,
            lane2_proxy: 0,
            front: Front::of(t, nregs),
        }
    }

    /// The same bits on a dual-issue core of shape `t` running programs of
    /// `nregs` registers: with the second lane's ([`second_lane_bits`], [I]).
    pub fn with_second_lane(self, t: &Timing, nregs: usize) -> Bits {
        Bits {
            lane2: second_lane_bits(t, nregs),
            lane2_proxy: second_lane_proxy_bits(nregs),
            front: self.front.with_second_lane(t),
            ..self
        }
    }

    /// The EX datapaths: 2 with a second lane.
    pub fn lanes(&self) -> u64 {
        1 + u64::from(self.lane2 > 0)
    }

    /// The core's bits held every cycle when every context is held (2LAL
    /// clocks every held bit each cycle): N contexts, the latches and the
    /// second lane's, if any.
    pub fn core(&self) -> u64 {
        self.latches + self.lane2 + self.contexts * self.context
    }
}
