//! #2 §6's hardware pipeline invariants, as the model checks them at run
//! time. Each check is named by an [`Invariant`]; a failed check stops the
//! run with a [`Violation`]. Invariant 10 is not a run-time check of this
//! model ([`NOT_CHECKED`] states why); 9 is checked on every bundle a core
//! with dual issue issues (#404, [`crate::bundle`]).

use std::fmt;

/// A checked invariant of #2 §6 (its number in [`Invariant::number`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Invariant {
    /// 1. Gate-level pipelined EX (D sub-cycles) and N-thread barrel
    ///    interleaving remove RAW and WAR hazards without forwarding: ID
    ///    never reads a register (value or park flag) that an older
    ///    instruction of its thread has yet to write back, so no value
    ///    needs a bypass.
    Interleave,
    /// 2. Complete aliasing and the r0 sink trap: no retired instruction
    ///    writes r0, writes a register twice or writes one of its own
    ///    read-only sources (the decode traps let none through).
    Alias,
    /// 3. Gate-coupled non-destructive register read: each read-only
    ///    source copy taken at ID uncomputes to zero against the register
    ///    in WB (its register is unchanged: no WAR).
    NondestructiveRead,
    /// 4. Symmetric instruction un-fetch in WB: the control latched at ID
    ///    un-decodes to zero from the instruction bits carried to WB (or,
    ///    in the fallback, from a second IMEM read at the instruction's PC).
    UnFetch,
    /// 5. No speculative branch erasure: a thread fetches only once its
    ///    previous instruction has resolved its branch and PC, in ID; BR
    ///    and PC are written by ID alone.
    NoSpeculation,
    /// 6. Injective come-from: a taken come-from (CBNZ, CBGTZ, CBRA and
    ///    the backward branches) met BR equal to its offset before BR was
    ///    uncomputed.
    ComeFrom,
    /// 7. Pure modular additive PC update: PC' = PC ± Δ mod 2^32, Δ = BR
    ///    if BR ≠ 0 else 1.
    AdditivePc,
    /// 8. Serializing DIR reversal: DIR flips only on a drained thread, and
    ///    every instruction in flight runs in its thread's DIR.
    DirDrain,
    /// 9. Bidirectional 2-wide bundle disjointness, W_A ∩ (R_B ∪ W_B) = ∅ ∧
    ///    W_B ∩ (R_A ∪ W_A) = ∅, over every architectural resource, and the
    ///    bundle's structural limits [I], on each member's effects as ID
    ///    made them, computed apart from the pairing ([`crate::bundle::check`]).
    Bundle,
    /// The MEM stage's retractive sequence (#2 §6, MEM stage): address
    ///    decode, gate-coupled bitline read, uncompute old, write new,
    ///    address un-decode, each a tick inside the MEM cycles; the cell is
    ///    never connected to a charged bitline, and the port ends idle.
    MemSequence,
    /// The read-only data region (#392; its place in the data memory a
    ///    model assumption [I], [`crate::mem::Rom`]): its words are fixed for
    ///    the run, so no EXCH writes into it.
    ReadOnly,
    #[doc = "Gross input equals closing storage plus all losses and energy returned so far."]
    TankConservation,
    #[doc = "A cycle can return only the recoverable share of its opening charge."]
    ChargeRecovery,
    #[doc = "Each retired BURN adds its full irreversible cost above the same reversible load."]
    BurnDissipation,
}

impl Invariant {
    #[doc = "The invariant's number in #2 §6, or 0 for additional model checks."]
    pub fn number(self) -> u32 {
        match self {
            Invariant::Interleave => 1,
            Invariant::Alias => 2,
            Invariant::NondestructiveRead => 3,
            Invariant::UnFetch => 4,
            Invariant::NoSpeculation => 5,
            Invariant::ComeFrom => 6,
            Invariant::AdditivePc => 7,
            Invariant::DirDrain => 8,
            Invariant::Bundle => 9,
            Invariant::MemSequence
            | Invariant::ReadOnly
            | Invariant::TankConservation
            | Invariant::ChargeRecovery
            | Invariant::BurnDissipation => 0,
        }
    }
}

/// The invariants of #2 §6 this model does not check at run time, and why.
pub const NOT_CHECKED: [(u32, &str); 1] = [(
    10,
    "the honest ledger is an accounting rule, not a pipeline state: the energy ledger \
         (crate::energy) reports against Baseline A's measured energy and lists what it leaves out \
         (tank, ballast, re-lock, control switches, feedthrough and sparks: no program parks)",
)];

/// A failed invariant check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The invariant.
    pub invariant: Invariant,
    /// The cycle of the check.
    pub cycle: u64,
    /// The barrel thread.
    pub thread: usize,
    /// What the check saw.
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invariant {} ({:?}) fails at cycle {}, thread {}: {}",
            self.invariant.number(),
            self.invariant,
            self.cycle,
            self.thread,
            self.detail
        )
    }
}
