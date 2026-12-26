#![doc = "Lazy multi-architecture cost projections and charge-audit formatting for `Energy`."]

use crate::energy::Energy;
use crate::json::{Json, number, object, string};
use recant_mir::charge_audit::ChargeAudit;
use recant_mir::cost_report::{
    self, ArchCostProjection, ArchRankEntry, BlamedRefusal, CostTerm, OpBreakdown, OpCostEntry,
    ProcCostBound, ProcCostReport, SymbolicCost,
};
use recant_mir::cost_target::Projection;
use recant_mir::target::TargetArch;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) const CODE_LENS_TELEMETRY_SCHEMA: &str = "recant.lsp.code_lens_telemetry.v1";

pub(crate) enum AggregatedProc {
    Bounded {
        projections: Vec<ArchCostProjection>,
        ranking: Vec<ArchRankEntry>,
        specializations: usize,
    },
    Unbounded {
        refusal: BlamedRefusal,
    },
    Skipped,
}

#[doc = "Human-readable architecture display name matching `recant_mir::target::TargetArch`."]
pub(crate) fn arch_label(arch: TargetArch) -> &'static str {
    match arch {
        TargetArch::PisaT => "PISA-T",
        TargetArch::Adiabatic2Lal => "Adiabatic 2LAL/S2LAL",
        TargetArch::OpticalMzi => "Photonic MZI",
        TargetArch::NativeHost => "Native Host",
    }
}

fn max_entry(lhs: OpCostEntry, rhs: OpCostEntry) -> OpCostEntry {
    OpCostEntry {
        count: lhs.count.max(rhs.count),
        cost: lhs.cost.max(rhs.cost),
    }
}

fn max_breakdown(lhs: OpBreakdown, rhs: OpBreakdown) -> OpBreakdown {
    OpBreakdown {
        arithmetic: max_entry(lhs.arithmetic, rhs.arithmetic),
        xor_swap: max_entry(lhs.xor_swap, rhs.xor_swap),
        control: max_entry(lhs.control, rhs.control),
        memory: max_entry(lhs.memory, rhs.memory),
        call_uncall: max_entry(lhs.call_uncall, rhs.call_uncall),
        park_wake: max_entry(lhs.park_wake, rhs.park_wake),
        burn: max_entry(lhs.burn, rhs.burn),
        io: max_entry(lhs.io, rhs.io),
    }
}

fn max_projection(lhs: Projection, rhs: Projection) -> Projection {
    Projection {
        arch: lhs.arch,
        events: lhs.events.max(rhs.events),
        event_cost: lhs.event_cost.max(rhs.event_cost),
        execution_cost: lhs.execution_cost.max(rhs.execution_cost),
        weighted_cost: lhs.weighted_cost.max(rhs.weighted_cost),
        burn_penalty: lhs.burn_penalty.max(rhs.burn_penalty),
        reversible_op_cost: lhs.reversible_op_cost.max(rhs.reversible_op_cost),
        memory_cost: lhs.memory_cost.max(rhs.memory_cost),
        depth: lhs.depth.max(rhs.depth),
        hold_cost: lhs.hold_cost.max(rhs.hold_cost),
    }
}

fn merge_arch_projections(
    lhs: &ArchCostProjection,
    rhs: &ArchCostProjection,
    spec_count: usize,
) -> ArchCostProjection {
    let projection = max_projection(lhs.projection, rhs.projection);
    let breakdown = max_breakdown(lhs.breakdown, rhs.breakdown);
    let total_cost = lhs.total_cost.max(rhs.total_cost);
    let terms: Vec<CostTerm> = lhs
        .symbolic
        .terms
        .iter()
        .zip(&rhs.symbolic.terms)
        .map(|(a, b)| CostTerm {
            category: a.category,
            count: a.count.max(b.count),
            weight_formula: a.weight_formula.clone(),
            cost: a.cost.max(b.cost),
        })
        .collect();
    let expression = format!(
        "max across {spec_count} specializations: exec({}) + hold({} * {}_slots * {}_depth = {}) + park_wake({}) => total({}) [analytical]",
        projection.execution_cost,
        lhs.symbolic.hold_per_slot_step,
        lhs.symbolic.var_slots,
        projection.depth,
        projection.hold_cost,
        breakdown.park_wake.cost,
        total_cost
    );
    ArchCostProjection {
        arch: lhs.arch,
        provenance: lhs.provenance.clone(),
        projection,
        breakdown,
        total_cost,
        symbolic: SymbolicCost {
            expression,
            terms,
            var_slots: lhs.symbolic.var_slots,
            hold_per_slot_step: lhs.symbolic.hold_per_slot_step,
        },
    }
}

#[doc = "Aggregate one or more lowered procedure cost reports into a single worst-case bound."]
pub(crate) fn aggregate_proc_reports(procs: &[&ProcCostReport]) -> Option<AggregatedProc> {
    let first = *procs.first()?;
    if procs.len() == 1 {
        return Some(match &first.bound {
            ProcCostBound::Bounded(list) => AggregatedProc::Bounded {
                projections: list.clone(),
                ranking: first.ranking(),
                specializations: 1,
            },
            ProcCostBound::Unbounded(refusal) => AggregatedProc::Unbounded {
                refusal: refusal.clone(),
            },
            ProcCostBound::Skipped => AggregatedProc::Skipped,
        });
    }
    let mut merged: Option<Vec<ArchCostProjection>> = None;
    for proc in procs {
        match &proc.bound {
            ProcCostBound::Unbounded(refusal) => {
                return Some(AggregatedProc::Unbounded {
                    refusal: refusal.clone(),
                });
            }
            ProcCostBound::Skipped => return Some(AggregatedProc::Skipped),
            ProcCostBound::Bounded(list) => match &mut merged {
                None => merged = Some(list.clone()),
                Some(acc) => {
                    for (slot, next) in acc.iter_mut().zip(list) {
                        *slot = merge_arch_projections(slot, next, procs.len());
                    }
                }
            },
        }
    }
    let projections = merged?;
    let ranking = cost_report::rank_projections(&projections);
    Some(AggregatedProc::Bounded {
        projections,
        ranking,
        specializations: procs.len(),
    })
}

fn flag_state(ok: bool) -> &'static str {
    if ok { "ok" } else { "fail" }
}

fn charge_audit_line(energy: &Energy, audit: &ChargeAudit, name: &str) -> String {
    let involutive = audit.involution.holds
        && audit.involution.inverse_wf_valid
        && audit.involution.inverse_park_valid;
    let mut burn_ops = 0u64;
    let mut park_ops = 0u64;
    let mut wake_ops = 0u64;
    let mut worst_burn = None::<u64>;
    let mut unbounded_burn = false;
    for proc in std::iter::once(&audit.main).chain(&audit.procs) {
        if energy.origin_of(&proc.name) == name {
            burn_ops = burn_ops.max(proc.burn_ops);
            park_ops = park_ops.max(proc.park_ops);
            wake_ops = wake_ops.max(proc.wake_ops);
            if let Some(words) = proc.worst_case_burn_words {
                worst_burn = Some(worst_burn.map_or(words, |prev| prev.max(words)));
            }
            if proc.burn_unbounded_reason.is_some() {
                unbounded_burn = true;
            }
        }
    }
    let mut line = format!("- Charge audit: `{}` (", audit.classification.as_str());
    if unbounded_burn {
        line.push_str("proc burn: unbounded; ");
    } else if burn_ops > 0 || park_ops > 0 || wake_ops > 0 || worst_burn.is_some_and(|w| w > 0) {
        let _ = write!(
            line,
            "proc burn ops: {burn_ops}, worst burn words: {}, park: {park_ops}, wake: {wake_ops}; ",
            worst_burn.unwrap_or(0)
        );
    }
    let _ = write!(
        line,
        "wf: {}, park: {}, involutive: {})",
        flag_state(audit.wf_valid),
        flag_state(audit.park_valid),
        flag_state(involutive)
    );
    line
}

impl Energy {
    pub(crate) fn aggregate_proc(&self, name: &str) -> Option<AggregatedProc> {
        let report = self.cost_report();
        let matching: Vec<&ProcCostReport> = std::iter::once(&report.main)
            .chain(&report.procs)
            .filter(|proc| self.origin_of(&proc.name) == name)
            .collect();
        aggregate_proc_reports(&matching)
    }

    pub(crate) fn procedure_multiarch_hover(&self, name: &str) -> Option<String> {
        let aggregated = self.aggregate_proc(name)?;
        let audit = self.charge_audit();
        let mut out = String::new();
        match aggregated {
            AggregatedProc::Bounded {
                projections,
                ranking,
                specializations,
            } => {
                if specializations > 1 {
                    let _ = writeln!(
                        out,
                        "Multi-architecture cost projections across {specializations} specializations (analytical static model; not measured hardware energy):"
                    );
                } else {
                    out.push_str(
                        "Multi-architecture cost projections (analytical static model; not measured hardware energy):\n",
                    );
                }
                for item in &projections {
                    let _ = writeln!(
                        out,
                        "- `{}` ({}): total {} (exec {}, hold {}, burn {}, depth {})",
                        item.arch.name(),
                        arch_label(item.arch),
                        item.total_cost,
                        item.projection.execution_cost,
                        item.projection.hold_cost,
                        item.projection.burn_penalty,
                        item.projection.depth
                    );
                }
                if !ranking.is_empty() {
                    let order = ranking
                        .iter()
                        .map(|entry| format!("`{}` ({})", entry.arch.name(), entry.total_cost))
                        .collect::<Vec<_>>()
                        .join(" -> ");
                    let _ = writeln!(out, "- Ranking (lowest model cost): {order}");
                }
            }
            AggregatedProc::Unbounded { refusal } => {
                out.push_str(
                    "Multi-architecture cost projections (analytical static model; not measured hardware energy):\n",
                );
                let _ = writeln!(
                    out,
                    "- Status: unbounded (`{}`) — {}",
                    refusal.kind.as_str(),
                    refusal.reason
                );
            }
            AggregatedProc::Skipped => {
                out.push_str(
                    "Multi-architecture cost projections (analytical static model; not measured hardware energy):\n- Status: skipped\n",
                );
            }
        }
        out.push_str(&charge_audit_line(self, &audit, name));
        Some(out)
    }

    pub(crate) fn unbounded_lens_title(&self, name: &str) -> Option<String> {
        match self.aggregate_proc(name)? {
            AggregatedProc::Unbounded { .. } => {
                let audit = self.charge_audit();
                Some(format!("unbounded · {}", audit.classification.as_str()))
            }
            AggregatedProc::Bounded { .. } | AggregatedProc::Skipped => None,
        }
    }

    pub(crate) fn lens_data(&self, name: &str) -> Option<Json> {
        let aggregated = self.aggregate_proc(name)?;
        let audit = self.charge_audit();
        let charge_class = audit.classification.as_str();
        let provenance = object([
            ("kind", string("analytical_static_model")),
            ("measured_hardware_energy", Json::Bool(false)),
        ]);
        match aggregated {
            AggregatedProc::Bounded {
                projections,
                ranking,
                ..
            } => {
                let best = ranking.first();
                let mut proj_map = BTreeMap::new();
                let mut parts = Vec::with_capacity(projections.len());
                for item in &projections {
                    proj_map.insert(item.arch.name().to_owned(), number(item.total_cost));
                    parts.push(format!("{}: {}", item.arch.name(), item.total_cost));
                }
                let best_label = best.map_or_else(
                    || "none".to_owned(),
                    |entry| format!("{} ({})", entry.arch.name(), entry.total_cost),
                );
                let summary = format!(
                    "{charge_class} · best {best_label} · {} (analytical static model)",
                    parts.join(", ")
                );
                Some(object([
                    ("schema", string(CODE_LENS_TELEMETRY_SCHEMA)),
                    ("procedure", string(name)),
                    ("bounded", Json::Bool(true)),
                    ("charge_classification", string(charge_class)),
                    (
                        "best_arch",
                        best.map_or(Json::Null, |entry| string(entry.arch.name())),
                    ),
                    (
                        "best_total_cost",
                        best.map_or(Json::Null, |entry| number(entry.total_cost)),
                    ),
                    ("summary", string(summary)),
                    ("projections", Json::Object(proj_map)),
                    ("provenance", provenance),
                ]))
            }
            AggregatedProc::Unbounded { refusal } => {
                let kind = refusal.kind.as_str();
                let summary =
                    format!("{charge_class} · unbounded ({kind}) (analytical static model)");
                Some(object([
                    ("schema", string(CODE_LENS_TELEMETRY_SCHEMA)),
                    ("procedure", string(name)),
                    ("bounded", Json::Bool(false)),
                    ("charge_classification", string(charge_class)),
                    ("best_arch", Json::Null),
                    ("best_total_cost", Json::Null),
                    ("refusal_kind", string(kind)),
                    ("summary", string(summary)),
                    ("projections", Json::Null),
                    ("provenance", provenance),
                ]))
            }
            AggregatedProc::Skipped => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::lower::SourceMap;
    use std::collections::HashMap;

    #[test]
    fn multiarch_report_and_audit_are_computed_lazily_and_cached() {
        let module =
            recant_mir::parse::parse("vars x\nproc main\nbegin(%0)\n  %1 := %0 += 1\n  end(%1)\n")
                .expect("valid rmir");
        let map = SourceMap {
            main: Vec::new(),
            procs: Vec::new(),
        };
        let energy = Energy::new(module, map, HashMap::new());
        assert!(!energy.has_cached_report());
        assert!(!energy.has_cached_audit());

        let hover = energy.procedure("main").expect("main hover");
        assert!(hover.contains("Worst-case energy events: data: 1"));
        assert!(hover.contains("`pisa-t` (PISA-T):"));
        assert!(hover.contains("Charge audit: `ZeroBurn`"));
        assert!(energy.has_cached_report());
        assert!(energy.has_cached_audit());
    }
}
