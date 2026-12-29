#![doc = "Push-button R4LAL-2W physical synthesis: checked GF180MCU cells, placement, routing, clock tree, extraction, and signoff."]

mod assemble;
mod cellgen;
mod chains;
pub mod characterize;
pub mod compile;
mod core;
mod drc;
mod drc_device;
mod drc_mim;
mod extract;
mod foundry_lvs;
pub mod gds_in;
mod htree;
mod lane_order;
pub mod library;
mod lvs;
mod maze;
mod place;
mod post_spice;
mod rc;
mod reduce;
mod region;
pub mod report;
pub mod signoff;
mod spice_in;
mod tech;
pub mod verify;
