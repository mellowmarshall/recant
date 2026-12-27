#![doc = "Deterministic integer measurements from verified PISA-T executions."]

use super::{AllocConfig, AllocError, AllocatedRun, AllocatedSpatialPisa, verify_allocated};
use crate::metrics_format::escape_json_str;
use crate::spatial::SpatialRun;
use crate::spatial_opt::report::cell;
use recant_emu::encoding::decode;
use recant_mir::spatial::{SchedulePolicy, SpatialProgram, SpatialState};
use std::fmt::Write;

#[doc = "Verified measurements for one bank and policy. Steps exclude HALT attempts."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    #[doc = "Workload label."]
    pub network: String,
    #[doc = "Law L13 issue order policy."]
    pub policy: SchedulePolicy,
    #[doc = "Largest declared virtual file in the network."]
    pub virtual_regs: usize,
    #[doc = "Largest number of overlapping use intervals on one island."]
    pub peak: usize,
    #[doc = "Exclusive physical register limit per island."]
    pub physical_regs: usize,
    #[doc = "Actual baseline emulator register file size."]
    pub baseline_regs: usize,
    #[doc = "Baseline operand ceiling. The baseline keeps virtual files in RAM."]
    pub baseline_used_regs: usize,
    #[doc = "Total entries provisioned for all allocated machines, including their zero registers."]
    pub total_regs: usize,
    #[doc = "Highest architectural operand index plus one, including r0."]
    pub used_regs: usize,
    #[doc = "Dedicated spill words over all islands."]
    pub spill_slots: usize,
    #[doc = "Spilled operand writebacks during forward execution."]
    pub spills: usize,
    #[doc = "Spilled operand loads during forward execution."]
    pub unspills: usize,
    #[doc = "Words in baseline EXCH-RAM."]
    pub baseline_words: usize,
    #[doc = "Words in allocated EXCH-RAM."]
    pub words: usize,
    #[doc = "Successful baseline forward steps."]
    pub baseline_steps: usize,
    #[doc = "Successful allocated forward steps."]
    pub steps: usize,
    #[doc = "Successful allocated backward steps."]
    pub backward_steps: usize,
    #[doc = "True for full machine restoration, false for a verified commit refusal."]
    pub restored: bool,
}

impl Comparison {
    pub(super) fn measured(
        network: &str,
        policy: SchedulePolicy,
        image: &AllocatedSpatialPisa,
        before: &SpatialRun,
        after: &AllocatedRun,
    ) -> Self {
        let plan = &image.allocation;
        let pairs = image.spill_pairs();
        let used_regs = image
            .instructions
            .values()
            .flatten()
            .flat_map(|op| op.operands())
            .map(|r| r.index() + 1)
            .max()
            .unwrap_or(1);
        Self {
            network: network.into(),
            policy,
            virtual_regs: plan
                .islands
                .values()
                .map(|p| p.homes.len())
                .max()
                .unwrap_or(0),
            peak: plan
                .islands
                .values()
                .map(|p| p.live.peak)
                .max()
                .unwrap_or(0),
            physical_regs: plan.config.physical_regs,
            baseline_regs: before.machine.regs.len(),
            baseline_used_regs: before
                .machine
                .prog
                .iter()
                .flat_map(|&w| decode(w).operands())
                .map(|r| r.index() + 1)
                .max()
                .unwrap_or(1),
            total_regs: plan.islands.len() * plan.config.physical_regs,
            used_regs,
            spill_slots: plan.memory.regions.values().map(|r| r.len()).sum(),
            spills: pairs,
            unspills: pairs,
            baseline_words: before.machine.mem.len(),
            words: plan.memory.words,
            baseline_steps: before.forward_steps,
            steps: after.forward_steps,
            backward_steps: after.backward_steps,
            restored: after.restored,
        }
    }

    fn reverse(&self) -> &'static str {
        if self.restored { "restored" } else { "refused" }
    }
}

#[doc = "Run every requested workload and bank through all four deployed MIR policies."]
pub fn run_suite<'a>(
    cases: impl IntoIterator<Item = (&'a str, &'a SpatialProgram, &'a SpatialState)>,
    banks: &[usize],
) -> Result<Vec<Comparison>, AllocError> {
    let mut rows = Vec::new();
    for (name, program, initial) in cases {
        for &physical_regs in banks {
            for policy in SchedulePolicy::ALL {
                rows.push(verify_allocated(
                    name,
                    program,
                    initial,
                    policy,
                    AllocConfig { physical_regs },
                )?);
            }
        }
    }
    Ok(rows)
}

fn delta(after: usize, before: usize) -> i128 {
    after as i128 - before as i128
}

#[doc = "Serialize measured rows in sweep order. All numeric fields are integers."]
pub fn to_json(rows: &[Comparison]) -> String {
    let mut out = String::from(r#"{"schema":"recant.backend.spatial_alloc.v1","runs":["#);
    for (i, r) in rows.iter().enumerate() {
        if i != 0 {
            out.push_str(",\n");
        }
        out.push_str(r#"{"network":"#);
        escape_json_str(&r.network, &mut out);
        write!(out, concat!(
            r#","policy":"{:?}","virtual_regs":{},"peak":{},"baseline_regs":{},"physical_regs":{},"used_regs":{},"baseline_used_regs":{},"total_regs":{},"register_reduction":{},"#,
            r#""spill_slots":{},"spills":{},"unspills":{},"baseline_words":{},"words":{},"word_delta":{},"#,
            r#""baseline_steps":{},"steps":{},"step_overhead":{},"backward_steps":{},"reverse":"{}","mir_parity":true}}"#
        ), r.policy, r.virtual_regs, r.peak, r.baseline_regs, r.physical_regs, r.used_regs, r.baseline_used_regs, r.total_regs,
            delta(r.baseline_regs, r.physical_regs), r.spill_slots, r.spills, r.unspills,
            r.baseline_words, r.words, delta(r.words, r.baseline_words),
            r.baseline_steps, r.steps, delta(r.steps, r.baseline_steps), r.backward_steps, r.reverse()).unwrap();
    }
    out.push_str("]}\n");
    out
}

#[doc = "Render integer counts, signed word and step differences, and reverse status."]
pub fn to_markdown(rows: &[Comparison]) -> String {
    let mut out = String::from(
        "# Spatial register allocation\n\nBank sizes include r0 and apply to one island. The baseline uses one 32-entry emulator file for the network. Used compares the largest operand index plus one. Total counts all allocated banks. RAM and steps cover all islands. Steps exclude HALT attempts. Each spill and unspill pair covers one operand. Each row passed MIR parity.\n\n",
    );
    out.push_str("| Network | Policy | Virtual | Peak | Bank | Saved per bank | Used | Total | Slots | Spills | Unspills | RAM words | Δ words | Forward | Δ steps | Backward | Reverse |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n");
    for r in rows {
        writeln!(out, "| {} | {:?} | {} | {} | {} → {} | {} | {} → {} | {} | {} | {} | {} | {} → {} | {:+} | {} → {} | {:+} | {} | {} |",
            cell(&r.network), r.policy, r.virtual_regs, r.peak, r.baseline_regs, r.physical_regs,
            delta(r.baseline_regs, r.physical_regs), r.baseline_used_regs, r.used_regs, r.total_regs, r.spill_slots, r.spills, r.unspills,
            r.baseline_words, r.words, delta(r.words, r.baseline_words),
            r.baseline_steps, r.steps, delta(r.steps, r.baseline_steps), r.backward_steps, r.reverse()).unwrap();
    }
    out
}
