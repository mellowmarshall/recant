#![doc = "Deterministic multi-architecture hybrid pebbling comparison across TargetCostModel profiles."]

mod format;
pub(crate) use format::push_json_str;

use super::{pebble_with_model, pebble_with_park_model, resolve_callees};
use crate::ancilla;
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module};
use recant_mir::target::{TargetArch, TargetCostModel, instr_active_depth, main_exec_cost};
use recant_mir::{park, wf};
use std::collections::BTreeSet;

#[doc = "JSON schema identifier for multi-architecture pebbling comparison reports."]
pub const COMPARISON_SCHEMA: &str = "recant.opt.arch_comparison.v1";

#[doc = "Deterministic pebbling schedule metrics for one target architecture."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchScheduleMetrics {
    #[doc = "Evaluated target hardware architecture."]
    pub arch: TargetArch,
    #[doc = "Whether break-even idle-register parking was included."]
    pub with_park: bool,
    #[doc = "Whether the scheduled output passes `recant_mir::wf::check`."]
    pub wf_valid: bool,
    #[doc = "Whether the scheduled output passes both `wf::check` and `park::check`."]
    pub park_valid: bool,
    #[doc = "Clean-ancilla regions discovered in the input module."]
    pub regions_discovered: usize,
    #[doc = "Total `burn` instructions present in `main` of the scheduled output."]
    pub burn_count: usize,
    #[doc = "New `burn` instructions emitted by Pass 2 hybrid pebbling."]
    pub burns_added: usize,
    #[doc = "Clean-ancilla regions still reversibly uncomputed in `main` of the scheduled output."]
    pub uncompute_count: usize,
    #[doc = "Explicit backward `uncall` instructions remaining in `main` of the scheduled output."]
    pub uncall_count: usize,
    #[doc = "Reversible data operations eliminated by hybrid pebbling."]
    pub removed_ops: usize,
    #[doc = "Peak simultaneously active reversible clean-ancilla checkpoints in `main`."]
    pub checkpoint_depth: usize,
    #[doc = "Total target-model active depth across `main` of the scheduled output."]
    pub active_depth: u64,
    #[doc = "Baseline cost with every clean-ancilla region reversibly uncomputed."]
    pub all_recant_cost: u64,
    #[doc = "Cost with every clean-ancilla region irreversibly burned."]
    pub all_burn_cost: u64,
    #[doc = "Chosen schedule cost prior to idle-register parking."]
    pub cost_without_park: u64,
    #[doc = "Final total weighted cost of the chosen schedule."]
    pub total_cost: u64,
    #[doc = "Pure instruction execution cost of `main` excluding slot-hold and park transitions."]
    pub exec_cost: u64,
    #[doc = "Cost saved relative to the all-recant baseline."]
    pub cost_savings: u64,
    #[doc = "Peak `park`/`wake` pairs emitted."]
    pub peak_parks: usize,
    #[doc = "NullZero `parkz`/`wakez` pairs emitted."]
    pub zero_parks: usize,
    #[doc = "Total instructions in `main` of the scheduled output."]
    pub instruction_count: usize,
}

#[doc = "Evaluated schedule metrics paired with the scheduled output `Module`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchEvaluated {
    #[doc = "Structured schedule metrics for this architecture."]
    pub metrics: ArchScheduleMetrics,
    #[doc = "Scheduled `R-MIR` module produced under this target cost model."]
    pub module: Module,
}

#[doc = "Deterministic cross-architecture hybrid pebbling comparison report for one kernel."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchComparisonReport {
    #[doc = "Kernel identifier label."]
    pub kernel: String,
    #[doc = "Number of declared store variables in the input module."]
    pub var_count: usize,
    #[doc = "Number of full-word clean ancillas declared by the entry contract."]
    pub zero_ancilla_count: usize,
    #[doc = "Whether the input module passes `recant_mir::wf::check`."]
    pub input_wf_valid: bool,
    #[doc = "Peak simultaneously active clean-ancilla checkpoints in the input module."]
    pub input_checkpoint_depth: usize,
    #[doc = "Whether idle-register parking was enabled during comparison."]
    pub with_park: bool,
    #[doc = "Per-architecture schedule metrics in canonical evaluation order."]
    pub entries: Vec<ArchScheduleMetrics>,
}

fn uncompute_and_checkpoint_depth(m: &Module, zero: &[u32]) -> (usize, usize) {
    if wf::check(m).is_err() {
        return (0, 0);
    }
    let sums = ancilla::summarize(m);
    let mut uncompute_total = 0usize;
    let mut max_depth = 0usize;
    for b in &m.main.blocks {
        let entry = matches!(b.head, Link::Ends(_));
        let (updates, calls) = ancilla::regions_in(b, entry, zero, &sums);
        uncompute_total += updates.len() + calls.len();
        let mut events: Vec<(usize, i32)> = Vec::with_capacity((updates.len() + calls.len()) * 2);
        for a in &updates {
            if let (Some(&start), Some(&end)) = (a.chain.first(), a.chain.last()) {
                if start < end {
                    events.push((start, 1));
                    events.push((end, -1));
                } else {
                    max_depth = max_depth.max(1);
                }
            }
        }
        for c in &calls {
            if c.call < c.uncall {
                events.push((c.call, 1));
                events.push((c.uncall, -1));
            } else {
                max_depth = max_depth.max(1);
            }
        }
        events.sort_unstable_by_key(|&(pos, delta)| (pos, delta));
        let mut active = 0i32;
        for (_, delta) in events {
            active += delta;
            if active > 0 {
                max_depth = max_depth.max(active as usize);
            }
        }
    }
    (uncompute_total, max_depth)
}

#[doc = "Compute peak simultaneously active reversible clean-ancilla checkpoints in `m.main`."]
pub fn checkpoint_depth(m: &Module, zero: &[u32]) -> usize {
    uncompute_and_checkpoint_depth(m, zero).1
}

fn count_main_shape(m: &Module) -> (usize, usize, usize) {
    let mut burns = 0usize;
    let mut uncalls = 0usize;
    let mut instrs = 0usize;
    for b in &m.main.blocks {
        for i in &b.body {
            instrs += 1;
            match i {
                Instr::Flag {
                    op: FlagOp::Burn, ..
                } => burns += 1,
                Instr::Call {
                    dir: Dir::Backward, ..
                } => uncalls += 1,
                _ => {}
            }
        }
    }
    (burns, uncalls, instrs)
}

fn main_active_depth(m: &Module, model: &dyn TargetCostModel) -> (u64, u64) {
    let (_, callees) = resolve_callees(m, model);
    let exec = main_exec_cost(m, model, &callees);
    let depth = m
        .main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(0u64, |acc, i| {
            acc.saturating_add(instr_active_depth(i, model, &callees))
        });
    (exec, depth)
}

#[doc = "Evaluate a single `TargetCostModel` on `m` under entry contract `zero`."]
pub fn evaluate_model(
    m: &Module,
    zero: &[u32],
    model: &dyn TargetCostModel,
    with_park: bool,
) -> ArchEvaluated {
    let (
        out,
        regions_discovered,
        burns_added,
        removed_ops,
        all_recant_cost,
        all_burn_cost,
        cost_without_park,
        total_cost,
        peak_parks,
        zero_parks,
    ) = if with_park {
        let (out, rep) = pebble_with_park_model(m, zero, model);
        (
            out,
            rep.regions,
            rep.burns,
            rep.removed,
            rep.all_recant,
            rep.all_burn,
            rep.cost_without_park,
            rep.cost,
            rep.peak_parks,
            rep.zero_parks,
        )
    } else {
        let (out, rep) = pebble_with_model(m, zero, model);
        (
            out,
            rep.regions,
            rep.burns,
            rep.removed,
            rep.all_recant,
            rep.all_burn,
            rep.cost,
            rep.cost,
            0,
            0,
        )
    };
    let checked = wf::check(&out);
    let wf_valid = checked.is_ok();
    let park_valid = checked.is_ok_and(|c| park::check(&c).is_ok());
    let (burn_count, uncall_count, instruction_count) = count_main_shape(&out);
    let (uncompute_count, cp_depth) = uncompute_and_checkpoint_depth(&out, zero);
    let (exec_cost, active_depth) = main_active_depth(&out, model);
    let metrics = ArchScheduleMetrics {
        arch: model.arch(),
        with_park,
        wf_valid,
        park_valid,
        regions_discovered,
        burn_count,
        burns_added,
        uncompute_count,
        uncall_count,
        removed_ops,
        checkpoint_depth: cp_depth,
        active_depth,
        all_recant_cost,
        all_burn_cost,
        cost_without_park,
        total_cost,
        exec_cost,
        cost_savings: all_recant_cost.saturating_sub(total_cost),
        peak_parks,
        zero_parks,
        instruction_count,
    };
    ArchEvaluated {
        metrics,
        module: out,
    }
}

#[doc = "Compare `m` across an arbitrary slice of pluggable `TargetCostModel` implementations."]
pub fn compare_with_models(
    kernel: &str,
    m: &Module,
    zero: &[u32],
    models: &[&dyn TargetCostModel],
    with_park: bool,
) -> (ArchComparisonReport, Vec<ArchEvaluated>) {
    let input_wf_valid = wf::check(m).is_ok();
    let input_checkpoint_depth = checkpoint_depth(m, zero);
    let zero_ancilla_count = zero
        .iter()
        .take(m.vars.len())
        .filter(|&&mask| mask == u32::MAX)
        .count();
    let evaluated: Vec<ArchEvaluated> = models
        .iter()
        .map(|model| evaluate_model(m, zero, *model, with_park))
        .collect();
    let entries = evaluated.iter().map(|e| e.metrics.clone()).collect();
    let report = ArchComparisonReport {
        kernel: kernel.to_string(),
        var_count: m.vars.len(),
        zero_ancilla_count,
        input_wf_valid,
        input_checkpoint_depth,
        with_park,
        entries,
    };
    (report, evaluated)
}

#[doc = "Evaluate `m` across all four default `TargetArch` models and return both report and scheduled modules."]
pub fn compare_architectures_with_schedules(
    kernel: &str,
    m: &Module,
    zero: &[u32],
) -> (ArchComparisonReport, Vec<ArchEvaluated>) {
    let owned: Vec<Box<dyn TargetCostModel>> = TargetArch::ALL
        .iter()
        .map(|arch| arch.default_model())
        .collect();
    let refs: Vec<&dyn TargetCostModel> = owned.iter().map(|b| b.as_ref()).collect();
    compare_with_models(kernel, m, zero, &refs, false)
}

#[doc = "Evaluate `m` across all four default `TargetArch` models (`PisaT`, `Adiabatic2Lal`, `OpticalMzi`, `NativeHost`)."]
pub fn compare_architectures(kernel: &str, m: &Module, zero: &[u32]) -> ArchComparisonReport {
    compare_architectures_with_schedules(kernel, m, zero).0
}

#[doc = "Evaluate `m` with combined pebbling and idle parking across all four default `TargetArch` models, returning schedules."]
pub fn compare_architectures_with_park_schedules(
    kernel: &str,
    m: &Module,
    zero: &[u32],
) -> (ArchComparisonReport, Vec<ArchEvaluated>) {
    let owned: Vec<Box<dyn TargetCostModel>> = TargetArch::ALL
        .iter()
        .map(|arch| arch.default_model())
        .collect();
    let refs: Vec<&dyn TargetCostModel> = owned.iter().map(|b| b.as_ref()).collect();
    compare_with_models(kernel, m, zero, &refs, true)
}

#[doc = "Evaluate `m` with combined pebbling and idle parking across all four default `TargetArch` models."]
pub fn compare_architectures_with_park(
    kernel: &str,
    m: &Module,
    zero: &[u32],
) -> ArchComparisonReport {
    compare_architectures_with_park_schedules(kernel, m, zero).0
}

impl ArchComparisonReport {
    #[doc = "Look up the metrics entry for `arch`."]
    pub fn entry(&self, arch: TargetArch) -> Option<&ArchScheduleMetrics> {
        self.entries.iter().find(|e| e.arch == arch)
    }

    #[doc = "Return true when every evaluated architecture schedule passes `wf::check` and `park::check`."]
    pub fn all_valid(&self) -> bool {
        self.entries.iter().all(|e| e.wf_valid && e.park_valid)
    }

    #[doc = "Count distinct schedule behavior signatures across all evaluated architectures."]
    pub fn distinct_profiles(&self) -> usize {
        let sigs: BTreeSet<_> = self
            .entries
            .iter()
            .map(|e| {
                (
                    e.burn_count,
                    e.uncompute_count,
                    e.uncall_count,
                    e.removed_ops,
                    e.checkpoint_depth,
                    e.peak_parks,
                    e.zero_parks,
                )
            })
            .collect();
        sigs.len()
    }

    #[doc = "Serialize this comparison report as one deterministic RFC 8259 JSON string."]
    pub fn to_json(&self) -> String {
        format::render_json(self)
    }

    #[doc = "Render a deterministic human-readable multi-architecture summary table."]
    pub fn render_table(&self) -> String {
        format::render_table(self)
    }
}
