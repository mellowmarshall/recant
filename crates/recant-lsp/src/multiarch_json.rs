#![doc = "Canonical RFC 8259 JSON encoders for multi-architecture cost and charge-audit LSP payloads."]

use crate::energy::Energy;
use crate::energy_multiarch::arch_label;
use crate::json::{Json, number, object, string};
use recant_mir::charge_audit::{ChargeSite, OpRatioSummary, ProcChargeSummary};
use recant_mir::cost::{CLASSES, Refused};
use recant_mir::cost_report::{
    ArchCostProjection, ArchRankEntry, BlamedRefusal, OpBreakdown, OpCostEntry, ProcCostBound,
    ProcCostReport, ReportProvenance,
};
use recant_mir::interp::Site;
use recant_mir::ir::Dir;
use std::collections::BTreeMap;

#[doc = "Encode a finite `f64` as RFC 8259 JSON, mapping non-finite floats to `null`."]
pub(crate) fn float_json(value: f64) -> Json {
    if !value.is_finite() {
        return Json::Null;
    }
    let normalized = if value == 0.0 { 0.0 } else { value };
    Json::Number(normalized.to_string())
}

pub(crate) fn opt_float_json(value: Option<f64>) -> Json {
    value.map_or(Json::Null, float_json)
}

pub(crate) fn opt_str(value: Option<&str>) -> Json {
    value.map_or(Json::Null, string)
}

pub(crate) fn opt_usize(value: Option<usize>) -> Json {
    value.map_or(Json::Null, number)
}

pub(crate) fn opt_u64(value: Option<u64>) -> Json {
    value.map_or(Json::Null, number)
}

pub(crate) fn opt_bool(value: Option<bool>) -> Json {
    value.map_or(Json::Null, Json::Bool)
}

pub(crate) fn encode_provenance(provenance: &ReportProvenance) -> Json {
    object([
        ("kind", string(provenance.kind)),
        (
            "measured_hardware_energy",
            Json::Bool(provenance.measured_hardware_energy),
        ),
        ("disclaimer", string(provenance.disclaimer)),
    ])
}

fn encode_op_entry(entry: OpCostEntry) -> Json {
    object([("count", number(entry.count)), ("cost", number(entry.cost))])
}

fn encode_breakdown(breakdown: OpBreakdown) -> Json {
    object([
        ("arithmetic", encode_op_entry(breakdown.arithmetic)),
        ("xor_swap", encode_op_entry(breakdown.xor_swap)),
        ("control", encode_op_entry(breakdown.control)),
        ("memory", encode_op_entry(breakdown.memory)),
        ("call_uncall", encode_op_entry(breakdown.call_uncall)),
        ("park_wake", encode_op_entry(breakdown.park_wake)),
        ("burn", encode_op_entry(breakdown.burn)),
        ("io", encode_op_entry(breakdown.io)),
    ])
}

pub(crate) fn encode_projection(item: &ArchCostProjection) -> Json {
    let mut events = BTreeMap::new();
    for (idx, class_name) in CLASSES.iter().enumerate() {
        events.insert(
            (*class_name).to_owned(),
            number(item.projection.events.0[idx]),
        );
    }
    let terms = item
        .symbolic
        .terms
        .iter()
        .map(|term| {
            object([
                ("category", string(term.category)),
                ("count", number(term.count)),
                ("weight_formula", string(&term.weight_formula)),
                ("cost", number(term.cost)),
            ])
        })
        .collect();
    object([
        ("arch", string(item.arch.name())),
        ("label", string(arch_label(item.arch))),
        (
            "provenance",
            object([
                ("model_id", string(item.provenance.model_id)),
                ("provenance_class", string(item.provenance.provenance_class)),
                ("units", string(item.provenance.units)),
                ("notes", string(item.provenance.notes)),
            ]),
        ),
        ("events", Json::Object(events)),
        ("event_cost", number(item.projection.event_cost)),
        ("execution_cost", number(item.projection.execution_cost)),
        ("weighted_cost", number(item.projection.weighted_cost)),
        ("burn_penalty", number(item.projection.burn_penalty)),
        (
            "reversible_op_cost",
            number(item.projection.reversible_op_cost),
        ),
        ("memory_cost", number(item.projection.memory_cost)),
        ("depth", number(item.projection.depth)),
        ("hold_cost", number(item.projection.hold_cost)),
        ("total_cost", number(item.total_cost)),
        ("breakdown", encode_breakdown(item.breakdown)),
        (
            "symbolic",
            object([
                ("expression", string(&item.symbolic.expression)),
                ("var_slots", number(item.symbolic.var_slots)),
                (
                    "hold_per_slot_step",
                    number(item.symbolic.hold_per_slot_step),
                ),
                ("terms", Json::Array(terms)),
            ]),
        ),
    ])
}

pub(crate) fn encode_ranking(ranks: &[ArchRankEntry]) -> Json {
    Json::Array(
        ranks
            .iter()
            .map(|entry| {
                object([
                    ("rank", number(entry.rank)),
                    ("arch", string(entry.arch.name())),
                    ("label", string(arch_label(entry.arch))),
                    ("total_cost", number(entry.total_cost)),
                    ("weighted_cost", number(entry.weighted_cost)),
                    ("execution_cost", number(entry.execution_cost)),
                    ("burn_penalty", number(entry.burn_penalty)),
                    ("depth", number(entry.depth)),
                    ("relative_to_best", opt_float_json(entry.relative_to_best)),
                ])
            })
            .collect(),
    )
}

pub(crate) fn encode_site(site: Site) -> Json {
    match site {
        Site::Instr(block, idx) => object([
            ("kind", string("instr")),
            ("block", number(block)),
            ("instr_index", number(idx)),
        ]),
        Site::Head(block) => object([
            ("kind", string("head")),
            ("block", number(block)),
            ("instr_index", Json::Null),
        ]),
        Site::Tail(block) => object([
            ("kind", string("tail")),
            ("block", number(block)),
            ("instr_index", Json::Null),
        ]),
    }
}

fn dir_name(dir: Dir) -> &'static str {
    match dir {
        Dir::Forward => "forward",
        Dir::Backward => "backward",
    }
}

fn refused_name(refused: Refused) -> &'static str {
    match refused {
        Refused::Uncall => "uncall",
        Refused::Guard => "guard",
        Refused::Step => "step",
        Refused::Tree => "tree",
    }
}

pub(crate) fn encode_refusal(refusal: &BlamedRefusal) -> Json {
    object([
        ("kind", string(refusal.kind.as_str())),
        ("site", encode_site(refusal.site)),
        ("callee_index", opt_usize(refusal.callee_index)),
        ("callee_name", opt_str(refusal.callee_name.as_deref())),
        ("direction", opt_str(refusal.direction.map(dir_name))),
        ("refused", opt_str(refusal.refused.map(refused_name))),
        (
            "other_direction_bounded",
            opt_bool(refusal.other_direction_bounded),
        ),
        ("reason", string(&refusal.reason)),
        ("blamed_ir", opt_str(refusal.blamed_ir.as_deref())),
    ])
}

pub(crate) fn encode_proc_cost(energy: &Energy, proc: &ProcCostReport) -> Json {
    let source_name = energy.origin_of(&proc.name);
    let (status, projections, ranking, refusal) = match &proc.bound {
        ProcCostBound::Bounded(list) => (
            "bounded",
            Json::Array(list.iter().map(encode_projection).collect()),
            encode_ranking(&proc.ranking()),
            Json::Null,
        ),
        ProcCostBound::Unbounded(reason) => (
            "unbounded",
            Json::Array(Vec::new()),
            Json::Array(Vec::new()),
            encode_refusal(reason),
        ),
        ProcCostBound::Skipped => (
            "skipped",
            Json::Array(Vec::new()),
            Json::Array(Vec::new()),
            Json::Null,
        ),
    };
    object([
        ("proc_index", opt_usize(proc.proc_index)),
        ("name", string(&proc.name)),
        ("source_name", string(source_name)),
        ("block_count", number(proc.block_count)),
        ("instr_count", number(proc.instr_count)),
        ("status", string(status)),
        ("projections", projections),
        ("ranking", ranking),
        ("refusal", refusal),
    ])
}

pub(crate) fn encode_charge_site(energy: &Energy, site: &ChargeSite) -> Json {
    object([
        ("proc_index", opt_usize(site.proc_index)),
        ("proc_name", string(&site.proc_name)),
        ("source_name", string(energy.origin_of(&site.proc_name))),
        ("block", number(site.block)),
        ("instr_index", number(site.instr_index)),
        ("kind", string(site.kind.as_str())),
        ("group", string(site.kind.group())),
        ("slot", opt_usize(site.slot)),
        ("var_name", opt_str(site.var_name.as_deref())),
        ("src_value", number(site.src_value)),
        ("dst_value", number(site.dst_value)),
        ("instruction", string(&site.instruction)),
    ])
}

pub(crate) fn encode_proc_charge(
    energy: &Energy,
    proc: &ProcChargeSummary,
    sites: &[&ChargeSite],
) -> Json {
    let rules = proc
        .var_rules
        .iter()
        .map(|rule| {
            object([
                ("slot", number(rule.slot)),
                ("var_name", string(&rule.var_name)),
                ("call_need", string(&rule.call_need)),
                ("call_gives", string(&rule.call_gives)),
                ("uncall_need", string(&rule.uncall_need)),
                ("uncall_gives", string(&rule.uncall_gives)),
                ("borrowed", Json::Bool(rule.borrowed)),
            ])
        })
        .collect();
    object([
        ("proc_index", opt_usize(proc.proc_index)),
        ("name", string(&proc.name)),
        ("source_name", string(energy.origin_of(&proc.name))),
        ("ssa_value_count", number(proc.ssa_value_count)),
        ("clean_exit_values", number(proc.clean_exit_values)),
        ("all_values_clean", Json::Bool(proc.all_values_clean)),
        ("summary_settled", Json::Bool(proc.summary_settled)),
        ("reversible_ops", number(proc.reversible_ops)),
        ("burn_ops", number(proc.burn_ops)),
        ("park_ops", number(proc.park_ops)),
        ("wake_ops", number(proc.wake_ops)),
        ("io_ops", number(proc.io_ops)),
        ("worst_case_burn_words", opt_u64(proc.worst_case_burn_words)),
        (
            "burn_unbounded_reason",
            opt_str(proc.burn_unbounded_reason.as_deref()),
        ),
        (
            "sites",
            Json::Array(
                sites
                    .iter()
                    .map(|site| encode_charge_site(energy, site))
                    .collect(),
            ),
        ),
        ("var_rules", Json::Array(rules)),
    ])
}

pub(crate) fn encode_op_ratios(ratios: &OpRatioSummary) -> Json {
    object([
        ("reversible_data_ops", number(ratios.reversible_data_ops)),
        ("memory_ops", number(ratios.memory_ops)),
        ("call_ops", number(ratios.call_ops)),
        ("park_wake_ops", number(ratios.park_wake_ops)),
        ("reversible_ops", number(ratios.reversible_ops)),
        ("burn_ops", number(ratios.burn_ops)),
        ("erased_bits", number(ratios.erased_bits)),
        ("io_ops", number(ratios.io_ops)),
        ("total_ops", number(ratios.total_ops)),
        (
            "reversible_fraction",
            float_json(ratios.reversible_fraction),
        ),
        ("burn_fraction", float_json(ratios.burn_fraction)),
        (
            "reversible_to_burn_ratio",
            opt_float_json(ratios.reversible_to_burn_ratio),
        ),
        (
            "worst_case_burn_words",
            opt_u64(ratios.worst_case_burn_words),
        ),
        (
            "worst_case_erased_bits",
            opt_u64(ratios.worst_case_erased_bits),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_and_negative_zero_floats_encode_strictly() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(float_json(bad), Json::Null);
            assert_eq!(opt_float_json(Some(bad)), Json::Null);
        }
        assert_eq!(float_json(-0.0).encode(), "0");
        assert_eq!(float_json(1.5).encode(), "1.5");
    }
}
