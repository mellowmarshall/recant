//! The Recant-Core cycle-accurate pipeline model (issue #36): the
//! stored-program core of #2 §6, run cycle by cycle on real PISA-T
//! programs, equal to the PISA-T emulator (`recant-emu`, #29) forward and
//! backward, with energy per event from the measured tables.
//!
//! **The pipeline** ([`pipeline`]): five stages, IF, ID, EX (D gate-level
//! sub-cycles), MEM (the multi-tick gate-coupled EXCH/MXOR RAM, [`mem`]),
//! WB (writeback, source uncompute, and un-fetch from the instruction bits
//! carried down the latches). [`timing`] makes D from the #20 slice's
//! measured stage count (D = 2 at every pick) and MEM from the 5-ramp
//! access (1 cycle of 8 ticks), so the depth P is 6 and the barrel has
//! N = P − 1 = 5 threads: the fewest that remove RAW and WAR hazards with no
//! forwarding (a thread's next ID is a cycle after its previous WB).
//! [`decode`] is ID: every trap check, in the spec's order, and BGTZ (every
//! branch) resolved there, with no speculation. [`exec`] is EX.
//!
//! **Threads** are whole PISA-T machine contexts: registers, park flags,
//! PC, BR, DIR, their own IMEM words, data bank and I/O streams. Each
//! thread's run is the emulator's run of its machine.
//!
//! **Invariants** ([`invariants`]): #2 §6's invariants 1 to 8 and the MEM
//! sequence are checked at run time; a failed check stops the run with a
//! [`invariants::Violation`] naming it. 9 (2-wide bundles) and 10 (the
//! ledger rule) are not run-time checks ([`invariants::NOT_CHECKED`]).
//!
//! **Energy** ([`energy`]): [`events`] counts what each stage does each
//! cycle; the ledger prices the datapath passes and the held bits from the
//! stage-2 composition (UNCALIBRATED, gate open), and keeps the [I] memory
//! class apart. A run may take a range of data addresses as a read-only
//! region for constant tables (#392, [`mem::Rom`]; its place [I]): its
//! words are not held bits and each read is priced at the [I] memory
//! class, apart, as IMEM's are. [`stop`] stops idle contexts with #301's
//! stop and restart.

pub mod decode;
pub mod energy;
pub mod events;
pub mod exec;
pub mod invariants;
pub mod lockstep;
pub mod mem;
pub mod pipeline;
pub mod report;
pub mod stop;
pub mod timing;
pub mod uop;
