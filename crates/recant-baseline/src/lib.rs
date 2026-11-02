//! Baseline A (issue #22), slice 1 (issue #101): the CMOS reference.
//!
//! PicoRV32 (RV32IM) is synthesized with yosys and placed and routed with
//! OpenROAD on the ASAP7 platform of OpenROAD-flow-scripts, at the TT
//! corner. The CRC-32 kernel of recant-workloads, built for bare-metal
//! RV32IM (`firmware/`), runs on the post-route netlist in Icarus Verilog
//! with the post-route SDF delays; the VCD of that run gives OpenSTA the
//! switching activity for `report_power`, and the toggle counts for
//! α_CMOS. `scripts/baseline/setup.sh` fetches the tools; the flow writes
//! everything under a work directory outside the repository.
//!
//! - [`design`]: the core configuration, libraries and targets.
//! - [`tools`]: where the tools are and how to run them.
//! - [`inputs`], [`memory_map`]: the workload inputs and the ports and
//!   memory size, shared with the firmware;
//!   [`workload`]: golden results and the firmware build; [`elf`] turns
//!   the firmware into a memory image.
//! - [`synth`], [`pnr`], [`sim`]: the yosys script, the OpenROAD scripts
//!   and the testbench, written at run time; [`sdf`] adapts the SDF for
//!   Icarus.
//! - [`flow`]: the steps; [`summary`] reads their outputs and checks them,
//!   with [`reports`], [`vcd`], [`spef`] and [`energy`].

pub mod design;
pub mod elf;
pub mod energy;
pub mod flow;
#[path = "../firmware/src/inputs.rs"]
pub mod inputs;
#[path = "../firmware/src/memory_map.rs"]
pub mod memory_map;
pub mod pnr;
pub mod reports;
pub mod sdf;
pub mod sim;
pub mod spef;
pub mod summary;
pub mod synth;
pub mod tools;
pub mod vcd;
pub mod workload;
