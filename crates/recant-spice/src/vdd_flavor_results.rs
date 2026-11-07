//! The results of the Vdd × flavor sweep of issue #16
//! ([`crate::vdd_flavor`] fills them, [`crate::vdd_flavor_pick`] and
//! [`crate::vdd_flavor_report`] read them).

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::s2lal::Cell;
use crate::s2lal_bench::Outcome;
use crate::s2lal_leakage::Leak;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_chain::{Arrival, Chain};

/// One cell run.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The cell.
    pub cell: Cell,
    /// The flavor.
    pub flavor: Flavor,
    /// Corner and temperature.
    pub cond: Cond,
    /// The clocks.
    pub timing: Timing,
    /// The result; `None` if the run failed.
    pub outcome: Option<Outcome>,
    /// The tracking deviation over the measurement window, where it was
    /// measured again (see [`crate::vdd_flavor`], warm-up).
    pub window: Option<f64>,
}

/// The DC T-gate figures of one flavor, condition and supply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tgate {
    /// The flavor.
    pub flavor: Flavor,
    /// Corner and temperature.
    pub cond: Cond,
    /// Supply, volts.
    pub vdd: f64,
    /// One T-gate's on-resistance at mid-swing, ohms.
    pub r_mid: f64,
    /// The worst-point on-resistance of 1, 2 and 3 T-gates in series, ohms.
    pub r_worst: [f64; 3],
    /// Thresholds `(Vtn, |Vtp|)` of the INVx1 devices, volts.
    pub vt: (f64, f64),
}

/// One chain run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainRun {
    /// The flavor.
    pub flavor: Flavor,
    /// Corner and temperature.
    pub cond: Cond,
    /// The clocks.
    pub timing: Timing,
    /// Depth and fan-out.
    pub chain: Chain,
    /// The result; `None` if the run failed or the clock never arrived.
    pub arrival: Option<Arrival>,
}

/// Everything the report shows.
#[derive(Debug, Default)]
pub struct Results {
    /// Every cell run.
    pub runs: Vec<Run>,
    /// The DC T-gate figures.
    pub tgate: Vec<Tgate>,
    /// The chain runs.
    pub chain: Vec<ChainRun>,
    /// DC leakage at TT 25 °C of the picks: cell, flavor, supply.
    pub leak: Vec<(Cell, Flavor, f64, Leak)>,
}

impl Results {
    /// The run of `cell`, flavor `f`, condition `c`, supply and ramp.
    pub fn run(&self, cell: Cell, f: Flavor, c: Cond, vdd: f64, ramp: f64) -> Option<&Run> {
        self.runs.iter().find(|r| {
            r.cell == cell
                && r.flavor == f
                && r.cond == c
                && r.timing.vdd == vdd
                && r.timing.ramp == ramp
        })
    }

    /// The T-gate figures of `f`, `c` and `vdd`.
    pub fn tgate_at(&self, f: Flavor, c: Cond, vdd: f64) -> Option<&Tgate> {
        self.tgate
            .iter()
            .find(|t| t.flavor == f && t.cond == c && t.vdd == vdd)
    }
}
