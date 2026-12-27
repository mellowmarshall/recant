#![doc = "Reprice only the linear taps of an actual forward run. Optical accumulation leaves bias access, control, park switches, requantization and all gates electrical."]

use super::{Arch, Mapping, ParkedWeightConfig, TCN_RMIR_FUEL, TcnRoofline};
use recant_mir::interp::{self, Ran, State};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Module};
use recant_mir::target::{Adiabatic2LalCostModel, OpticalMziCostModel};

#[derive(Clone, Debug, Default)]
pub(super) struct Work {
    pub parameters: usize,
    pub policy: &'static str,
    pub words: usize,
    pub duty: f64,
    pub steps: u64,
    pub linear_updates: u64,
    pub compute_fj: u64,
    pub compute_ps: u64,
}

impl Work {
    pub fn classifier(
        report: TcnRoofline,
        config: ParkedWeightConfig,
        module: &Module,
        start: &[u32],
        taps: u64,
        mapping: Mapping,
    ) -> Result<Self, String> {
        let policy = match config {
            ParkedWeightConfig::SharedValues => "SharedValues",
            ParkedWeightConfig::PerWeight => "PerWeight",
        };
        let work = Self {
            parameters: report.parameter_count,
            policy,
            words: report.lifecycle.parked_weight_words,
            duty: report.lifecycle.park_duty_cycle_frac,
            ..Self::default()
        };
        work.measure(module, start, taps, mapping)
    }

    /// One model unit is assumed to cost one fJ. One step includes a block
    /// end or an instruction, exactly as in the two lifecycle observers.
    /// Each tap executes four times. The MAC is called and uncalled both
    /// when computing the tensor and when uncomputing it.
    pub fn measure(
        mut self,
        module: &Module,
        start: &[u32],
        taps: u64,
        mapping: Mapping,
    ) -> Result<Self, String> {
        if !(0.0..=1.0).contains(&self.duty) {
            return Err("invalid park duty cycle".into());
        }
        let checked =
            recant_mir::wf::check(module).map_err(|e| format!("invalid inference {e:?}"))?;
        let state = State::flat(module.vars.len(), start).ok_or("invalid inference store")?;
        let c = Adiabatic2LalCostModel::default();
        let mut updates = 0;
        interp::run_seen(&checked, Dir::Forward, TCN_RMIR_FUEL, 0, state, |step| {
            self.steps += 1;
            self.compute_fj += match step.ran {
                Ran::End(_) | Ran::Instr(Oriented::Call { .. }) => c.control_op,
                Ran::Instr(Oriented::Update { .. }) => {
                    updates += 1;
                    c.rev_op
                }
                Ran::Instr(Oriented::Swap { .. }) => c.swap_op,
                Ran::Instr(Oriented::Mem { .. }) => c.memory_op,
                Ran::Instr(Oriented::Flag { op, .. }) => match op {
                    FlagOp::Park { z: true } | FlagOp::Wake { z: true } => c.parkz_switch,
                    FlagOp::Park { z: false } | FlagOp::Wake { z: false } => c.park_switch,
                    _ => 0,
                },
            };
        })
        .map_err(|e| format!("inference stopped {e:?}"))?;
        self.linear_updates = 4 * taps;
        if self.linear_updates > updates {
            return Err("projection exceeds executed updates".into());
        }
        if mapping.linear == Arch::OpticalMzi {
            let mesh = OpticalMziCostModel::default();
            self.compute_fj -= self.linear_updates * c.rev_op;
            self.compute_fj += self.linear_updates * mesh.active_mzi_op;
        }
        self.compute_ps = (self.steps - self.linear_updates) * mapping.electrical.period_ps()
            + self.linear_updates * mapping.linear.period_ps();
        Ok(self)
    }

    /// A parked weight retains one eighth of active rail pressure. Recover
    /// integer word-steps from the measured fraction before charging either state.
    pub fn retention_eighth_fj(&self) -> u64 {
        let total = self.steps * self.words as u64;
        let parked = (self.duty * total as f64).round() as u64;
        let active = total - parked;
        let rail = Adiabatic2LalCostModel::default().rail_pressure;
        rail * (8 * active + parked)
    }
}
