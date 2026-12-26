//! Compare measured interpreter paths with bidirectional analytical cost bounds.
//! Each activation includes all its callees. Repeated invocations of the same
//! procedure compete for a maximum, while the caller pays for every invocation.

mod render;

use crate::cost::ProcId;
use crate::cost_report::{self, ModelPricing, ProcCostReport};
use crate::interp::{self, Ran, Seen, State, Stop};
use crate::invert::Oriented;
use crate::ir::{Dir, FlagOp, Link, Module};
use crate::law_audit::validate_inputs;
use crate::target::TargetArch;
use crate::wf;

const ARCHES: usize = TargetArch::ALL.len();
type Prices = [u64; ARCHES];

/// Dynamic forward events across the whole call tree, including the attempted
/// step on an interpreter stop. Block ends are priced and counted separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventCounts {
    /// Instructions, including call and uncall.
    pub exec_instrs: u64,
    /// Control links at block ends.
    pub block_ends: u64,
    /// Exchanges and XOR reads.
    pub mem_ops: u64,
    /// Parks and wakes, including NullZero.
    pub park_wake_ops: u64,
    /// Erasure horizons in either direction.
    pub burn_ops: u64,
    /// I/O horizons in either direction.
    pub io_ops: u64,
}

impl EventCounts {
    fn record(&mut self, ran: Ran<'_>) {
        let Ran::Instr(instr) = ran else {
            self.block_ends += 1;
            return;
        };
        self.exec_instrs += 1;
        match instr {
            Oriented::Mem { .. } => self.mem_ops += 1,
            Oriented::Flag { op, .. } => match op {
                FlagOp::Park { .. } | FlagOp::Wake { .. } => self.park_wake_ops += 1,
                FlagOp::Burn | FlagOp::Unburn => self.burn_ops += 1,
                _ => self.io_ops += 1,
            },
            _ => {}
        }
    }
}

/// One forward run. A stopped run reports only its observed prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunCost {
    /// Zero-based input vector index.
    pub input_index: usize,
    /// Dynamic event counts.
    pub events: EventCounts,
    /// Execution, slot hold and park transition cost in TargetArch::ALL order.
    pub costs: [u64; ARCHES],
    /// Reason the run did not complete, if any.
    pub stop: Option<Stop>,
}

/// Comparison of an observed maximum against a procedure bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TightnessStatus {
    /// All observed activations completed within the bound.
    WithinBound,
    /// An observed activation or prefix exceeded the static bound.
    UnsoundOverrun,
    /// Static analysis refused the procedure.
    StaticUnbounded,
    /// No input executed this procedure.
    NotObserved,
    /// At least one activation stopped before returning.
    Incomplete,
}

/// One procedure and target model. The first input wins ties.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchTightness {
    /// Target model.
    pub arch: TargetArch,
    /// Joint total from the static cost report, absent on refusal.
    pub static_bound: Option<u64>,
    /// Highest observed inclusive activation price.
    pub dynamic_max: Option<u64>,
    /// Zero-based index of the maximizing input.
    pub witness_input: Option<usize>,
    /// Dynamic maximum divided by the static bound, with zero over zero equal to one.
    /// Missing for unobserved, unbounded or positive-over-zero comparisons.
    pub tightness_ratio: Option<f64>,
    /// Outcome including incomplete or missing evidence.
    pub status: TightnessStatus,
}

impl ArchTightness {
    fn new(arch: TargetArch, static_bound: Option<u64>) -> Self {
        Self {
            arch,
            static_bound,
            dynamic_max: None,
            witness_input: None,
            tightness_ratio: None,
            status: if static_bound.is_some() {
                TightnessStatus::NotObserved
            } else {
                TightnessStatus::StaticUnbounded
            },
        }
    }

    fn observe(&mut self, input: usize, price: u64, complete: bool) {
        if self.dynamic_max.is_none_or(|best| price > best) {
            self.dynamic_max = Some(price);
            self.witness_input = Some(input);
            self.tightness_ratio = match self.static_bound {
                Some(0) if price == 0 => Some(1.0),
                Some(0) | None => None,
                Some(bound) => Some(price as f64 / bound as f64),
            };
        }
        if let Some(bound) = self.static_bound {
            self.status = if self.dynamic_max.is_some_and(|maximum| maximum > bound) {
                TightnessStatus::UnsoundOverrun
            } else if !complete || self.status == TightnessStatus::Incomplete {
                TightnessStatus::Incomplete
            } else {
                TightnessStatus::WithinBound
            };
        }
    }
}

/// Per-activation maxima in canonical target order.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcTightness {
    /// Procedure table index, absent for main.
    pub proc_index: ProcId,
    /// Procedure name.
    pub name: String,
    /// Static refusal reason, if any.
    pub refusal: Option<String>,
    /// Per-model costs, ratios and witnesses.
    pub architectures: [ArchTightness; ARCHES],
}

impl ProcTightness {
    fn new(p: &ProcCostReport) -> Self {
        Self {
            proc_index: p.proc_index,
            name: p.name.clone(),
            refusal: p.refusal().map(|why| why.reason.clone()),
            architectures: TargetArch::ALL.map(|arch| {
                ArchTightness::new(arch, p.arch_projection(arch).map(|a| a.total_cost))
            }),
        }
    }

    fn observe(&mut self, input: usize, prices: Prices, complete: bool) {
        for (target, price) in self.architectures.iter_mut().zip(prices) {
            target.observe(input, price, complete);
        }
    }
}

/// Deterministic dynamic vs static cost certificate in analytical model units.
#[derive(Clone, Debug, PartialEq)]
pub struct TightnessReport {
    /// Entry procedure.
    pub main: ProcTightness,
    /// Procedure table, including unreachable procedures.
    pub procs: Vec<ProcTightness>,
    /// One measurement per supplied vector in input order.
    pub runs: Vec<RunCost>,
    /// Per-run execution cap.
    pub step_limit: u32,
    /// True only when every procedure was observed, bounded and within bounds.
    pub sound: bool,
}

impl TightnessReport {
    /// Canonical JSON in sorted member order.
    pub fn to_json(&self) -> String {
        render::json(self)
    }

    /// Markdown cost and event tables.
    pub fn to_markdown(&self) -> String {
        render::markdown(self)
    }

    fn all_within_bounds(&self) -> bool {
        self.runs.iter().all(|r| r.stop.is_none())
            && self.procs.iter().chain([&self.main]).all(|p| {
                p.architectures
                    .iter()
                    .all(|a| a.status == TightnessStatus::WithinBound)
            })
    }
}

/// A cost frame is pushed on the first step of an activation and popped on
/// its return. An abrupt stop drains open frames from the inside out.
#[derive(Default)]
struct Meter {
    stack: Vec<(ProcId, Prices)>,
    events: EventCounts,
    total: Prices,
}

fn add(sum: &mut Prices, prices: Prices) {
    for (s, price) in sum.iter_mut().zip(prices) {
        *s = s.saturating_add(price);
    }
}

impl Meter {
    fn step(
        &mut self,
        step: Seen<'_>,
        models: &[ModelPricing<'_>; ARCHES],
        report: &mut TightnessReport,
        input: usize,
    ) {
        self.events.record(step.ran);
        if self.stack.len() == step.depth {
            self.stack.push((step.proc, [0; ARCHES]));
        }
        let instr = match step.ran {
            Ran::Instr(i) => Some(i.to_instr()),
            Ran::End(_) => None,
        };
        let prices = models.each_ref().map(|m| m.total_cost(instr.as_ref()));
        add(&mut self.stack[step.depth].1, prices);
        if matches!(step.ran, Ran::End(Link::Ends(_))) {
            self.finish(report, input, true);
        }
    }

    fn finish(&mut self, report: &mut TightnessReport, input: usize, complete: bool) {
        let (proc, prices) = self.stack.pop().expect("active interpreter frame");
        match proc {
            Some(idx) => report.procs[idx].observe(input, prices, complete),
            None => {
                report.main.observe(input, prices, complete);
                self.total = prices;
            }
        }
        if let Some((_, parent)) = self.stack.last_mut() {
            add(parent, prices);
        }
    }
}

/// Run all flat stores through the bounded interpreter with empty I/O streams.
/// Invalid inputs and ill-formed modules return errors. Refused bounds, stops
/// and overruns remain visible in the returned certificate.
pub fn verify(m: &Module, inputs: &[Vec<u32>], step_limit: u32) -> Result<TightnessReport, String> {
    validate_inputs(m, inputs, step_limit)?;
    let c = wf::check(m).map_err(|errors| format!("ill-formed R-MIR: {}", errors[0]))?;
    let bounds = cost_report::report_checked(&m.main.name, &c);
    Ok(measure(&c, &bounds, inputs, step_limit))
}

fn measure(
    c: &wf::Checked<'_>,
    bounds: &cost_report::CostReport,
    inputs: &[Vec<u32>],
    step_limit: u32,
) -> TightnessReport {
    let m = c.module();
    let models = TargetArch::ALL.map(TargetArch::default_model);
    let pricing = models
        .each_ref()
        .map(|model| ModelPricing::new(model.as_ref(), m.vars.len()));
    let mut report = TightnessReport {
        main: ProcTightness::new(&bounds.main),
        procs: bounds.procs.iter().map(ProcTightness::new).collect(),
        runs: Vec::with_capacity(inputs.len()),
        step_limit,
        sound: false,
    };
    for (input_index, words) in inputs.iter().enumerate() {
        let start = State::flat(m.vars.len(), words).expect("validated width");
        let mut meter = Meter::default();
        let outcome = interp::run_bounded(c, Dir::Forward, step_limit, start, |step| {
            meter.step(step, &pricing, &mut report, input_index);
        });
        while !meter.stack.is_empty() {
            meter.finish(&mut report, input_index, false);
        }
        report.runs.push(RunCost {
            input_index,
            events: meter.events,
            costs: meter.total,
            stop: outcome.err(),
        });
    }
    report.sound = report.all_within_bounds();
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understated_callee_bound_invalidates_the_certificate() {
        let program = recant_syntax::parse("x procedure f x += 1 procedure main call f").unwrap();
        let m = crate::lower::lower(&program).unwrap();
        let c = wf::check(&m).unwrap();
        let mut bounds = cost_report::report_checked("main", &c);
        let cost_report::ProcCostBound::Bounded(rows) = &mut bounds.procs[0].bound else {
            panic!("expected finite bounds");
        };
        rows[0].total_cost = 0;
        let report = measure(&c, &bounds, &[vec![42]], 8);
        assert!(!report.sound);
        assert_eq!(
            report.main.architectures[0].status,
            TightnessStatus::WithinBound
        );
        let row = &report.procs[0].architectures[0];
        assert_eq!(row.status, TightnessStatus::UnsoundOverrun);
        assert_eq!(row.dynamic_max, Some(1));
        assert_eq!(row.witness_input, Some(0));
        assert_eq!(row.tightness_ratio, None);
    }

    #[test]
    fn overrun_survives_later_smaller_observations_and_zero_bounds() {
        for bound in [0, 5, u64::MAX - 1] {
            let mut row = ArchTightness::new(TargetArch::PisaT, Some(bound));
            row.observe(0, bound, true);
            assert_eq!(row.status, TightnessStatus::WithinBound);
            assert_eq!(row.tightness_ratio, Some(1.0));
            row.observe(1, bound + 1, true);
            row.observe(2, 0, false);
            assert_eq!(row.status, TightnessStatus::UnsoundOverrun);
            assert_eq!(row.witness_input, Some(1));
            assert_eq!(row.dynamic_max, Some(bound + 1));
            if bound == 0 {
                assert_eq!(row.tightness_ratio, None);
            }
        }
    }
}
