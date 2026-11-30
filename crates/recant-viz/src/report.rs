//! The report's inputs, gathered from the real sources: the clock waves
//! of `recant_sim::waveform`, the report kernels of
//! `recant_engine::cases::all` (each run on the engine model and checked
//! against its golden function) with their Gated tank-load traces, and
//! the energy comparison at every stage-2 pick
//! (`recant_engine::prices::Prices::all` on the committed tables) and its
//! sweep across the picks, and the ASAP7 TID conduction sweeps at the
//! scenario report's supplies (`recant_energy::scenario`). The ballast
//! view draws from the same traces as the tank view. View 7 runs the
//! committed `.rc` programs of `charge_run::PROGRAMS` through the compiler
//! and the emulator; View 8 reads the committed SPICE records
//! (`spice_records::committed`).

use recant_engine::cases::{self, Case};
use recant_engine::ledger::Mode;
use recant_engine::prices::{Prices, Tables};
use recant_engine::tank_trace::{self, Trace};

use crate::charge_run::ChargeRun;
use crate::clock_view::{ClockWaves, waves};
use crate::energy_view::{Comparison, comparison};
use crate::spice_records::{self, Gate3c, RestartPick};
use crate::sweep_view::{Sweep, sweep};
use crate::tank_view::TankPanel;
use crate::tid_view::TidSweep;

/// What the report draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Clock-wave samples per cycle.
    pub samples: usize,
    /// The most cycles of a tank trace drawn.
    pub window: usize,
    /// The charge map's columns per run direction.
    pub columns: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            samples: 64,
            window: 64,
            columns: 64,
        }
    }
}

/// The gathered inputs of every view.
#[derive(Clone, Debug)]
pub struct Report {
    /// The options it was gathered with.
    pub options: Options,
    /// View 1's waves.
    pub clock: ClockWaves,
    /// The report kernels, run.
    pub cases: Vec<Case>,
    /// View 2: each case's [`Mode::Gated`] trace, in case order.
    pub traces: Vec<Trace>,
    /// View 3: the comparison at each stage-2 pick.
    pub energy: Vec<Comparison>,
    /// View 4: the comparisons swept across the picks.
    pub sweep: Sweep,
    /// View 5: the TID sweep at each scenario-report supply.
    pub tid: Vec<TidSweep>,
    /// View 7: each committed program's run, forward and back.
    pub charge: Vec<ChargeRun>,
    /// View 8: Criterion 4's restart records, per pick.
    pub restart: Vec<RestartPick>,
    /// View 8: the Gate 3c Law (b) `c1536` record.
    pub gate3c: Gate3c,
}

impl Report {
    /// Run the kernels and price them (fails if a kernel's result is not
    /// its golden function's), run the charge-map programs and read the
    /// SPICE records.
    pub fn gather(options: Options) -> Result<Report, String> {
        let cases = cases::all().map_err(|e| format!("{e:?}"))?;
        if let Some(c) = cases.iter().find(|c| !c.matches_golden) {
            return Err(format!("{} does not match its golden function", c.name));
        }
        let traces = cases
            .iter()
            .map(|c| tank_trace::rows(c.run.engine.array().config(), Mode::Gated))
            .collect::<Result<Vec<_>, _>>()?;
        let tables = Tables::committed()?;
        let prices = Prices::all(&tables)?;
        let energy = prices
            .iter()
            .map(|p| comparison(&cases, p))
            .collect::<Result<Vec<_>, _>>()?;
        let sweep = sweep(&energy, &prices)?;
        let (restart, gate3c) = spice_records::committed()?;
        Ok(Report {
            options,
            clock: waves(options.samples),
            cases,
            traces,
            energy,
            sweep,
            tid: TidSweep::committed()?,
            charge: ChargeRun::committed()?,
            restart,
            gate3c,
        })
    }

    /// View 2's (and View 6's) panels, one per case.
    pub fn panels(&self) -> Vec<TankPanel<'_>> {
        self.cases
            .iter()
            .zip(&self.traces)
            .map(|(c, trace)| TankPanel {
                kernel: c.name,
                key: c.key,
                trace,
                window: self.options.window,
            })
            .collect()
    }
}
