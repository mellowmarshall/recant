//! Structural 2LAL netlists from R-MIR (issue #37).
//!
//! **Family.** Issue #37 names S2LAL quad-rail; the netlists here are 2LAL
//! in its 2-wire (Q2LAL) form, the family of #15's decision and of the
//! #20 datapath slices.
//!
//! A straight-line R-MIR procedure of word updates and acyclic calls is
//! expanded bit by bit into gates ([`bits`], [`prefix`], [`gates`]): the
//! forward half from `main`, the reverse half from R-MIR's own inverse of
//! `main` ([`netlist`]). The gates are scheduled into the latch-pair stages of
//! [`recant_spice::lal2_chain`] with their Bennett copies ([`schedule`]),
//! which gives the SPICE deck ([`recant_spice::lal2_chain_run::deck`]);
//! [`structural`] and [`verilog`] give wave-free validation, exact structural
//! counts, and structural Verilog at arbitrary depth, and [`emit_rc`] drives
//! the tool-free `.rc` -> Verilog flow. The kernels are [`kernels`]; their
//! runs at the 1 MHz pick and the report are [`report`].
//!
//! [`equiv`] checks the same module against the reversible sequence,
//! scheduled bit graph, both four-phase CMOS families and eligible
//! Clements meshes. [`multiarch_report`] renders the resulting resource
//! comparison in JSON or Markdown.
//! [`signoff`] combines these results with [`timing`] and supply budgets.
//! [`testbench`] and [`spice_harness`] emit standalone simulation inputs.
//!
//! [`balanced_signoff`] compares phase-balanced and original pipelines with
//! [`balanced_verilog`] and [`balanced_spice`] on the same physical clocks.
//!
//! The crate joins R-MIR (`recant-mir`) and the SPICE toolchain
//! (`recant-spice`); neither depends on the other.

pub mod adiabatic;
mod adiabatic_builder;
pub mod adiabatic_emit;
mod adiabatic_error;
pub mod adiabatic_lower;
mod adiabatic_prop;
pub mod adiabatic_sim;
pub mod adiabatic_verify;
pub mod asta;
pub mod asta_char;
mod asta_char_model;
pub mod asta_char_tsv;
pub mod asta_ingest;
pub mod asta_json;
pub mod asta_report;
mod asta_resonator;
pub mod asta_types;
mod asta_validate;
pub mod balanced_signoff;
mod balanced_signoff_render;
pub mod balanced_spice;
pub mod balanced_verilog;
pub mod bits;
pub mod control;
pub mod emit_rc;
pub mod equiv;
pub mod gates;
pub mod kernels;
pub mod multiarch_report;
pub mod netlist;
pub mod optical;
mod optical_builder;
mod optical_control;
pub mod optical_emit;
mod optical_expr;
mod optical_mesh;
pub mod optical_sim;
mod optical_staged;
pub mod optical_synth;
pub mod phase_balance;
mod phase_balance_render;
pub mod physical_spec;
pub mod prefix;
pub mod r4lal;
mod r4lal_cancel;
pub mod r4lal_emit;
mod r4lal_eval;
pub mod r4lal_lower;
mod r4lal_match;
mod r4lal_scratch;
pub mod r4lal_spice;
mod r4lal_spice_tb;
mod r4lal_verify;
pub mod report;
pub mod report_tables;
pub mod schedule;
mod schedule_chain;
pub mod signoff;
pub mod spatial_bridge;
pub mod spatial_bridges;
pub mod spatial_cluster;
pub mod spice_harness;
pub mod structural;
pub mod testbench;
pub mod timing;
pub mod verilog;
