//! ASAP7 SPICE toolchain glue for the simulation gate (issue #14).
//!
//! The simulator is ngspice with BSIM-CMG compiled to OSDI by OpenVAF; the
//! device models are the ASAP7 PDK cards; the reference is the ASAP7
//! standard-cell Liberty characterization, and the cells are the official
//! extracted (PEX) netlists. `scripts/spice/setup.sh` fetches all of these
//! into a tools directory outside the repository.
//!
//! - [`asap7`]: the INVx1 check for one ASAP7 flavor and corner.
//! - [`card`]: convert ASAP7 HSPICE BSIM-CMG cards for ngspice OSDI, and set
//!   a parameter of one model (the leakage calibration uses `dvtshift`).
//! - [`pex`]: extract one cell from a PEX netlist and convert its devices.
//! - [`liberty`]: read a cell's NLDM tables and leakage from a Liberty file.
//! - [`deck`]: write delay and leakage decks for a single-input cell.
//! - [`ngspice`]: run a deck in batch mode and read its measurements.
//! - [`calibration`]: the fitted threshold shifts that align the cards with
//!   the Liberty leakage.
//! - [`compare`]: compare simulated delays and leakage with the Liberty data.
//! - [`devices`]: bare device instances with the cells' parameters, and the
//!   bare-device inverter that cross-checks them against the INVx1 leakage.
//! - [`tgate`]: transmission-gate on-resistance decks and their checks
//!   (issue #86); [`tgate_sweep`] runs them over supply, flavor and corner
//!   (binary `recant-tgate`); [`threshold`] measures the devices' |Vt|.
//! - [`presets`]: generate the ASAP7 node-preset values of `recant-sim`
//!   from the Liberty file (binary `recant-presets`).

pub mod asap7;
pub mod calibration;
pub mod card;
pub mod compare;
pub mod deck;
pub mod devices;
pub mod liberty;
pub mod ngspice;
pub mod pex;
pub mod presets;
pub mod tgate;
pub mod tgate_sweep;
pub mod threshold;
