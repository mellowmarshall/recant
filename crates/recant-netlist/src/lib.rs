//! Structural 2LAL netlists from R-MIR (issue #37).
//!
//! **Family.** Issue #37 names S2LAL quad-rail; the netlists here are 2LAL
//! in its 2-wire (Q2LAL) form, the family of #15's decision and of the
//! #20 datapath slices.
//!
//! A straight-line R-MIR procedure of word updates is expanded bit by bit
//! into gates ([`bits`], [`gates`]): the forward half from `main`, the
//! reverse half from R-MIR's own inverse of `main` ([`netlist`]). The
//! gates are scheduled into the latch-pair stages of
//! [`recant_spice::lal2_chain`] with their Bennett copies ([`schedule`]),
//! which gives the SPICE deck ([`recant_spice::lal2_chain_run::deck`]);
//! [`verilog`] gives the structural-Verilog form. The kernels are
//! [`kernels`]; their runs at the 1 MHz pick and the report are
//! [`report`].
//!
//! The crate joins R-MIR (`recant-mir`) and the SPICE toolchain
//! (`recant-spice`); neither depends on the other.

pub mod bits;
pub mod gates;
pub mod kernels;
pub mod netlist;
pub mod report;
pub mod report_tables;
pub mod schedule;
pub mod verilog;
