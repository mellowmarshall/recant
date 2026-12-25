//! The summary of a [`crate::tank::TankTrace`] made as the core runs, one
//! [`CycleSnap`] at a time, with no per-cycle rows (#2137): memory that
//! does not grow with the run.
//!
//! The ballast of each cycle is planned against the run's highest data
//! load, so the summary takes two passes over the same deterministic run
//! ([`recant_spice::bank_lock_ballast::Ballast::plan`]):
//! [`TankPeak`] finds the highest load, then
//! [`TankStream`] keeps the running sums and maxima. Each pass prices a
//! cycle with [`crate::tank::cycle_op_stages`], [`crate::tank::cycle_loads`]
//! and the ballast [`Planner`], in cycle order, so every figure is the one
//! [`crate::tank::TankTrace::summary`] gives, bit for bit.

use recant_spice::bank::PICKS;
use recant_spice::bank_lock_ballast::{BALLAST, Planner};
use recant_spice::bank_trace::Stage;

use crate::pipeline::CycleSnap;
use crate::tank::{CALIBRATION, cycle_loads, cycle_op_stages, stage_data};

/// The summary figures of a tank trace (`UNCALIBRATED` / `[I]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankSummary {
    /// Calibration label (`UNCALIBRATED`: the `[I]` stage model).
    pub label: &'static str,
    /// Cycles traced.
    pub cycles: u64,
    /// Highest total (hold + active) per-cycle data load, F.
    pub peak_f: f64,
    /// Mean total per-cycle data load, F.
    pub mean_f: f64,
    /// Peak active (dynamic, hold-excluded) per-cycle load, F.
    pub active_peak_f: f64,
    /// Binary-weighted ballast groups needed for the dynamic range.
    pub bits: u32,
    /// Total ballast enable-gate switching energy over the run, J.
    pub enable_j: f64,
}

impl TankSummary {
    /// Peak-to-mean ratio of total per-cycle data capacitance (`>= 1.0`).
    pub fn peak_to_mean(&self) -> f64 {
        if self.mean_f == 0.0 {
            1.0
        } else {
            self.peak_f / self.mean_f
        }
    }
}

/// The first pass: the highest per-cycle data load of a run.
#[derive(Clone, Debug)]
pub struct TankPeak {
    stage: Stage,
    hold_stages: u64,
    cycles: u64,
    peak_f: f64,
}

impl TankPeak {
    /// The first pass of a run with `hold_stages` held-bit ring stages on
    /// every phase, on the stage of [`Stage::of_data`].
    pub fn new(hold_stages: u64) -> Result<TankPeak, String> {
        Ok(TankPeak {
            stage: stage_data()?,
            hold_stages,
            cycles: 0,
            peak_f: 0.0,
        })
    }

    /// The data load of one cycle, F.
    fn data_f(&self, snap: &CycleSnap) -> f64 {
        cycle_loads(&cycle_op_stages(snap), self.hold_stages, self.stage.c).1
    }

    /// Take the next cycle.
    pub fn push(&mut self, snap: &CycleSnap) {
        self.peak_f = self.peak_f.max(self.data_f(snap));
        self.cycles += 1;
    }

    /// The highest data load so far, F.
    pub fn peak_f(&self) -> f64 {
        self.peak_f
    }

    /// The second pass of the same run, planned against its highest load.
    pub fn stream(self) -> TankStream {
        let planner = BALLAST.planner(self.peak_f, &self.stage, PICKS[0].vdd);
        TankStream {
            first: self,
            planner,
            cycles: 0,
            sum_f: std::iter::empty::<f64>().sum(),
            peak_f: 0.0,
            active_peak_f: 0.0,
            enable_j: std::iter::empty::<f64>().sum(),
        }
    }
}

/// The second pass: running sums and maxima of the run [`TankPeak`] saw.
#[derive(Clone, Debug)]
pub struct TankStream {
    first: TankPeak,
    planner: Planner,
    cycles: u64,
    sum_f: f64,
    peak_f: f64,
    active_peak_f: f64,
    enable_j: f64,
}

impl TankStream {
    /// Take the next cycle.
    pub fn push(&mut self, snap: &CycleSnap) {
        let op = cycle_op_stages(snap);
        let (active_f, data_f) = cycle_loads(&op, self.first.hold_stages, self.first.stage.c);
        let ((data_f, _), enable_j) = self.planner.next(data_f);
        self.cycles += 1;
        self.sum_f += data_f;
        self.peak_f = self.peak_f.max(data_f);
        self.active_peak_f = self.active_peak_f.max(active_f);
        self.enable_j += enable_j;
    }

    /// The summary, or an error if this pass did not see the run the
    /// first pass saw.
    pub fn finish(self) -> Result<TankSummary, String> {
        if self.cycles != self.first.cycles || self.peak_f != self.first.peak_f {
            return Err(format!(
                "the tank passes differ: {} cycles, peak {:e} F, then {} cycles, peak {:e} F",
                self.first.cycles, self.first.peak_f, self.cycles, self.peak_f
            ));
        }
        let mean_f = match self.cycles {
            0 => 0.0,
            n => self.sum_f / n as f64,
        };
        Ok(TankSummary {
            label: CALIBRATION,
            cycles: self.cycles,
            peak_f: self.peak_f,
            mean_f,
            active_peak_f: self.active_peak_f,
            bits: self.planner.bits(),
            enable_j: self.enable_j,
        })
    }
}
