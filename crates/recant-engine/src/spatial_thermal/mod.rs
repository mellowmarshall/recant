//! Timed, parity-checked spatial workloads coupled to steady-state physical
//! signoff. Timing, energy, floorplans and all signoff results are [I] UNCALIBRATED.

pub mod activity;
pub mod cosim;
pub mod report;
mod suite;
mod workloads;

pub use activity::{Activity, ChannelTraffic, Duty, extract};
pub use cosim::{Floorplan, Metrics, Signoff, Verdict, signoff, topology};
pub use suite::{Depth, Row, Suite, run_suite};

#[cfg(test)]
mod tests;
