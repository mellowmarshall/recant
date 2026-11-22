//! The energy account of one phase's bank run (issue #18, slice 3; the
//! sustainer and the lock: [`crate::bank_lock`], the ballast:
//! [`crate::bank_lock_ballast`]): every loss of the clock, the sustainer's
//! driver and controller included, and the balance that checks them.

use crate::bank::Design;
use crate::bank_lock::Sustainer;
use crate::bank_sim::Cycle;

/// The energy account of a run, totals over its cycles, J.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Account {
    /// Cycles.
    pub cycles: usize,
    /// Energy into the data load while it took energy.
    pub delivered: f64,
    /// Energy back from the data load.
    pub recovered: f64,
    /// The logic's own resistive loss.
    pub cell: f64,
    /// Motional loss.
    pub res: f64,
    /// Net energy the sustainer put in.
    pub sustained: f64,
    /// The driver's loss on it.
    pub drive_loss: f64,
    /// The controller's energy.
    pub controller: f64,
    /// Ballast: resistive loss and enable energy.
    pub ballast: f64,
    /// Charge sharing at the load changes (data load and ballast).
    pub shared: f64,
    /// Stored energy at the end minus at the start.
    pub stored_change: f64,
    /// `C_T V²` per cycle, `C_T` the bank's `C₀` plus the mean data load.
    pub ct_v2: f64,
}

impl Account {
    /// The account of `run` (started from `stored0`) with driver
    /// efficiency `eff` and the ballast plan's enable energy.
    pub fn of(
        d: &Design,
        run: &[Cycle],
        stored0: f64,
        s: &Sustainer,
        eff: f64,
        enable: &[f64],
    ) -> Account {
        let mut a = Account {
            cycles: run.len(),
            ..Account::default()
        };
        let mut mean_load = 0.0;
        for (c, en) in run.iter().zip(enable) {
            a.delivered += c.delivered;
            a.recovered += c.recovered;
            a.cell += c.cell;
            a.res += c.res;
            a.sustained += c.sustained;
            a.drive_loss += (1.0 / eff - 1.0) * c.sustained.abs();
            a.ballast += c.ballast_rc + en;
            a.shared += c.shared;
            mean_load += c.loads.0 / run.len() as f64;
        }
        a.controller = s.controller_per_cycle(d.res.len()) * run.len() as f64;
        a.stored_change = run.last().map_or(0.0, |c| c.stored) - stored0;
        a.ct_v2 = (d.c0() + mean_load) * d.pick.vdd * d.pick.vdd;
        a
    }

    /// The clock's losses: bank, sustainer (driver and controller),
    /// ballast and the data load's charge sharing.
    pub fn clock_loss(&self) -> f64 {
        self.res + self.drive_loss + self.controller + self.ballast + self.shared
    }

    /// Clock loss over the energy delivered to the logic (the second basis).
    pub fn loss_per_delivered(&self) -> f64 {
        self.clock_loss() / self.delivered
    }

    /// η on #142's basis: 1 − clock loss / (`C_T V²` per cycle).
    pub fn eta(&self) -> f64 {
        1.0 - self.clock_loss() / (self.ct_v2 * self.cycles as f64)
    }

    /// Energy supplied from outside: the driver's input, the controller and
    /// the ballast's enables.
    pub fn supplied(&self, enable: f64) -> f64 {
        self.sustained + self.drive_loss + self.controller + enable
    }

    /// The balance residual: supplied minus every loss minus the stored
    /// change, J (zero but for the numerics).
    pub fn residual(&self, enable: f64) -> f64 {
        self.supplied(enable) - self.clock_loss() - self.cell - self.stored_change
    }
}
