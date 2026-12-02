use crate::bank_cosim::Pattern;
use crate::bank_drift_trace::pwl;
use crate::bank_sustainer::{EDGE, FJ, Integral, Run, SAMPLES, SusBench};
use crate::bank_sustainer_trace::column;
use std::collections::BTreeMap;
use std::fmt::Write as _;

const ON: f64 = 20.0;
const OFF: f64 = 1e-12;
pub(crate) const VECTORS: [&str; 3] = ["v(lx0)", "v(lx1)", "v(eswitch)"];

#[derive(Debug, Clone, PartialEq)]
#[doc = "Cycle-by-cycle activity and load capacitance around the nominal reference load."]
pub struct LoadTrace {
    #[doc = "Fraction of nominal load capacitance added in active cycles and removed in idle cycles."]
    pub fraction: f64,
    #[doc = "Activity of each measured cycle, starting at its preceding low flat."]
    pub active: Vec<bool>,
}

impl LoadTrace {
    #[doc = "Alternating blocks of idle and active cycles. The block length must be positive."]
    pub fn periodic(fraction: f64, cycles: usize, block: usize) -> Self {
        Self {
            fraction,
            active: (0..cycles)
                .map(|i| !(i / block).is_multiple_of(2))
                .collect(),
        }
    }

    #[doc = "Use one input bit of the bank co-simulation's seeded adder operands as the activity flag."]
    pub fn seeded(fraction: f64, cycles: usize, seed: u64) -> Self {
        Self {
            fraction,
            active: Pattern::Seeded(seed)
                .combos(cycles)
                .into_iter()
                .map(|c| c[0])
                .collect(),
        }
    }

    pub(crate) fn circuit(&self, s: &SusBench, run: Run) -> Result<Option<LoadCircuit>, String> {
        if !(0.0..1.0).contains(&self.fraction) || self.active.len() != run.span {
            return Err(
                "load requires a fraction in [0, 1) and one state per measured cycle".into(),
            );
        }
        if self.fraction == 0.0 {
            return Ok(None);
        }
        let t = s.period();
        let mut deck = String::new();
        for (branch, initial_active) in [true, false].into_iter().enumerate() {
            let level = |active| if active { ON } else { OFF };
            let mut previous = initial_active;
            let mut points = vec![(0.0, level(previous))];
            for (j, &active) in self.active.iter().enumerate() {
                if active != previous {
                    let time = (run.start() as f64 + j as f64 - 0.5) * t;
                    points.extend([
                        (time - EDGE / 2.0, level(previous)),
                        (time + EDGE / 2.0, level(active)),
                    ]);
                    previous = active;
                }
            }
            deck.push_str(&pwl(&format!("Vlg{branch} gl{branch} 0"), &points));
            let _ = writeln!(
                deck,
                "BL{branch} l lx{branch} I=v(gl{branch})*(v(l)-v(lx{branch}))"
            );
        }
        Ok(Some(LoadCircuit {
            step_c: self.fraction * s.bank.load.c,
            conductance: deck,
            edges: self
                .active
                .windows(2)
                .enumerate()
                .filter(|(_, states)| states[0] != states[1])
                .map(|(cycle, _)| cycle * SAMPLES + SAMPLES / 2)
                .collect(),
        }))
    }
}

pub(crate) struct LoadCircuit {
    step_c: f64,
    conductance: String,
    edges: Vec<usize>,
}

impl LoadCircuit {
    pub(crate) fn elements(&self, nominal_c: f64, ic: f64) -> String {
        format!(
            "CL l 0 {:e} IC={ic:e}\nCLX0 lx0 0 {:e} IC={ic:e}\nCLX1 lx1 0 {:e} IC=0\n{}",
            nominal_c - self.step_c,
            self.step_c,
            self.step_c,
            self.conductance,
        )
    }

    pub(crate) fn integral(&self) -> Integral {
        Integral {
            name: "switch",
            expr: "v(gl0)*(v(l)-v(lx0))^2+v(gl1)*(v(l)-v(lx1))^2".into(),
            scale: FJ,
        }
    }

    pub(crate) fn read(
        &self,
        table: &BTreeMap<String, Vec<f64>>,
        rows: usize,
    ) -> Result<SwitchedLoad, String> {
        let [a, b, e] = VECTORS;
        Ok(SwitchedLoad {
            step_c: self.step_c,
            extra: [column(table, a, rows)?, column(table, b, rows)?],
            loss_fj: column(table, e, rows)?,
            edges: self.edges.clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SwitchedLoad {
    step_c: f64,
    extra: [Vec<f64>; 2],
    loss_fj: Vec<f64>,
    edges: Vec<usize>,
}

impl SwitchedLoad {
    pub(crate) fn loss(&self, a: usize, b: usize) -> f64 {
        (self.loss_fj[b] - self.loss_fj[a]) / FJ
    }

    pub(crate) fn peak_edge_heat(&self, a: usize, b: usize) -> f64 {
        self.edges
            .iter()
            .copied()
            .filter(|&j| a < j && j < b)
            .map(|j| self.loss(j - 1, j + 1))
            .fold(0.0, f64::max)
    }

    pub(crate) fn stored_correction(&self, j: usize, nominal_v: f64) -> f64 {
        let [a, b] = &self.extra;
        0.5 * self.step_c * (a[j].powi(2) + b[j].powi(2) - nominal_v.powi(2))
    }
}
