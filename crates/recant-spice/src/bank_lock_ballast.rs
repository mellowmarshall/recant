//! The ballast of one phase's bank (issue #18, slice 3; the bank's
//! sustaining and lock: [`crate::bank_lock`]).
//!
//! Dummy 2LAL stages in binary-weighted groups on the rail, each enabled
//! per cycle so that the data load plus the ballast is the trace's highest
//! load, to the nearest [`Ballast::step`] stages. A ballast stage costs its
//! own resistive loss (simulated, the same branch as the data load) and its
//! enable's gate charge, `½ c_gate V²` per edge of each stage whose group
//! toggles ([`Ballast::plan`]).

use crate::bank_sim::Loads;
use crate::bank_trace::Stage;

/// The ballast.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ballast {
    /// Stages in its smallest group (its resolution).
    pub step: u32,
}

/// The ballast of the measurements: one stage per step, so the total load
/// is exact. That relies on the model's loads being whole numbers of
/// identical stages ([`crate::bank_trace::loads`]); a real ballast depends
/// on how well its dummy stages match the data stages.
pub const BALLAST: Ballast = Ballast { step: 1 };

/// The ballast steps of the tolerance bracket, stages.
pub const STEPS: [u32; 9] = [1, 2, 4, 8, 16, 32, 64, 128, 256];

/// A ballast plan: the loads of each cycle and the enable energy.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Data load and ballast of each cycle, F.
    pub loads: Vec<Loads>,
    /// Enable energy of each cycle, J.
    pub enable: Vec<f64>,
    /// Binary-weighted groups needed for the range.
    pub bits: u32,
}

/// A ballast plan made one cycle at a time: [`Ballast::plan`] for a
/// stream of data loads whose highest load is known before the first.
#[derive(Debug, Clone, PartialEq)]
pub struct Planner {
    hi: f64,
    lsb: f64,
    step: f64,
    c_gate: f64,
    vdd: f64,
    code: u64,
    top: u64,
}

impl Planner {
    /// The data load `c` of the next cycle: its loads and its enable
    /// energy, J.
    pub fn next(&mut self, c: f64) -> (Loads, f64) {
        let next = ((self.hi - c) / self.lsb).round() as u64;
        let toggled = (0..64)
            .filter(|g| (self.code ^ next) >> g & 1 == 1)
            .map(|g| (1u64 << g) as f64 * self.step)
            .sum::<f64>();
        let enable = toggled * 0.5 * self.c_gate * self.vdd * self.vdd;
        self.top = self.top.max(next);
        self.code = next;
        ((c, next as f64 * self.lsb), enable)
    }

    /// Binary-weighted groups needed for the loads so far.
    pub fn bits(&self) -> u32 {
        64 - self.top.leading_zeros()
    }
}

impl Ballast {
    /// The planner of a stream of data loads whose highest is `hi`, with
    /// stage `s` at swing `vdd`.
    pub fn planner(self, hi: f64, s: &Stage, vdd: f64) -> Planner {
        Planner {
            hi,
            lsb: f64::from(self.step) * s.c,
            step: f64::from(self.step),
            c_gate: s.c_gate,
            vdd,
            code: 0,
            top: 0,
        }
    }

    /// The plan for the data loads `data` with stage `s` at swing `vdd`
    /// (`None`: no ballast).
    pub fn plan(b: Option<Ballast>, data: &[f64], s: &Stage, vdd: f64) -> Planned {
        let Some(b) = b else {
            return Planned {
                loads: data.iter().map(|&c| (c, 0.0)).collect(),
                enable: vec![0.0; data.len()],
                bits: 0,
            };
        };
        let hi = data.iter().copied().fold(0.0, f64::max);
        let mut p = b.planner(hi, s, vdd);
        let (loads, enable) = data.iter().map(|&c| p.next(c)).unzip();
        Planned {
            loads,
            enable,
            bits: p.bits(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballast_plan_steps() {
        let s = Stage::of_data().expect("stage");
        let data: Vec<f64> = [100.0, 104.0, 100.0, 107.0]
            .iter()
            .map(|n| n * s.c)
            .collect();
        let p = Ballast::plan(Some(Ballast { step: 1 }), &data, &s, 0.7);
        // exact: the total is the highest load every cycle
        assert!(
            p.loads
                .iter()
                .all(|l| ((l.0 + l.1) / s.c - 107.0).abs() < 1e-9)
        );
        assert_eq!(p.bits, 3);
        // the enables of every toggled stage
        let edge = 0.5 * s.c_gate * 0.49;
        assert!((p.enable[0] - 7.0 * edge).abs() < 1e-24);
        // codes 7 → 3: the 4-stage group toggles
        assert!((p.enable[1] - 4.0 * edge).abs() < 1e-24);
        let coarse = Ballast::plan(Some(Ballast { step: 4 }), &data, &s, 0.7);
        assert!(
            coarse
                .loads
                .iter()
                .all(|l| ((l.0 + l.1) / s.c - 107.0).abs() <= 2.0 + 1e-9)
        );
        let none = Ballast::plan(None, &data, &s, 0.7);
        assert!(none.loads.iter().all(|l| l.1 == 0.0) && none.enable.iter().all(|e| *e == 0.0));
    }
}
