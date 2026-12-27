//! Baseline A (issue #22): the CMOS reference. Slice 1 (#101) built the
//! flow; slice 2 (#109) adds a clock-gated design option and more
//! workloads; slice 3 (#135) runs every suite kernel and models the ones
//! too long for gate-level simulation from their instruction mix.
//!
//! PicoRV32 (RV32IM) is synthesized with yosys and placed and routed with
//! OpenROAD on the ASAP7 platform of OpenROAD-flow-scripts, at the TT
//! corner, ungated and clock-gated. The workloads of recant-workloads,
//! built for bare-metal RV32IM (`firmware/`), run in RTL, and the short
//! ones on each post-route netlist in Icarus Verilog with
//! the post-route SDF delays; the VCD of each run gives OpenSTA the
//! switching activity for `report_power`, and the toggle counts for
//! α_CMOS. `scripts/baseline/setup.sh` fetches the tools; the flow writes
//! everything under a work directory outside the repository.
//!
//! - [`core`]: the cores (Baseline A's PicoRV32, Baseline B's CV32E40P,
//!   #49) and their configuration and firmware images; [`cv32_wrap`]:
//!   CV32E40P's top module. [`design`]: the libraries, targets and the
//!   clocking options.
//! - [`tools`]: where the tools are and how to run them.
//! - [`memory_map`], [`suite`]: the ports and memory size, and the
//!   workloads with their inputs, shared with the firmware;
//!   [`workload`]: golden results and the firmware build; [`elf`] turns
//!   the firmware into a memory image.
//! - [`synth`], [`pnr`], [`sim`], [`sim_obi`]: the yosys script, the
//!   OpenROAD scripts and the testbenches (PicoRV32's, and CV32E40P's
//!   with its OBI ports), written at run time; [`sdf`] adapts the SDF for
//!   Icarus.
//! - [`flow`]: the steps, with the simulations in [`flow_sim`] and
//!   CV32E40P's gate-level runs in [`flow_gate_b`]; [`summary`] reads their outputs and checks them,
//!   with [`reports`], [`netlist`], [`vcd`], [`spef`] and [`energy`];
//!   [`markdown`] writes the tables. [`report_b`] reads and checks
//!   Baseline B's runs, with their energy in [`report_b_energy`].
//! - [`mix`]: the instruction mix of each RTL run, and which workloads are
//!   short enough for gate-level simulation; [`model`] fits the
//!   instruction-level energy model to the gate-level runs (with
//!   [`nnls`]), validates it on held-out workloads and applies it to the
//!   long ones; [`model_markdown`] writes its tables.
//! - [`kernel`]: the measured CMOS count of one lifted function (#266),
//!   built by [`kernel_harness`] and run in the RTL testbench.
//! - [`sample`]: slice 4 (#272) measures the long workloads from sampled
//!   windows, resumed from RTL checkpoints on the timed netlist
//!   ([`windows`]); [`sample_report`] reads and checks them.
//! - #276: [`glitch`] states the glitch share, for full runs and for the
//!   sampled windows, timed and with zero delays; [`provenance`] ties
//!   every log, power report and toggle file ([`activity`]) to the
//!   netlist it was made on, and (#278) each power report to every input
//!   of its power analysis.
//! - #17: [`wire_routes`] summarizes the routed nets for the interconnect
//!   model, from the DEF routes ([`def_routes`]) and the SPEF nets
//!   ([`spef_nets`]).

pub mod activity;
pub mod codesign;
pub mod core;
pub mod crossover;
pub mod cv32_wrap;
pub mod def_routes;
pub mod design;
pub mod dvfs_report;
pub mod elf;
pub mod energy;
pub mod energy_tsv;
pub mod flow;
pub mod flow_gate_b;
pub mod flow_sim;
pub mod glitch;
pub mod kernel;
pub mod kernel_harness;
mod kernel_ir;
mod kernel_ir_spine;
mod kernel_rv32;
mod kernel_sym;
pub mod markdown;
#[path = "../firmware/src/memory_map.rs"]
pub mod memory_map;
pub mod mix;
pub mod model;
pub mod model_markdown;
pub mod netlist;
pub mod nnls;
pub mod pnr;
pub mod provenance;
pub mod report_b;
pub mod report_b_energy;
pub mod reports;
pub mod sample;
pub mod sample_report;
pub mod sdf;
pub mod sim;
pub mod sim_obi;
pub mod spatial_crossover;
pub mod spatial_roofline;
pub mod spef;
pub mod spef_nets;
#[path = "../firmware/src/suite.rs"]
pub mod suite;
pub mod summary;
pub mod synth;
/// Shared system solver with the local verified-kernel DVFS anchor.
#[path = "../../recant-energy/src/system_envelope.rs"]
pub mod system_envelope;
pub mod system_report;
pub mod tools;
pub mod vcd;
pub mod windows;
pub mod wire_routes;
pub mod workload;
