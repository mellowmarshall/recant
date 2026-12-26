//! Consolidated integration tests for `recant-baseline`.

mod baseline_b;
mod codesign;
mod crossover;
mod dvfs_report;
mod energy_tsv_cli;
#[cfg(feature = "opt-in")]
mod flow;
#[cfg(feature = "opt-in")]
mod kernel;
mod parsers;
mod system_report;
#[cfg(feature = "opt-in")]
mod wires;
