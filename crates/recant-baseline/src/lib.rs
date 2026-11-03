//! Baseline A (issue #22): the CMOS reference. Slice 1 (#101) built the
//! flow; slice 2 (#109) adds a clock-gated design option and more
//! workloads.
//!
//! PicoRV32 (RV32IM) is synthesized with yosys and placed and routed with
//! OpenROAD on the ASAP7 platform of OpenROAD-flow-scripts, at the TT
//! corner, ungated and clock-gated. The workloads of recant-workloads
//! (CRC-32, Adler-32, a closed-loop PID), built for bare-metal RV32IM
//! (`firmware/`), run on each post-route netlist in Icarus Verilog with
//! the post-route SDF delays; the VCD of each run gives OpenSTA the
//! switching activity for `report_power`, and the toggle counts for
//! α_CMOS. `scripts/baseline/setup.sh` fetches the tools; the flow writes
//! everything under a work directory outside the repository.
//!
//! - [`design`]: the core configuration, libraries, targets and the
//!   clocking options.
//! - [`tools`]: where the tools are and how to run them.
//! - [`inputs`], [`memory_map`], [`suite`]: the workload inputs, the ports
//!   and memory size, and the workload driver, shared with the firmware;
//!   [`workload`]: golden results and the firmware build; [`elf`] turns
//!   the firmware into a memory image.
//! - [`synth`], [`pnr`], [`sim`]: the yosys script, the OpenROAD scripts
//!   and the testbench, written at run time; [`sdf`] adapts the SDF for
//!   Icarus.
//! - [`flow`]: the steps; [`summary`] reads their outputs and checks them,
//!   with [`reports`], [`netlist`], [`vcd`], [`spef`] and [`energy`];
//!   [`markdown`] writes the tables.

pub mod design;
pub mod elf;
pub mod energy;
pub mod flow;
#[path = "../firmware/src/inputs.rs"]
pub mod inputs;
pub mod markdown;
#[path = "../firmware/src/memory_map.rs"]
pub mod memory_map;
pub mod netlist;
pub mod pnr;
pub mod reports;
pub mod sdf;
pub mod sim;
pub mod spef;
#[path = "../firmware/src/suite.rs"]
pub mod suite;
pub mod summary;
pub mod synth;
pub mod tools;
pub mod vcd;
pub mod workload;

/// The kernels [`suite`] runs: the recant-workloads crate, the golden
/// models (the firmware compiles the same modules from their source files).
mod kernels {
    pub use recant_workloads::{adler32, crc32, pid};
}
