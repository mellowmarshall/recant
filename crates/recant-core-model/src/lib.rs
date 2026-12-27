//! The Recant-Core cycle-accurate pipeline model (issue #36): the
//! stored-program core of #2 §6, run cycle by cycle on real PISA-T
//! programs, equal to the PISA-T emulator (`recant-emu`, #29) forward and
//! backward, with energy per event from the measured tables.
//!
//! **The pipeline** ([`pipeline`]): five stages, IF, ID, EX (D gate-level
//! sub-cycles), MEM (the multi-tick gate-coupled EXCH/MXOR RAM, [`mem`]),
//! WB (writeback, source uncompute, and un-fetch from the instruction bits
//! carried down the latches). [`timing`] makes D from 2LAL level counts
//! (`[I]`: the 32-bit prefix adder plus an operand/result select
//! allowance, D = 2 at every pick; a cell count is not a depth, and the
//! MAC and shifter are not counted) and MEM from the 5-ramp access (1
//! cycle of 8 ticks), so the depth P is 6 and the barrel has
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
//! [`invariants::Violation`] naming it. 9 (2-wide bundle disjointness) is
//! checked on every bundle of a core with dual issue; 10 (the ledger rule)
//! is not a run-time check ([`invariants::NOT_CHECKED`]).
//!
//! **Dual issue** ([`bundle`], #404): an option, off by default. Each slot
//! issues its thread's next two instructions as a bundle when they meet
//! invariant 9 over every architectural resource and the structural limits
//! [I]; the barrel (N = P − 1) is unchanged, and each bundle is checked
//! again by an independent computation. Its second lane is priced [I]
//! ([`events::second_lane_bits`]).
//!
//! **Energy** ([`energy`]): [`events`] counts what each stage does each
//! cycle; the ledger prices the datapath passes and the held bits from the
//! stage-2 composition (CALIBRATED at 10 MHz, gate closed; UNCALIBRATED at
//! 1 MHz, gate open), and keeps the memory class apart (the measured
//! EXCH-RAM word EXCH at 10 MHz, #996; [I] at 1 MHz). The restated core adds the front end (#410, [`front`]):
//! ID, the register file's ports and the control logic, priced [I] from
//! the #20 slice per stage. A run may take a range of data addresses as a read-only
//! region for constant tables (#392, [`mem::Rom`]; its place [I]): its
//! words are not held bits and each read is priced at the memory
//! class (standing in [I] for a ROM read), apart, as IMEM's are. [`stop`] stops idle contexts with #301's
//! stop and restart. The measured front end (#419, [`front_measured`],
//! [`report_front`]) replaces the register file's [I] port counts with the
//! committed front-end SPICE rows, beside the restated core, never in it.

pub mod bundle;
pub mod decode;
pub mod energy;
pub mod events;
pub mod exec;
pub mod front;
pub mod front_measured;
pub mod invariants;
pub mod lockstep;
pub mod mem;
pub mod pipeline;
pub mod report;
pub mod report_front;
pub mod sched;
pub mod smt_sweep;
pub mod spatial_cluster;
pub mod spatial_cluster_energy;
pub mod stop;
pub mod tank;
pub mod tank_stream;
pub mod timing;
pub mod trace;
pub mod uop;
pub mod workload_suite;
