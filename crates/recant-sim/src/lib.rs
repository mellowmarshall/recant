#![doc = r#"Analytic energy model for adiabatic S2LAL logic driven by a resonant power clock.

This is the exploration model of issue #2 §4 (task #13). Its outputs are
**uncalibrated** until the SPICE simulation gate (#23) closes; no number it
produces is a published target.

All quantities are SI base units (volts, farads, ohms, seconds, hertz,
joules, watts, kelvin) unless a name says otherwise. Energies "per cycle"
are for one full power-clock cycle of one node swinging `0 → Vdd → 0`."#]

pub mod advantage;
pub mod ballast;
pub mod co_sim_3d;
pub mod co_sim_3d_report;
pub mod delivery;
pub mod harmonic;
pub mod optical_budget;
pub mod optical_yield;
pub mod park;
pub mod photonic;
pub mod photonic_eval;
pub mod photonic_mesh;
pub mod photonic_mzi;
pub mod presets;
pub mod presets_asap7;
pub mod presets_tgate;
pub mod ramp;
mod report;
pub mod retune;
pub mod rtwo_ring;
pub mod rtwo_wdm_report;
pub mod scenario;
/// [I] UNCALIBRATED coupled island, channel and thermal simulation.
pub mod spatial_cosim;
pub mod spatial_governor;
/// [I] UNCALIBRATED transient spatial electro-thermal-optical simulation.
pub mod spatial_transient;
mod splitmix;
pub mod stack_3d;
pub mod tank;
pub mod tank_sweep;
pub mod tank_transient;
pub mod thermal;
pub mod waveform;
pub mod wdm_link;
