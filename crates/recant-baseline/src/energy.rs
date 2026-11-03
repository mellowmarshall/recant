//! Energy per run and per instruction, and an informational hand estimate
//! of the power report's order of magnitude.
//!
//! Energy per run is the average power OpenSTA reports for the VCD window
//! times that window (OpenSTA divides each net's toggle count by the same
//! window); energy per instruction divides by the instructions the RTL run
//! retired in the same run. Densities and energy per cycle use the clock
//! periods in the window (window / period).
//!
//! The hand estimate is independent of OpenSTA's power model. With
//! `V = 0.7 V` and the measured toggle counts it adds:
//!
//! - data nets: each toggle costs `½ (C_w + F C_pin) V² + E_int`, with the
//!   average wire capacitance `C_w` and fanout `F` of the extracted data
//!   nets, [`C_PIN`] per load pin and [`E_INT`] of cell-internal energy;
//! - flops: [`E_FF_CLK`] per flop per cycle;
//! - the clock network: its wire capacitance plus [`C_PIN`] per load pin
//!   (flop clock pins and clock-buffer inputs), charged once per cycle,
//!   `C V²`.
//!
//! It is informational, not a check: it leaves out leakage (0.1 % here)
//! and the internal energy of the clock buffers (about a quarter of the
//! total in the ungated design), so it comes out below the report. It
//! assumes every flop is clocked every cycle, so it is made for the
//! ungated design only.

use crate::design;
use crate::reports::Power;
use crate::spef::Parasitics;
use crate::vcd::Toggles;

/// Supply voltage of the TT Liberty files, volts.
pub const VDD: f64 = 0.7;
/// Input-pin capacitance per load, farads: ASAP7 RVT x1 inputs are
/// 0.47 fF (DFFHQNx1 CLK) to 0.99 fF (NAND2x1 A, B) in the TT Liberty.
pub const C_PIN: f64 = 0.6e-15;
/// Cell-internal energy per output toggle, joules: NAND2x1's TT
/// `internal_power` tables give 0.18 to 0.30 fJ for a rising output and
/// about -0.06 fJ for a falling one, so about 0.1 fJ per toggle.
pub const E_INT: f64 = 0.1e-15;
/// Flop clock-pin internal energy per cycle, joules: DFFHQNx1's TT CLK
/// `internal_power` is 0.38 to 0.50 fJ per edge and per supply pin in the
/// table, about 1 fJ for the two edges of a cycle.
pub const E_FF_CLK: f64 = 1.0e-15;

/// One measured run.
#[derive(Debug, Clone)]
pub struct Run {
    /// The power report with this run's activity.
    pub power: Power,
    /// The run's toggle counts.
    pub toggles: Toggles,
    /// Clock cycles the testbench counted (reset release to the done store).
    pub cycles: u64,
    /// Retired instructions (from the RTL run).
    pub retired: u64,
}

impl Run {
    /// The VCD window, seconds: the window OpenSTA averages power over.
    pub fn seconds(&self) -> f64 {
        self.toggles.seconds()
    }

    /// Clock periods in the VCD window (the denominator of the densities).
    pub fn periods(&self) -> f64 {
        self.seconds() / (f64::from(design::PERIOD_PS) * 1e-12)
    }

    /// Energy of one run, joules.
    pub fn energy(&self) -> f64 {
        self.power.total.total * self.seconds()
    }

    /// Energy per retired instruction, joules.
    pub fn per_instruction(&self) -> f64 {
        self.energy() / self.retired as f64
    }

    /// α_CMOS of the data nets.
    pub fn alpha(&self) -> f64 {
        self.toggles.alpha(self.periods())
    }
}

/// The hand estimate's terms, watts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandEstimate {
    /// Data-net toggles.
    pub data: f64,
    /// Flop clock pins (internal).
    pub flops: f64,
    /// Clock-network capacitance.
    pub clock: f64,
}

impl HandEstimate {
    /// From the run, the flop count and the extracted parasitics.
    pub fn new(run: &Run, flops: u64, rc: &Parasitics) -> Self {
        let t = run.seconds();
        let f = 1e12 / f64::from(design::PERIOD_PS);
        let v2 = VDD * VDD;
        let d = &rc.data;
        let c_toggle = d.wire_cap / d.nets as f64 + d.loads as f64 / d.nets as f64 * C_PIN;
        let e_toggle = 0.5 * c_toggle * v2 + E_INT;
        let c_clock = rc.clock.wire_cap + rc.clock.loads as f64 * C_PIN;
        HandEstimate {
            data: run.toggles.data_toggles as f64 * e_toggle / t,
            flops: flops as f64 * E_FF_CLK * f,
            clock: c_clock * v2 * f,
        }
    }

    /// The sum, watts.
    pub fn total(&self) -> f64 {
        self.data + self.flops + self.clock
    }
}
