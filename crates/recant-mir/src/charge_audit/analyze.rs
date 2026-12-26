#![doc = "Top-level static charge-lifecycle audit orchestration and module classification."]

use super::inventory::{
    ProcOpCounts, SummaryCtx, build_proc_summary, inventory_proc, transitive_can_burn,
};
use super::verify::{check_involution, check_roundtrip};
use super::{
    CHARGE_AUDIT_SCHEMA, ChargeAudit, ChargeClassification, InvolutionCheck, OpRatioSummary,
    ParkViolation, ProcChargeSummary, RoundtripConfig, WfViolation,
};
use crate::cost::{self, WORD_BITS};
use crate::ir::Module;
use crate::park;
use crate::wf::{self, ProcInfo};

pub(super) fn run_audit(
    module_name: String,
    m: &Module,
    roundtrip_cfg: Option<&RoundtripConfig>,
) -> ChargeAudit {
    let mut sites = Vec::new();
    let mut total_counts = ProcOpCounts::default();
    let mut proc_counts = Vec::with_capacity(m.procs.len());
    for (idx, p) in m.procs.iter().enumerate() {
        let c = inventory_proc(m, Some(idx), p, &mut sites);
        total_counts.add_assign(&c);
        proc_counts.push(c);
    }
    let main_counts = inventory_proc(m, None, &m.main, &mut sites);
    total_counts.add_assign(&main_counts);

    let wf_res = wf::check(m);
    let (wf_valid, wf_violations, checked) = match wf_res {
        Ok(c) => (true, Vec::new(), Some(c)),
        Err(errs) => (
            false,
            errs.into_iter()
                .map(|e| WfViolation {
                    proc: e.proc,
                    block: e.block,
                    message: e.msg,
                })
                .collect(),
            None,
        ),
    };

    let (park_valid, park_violations, sums, costs) = match &checked {
        Some(c) => {
            let sums = park::summaries(c);
            let park_res = park::check(c);
            let (pv, faults) = match park_res {
                Ok(()) => (true, Vec::new()),
                Err(fs) => (
                    false,
                    fs.into_iter()
                        .map(|f| ParkViolation {
                            code: f.code,
                            code_id: f.code.id().to_string(),
                            code_name: f.code.name().to_string(),
                            proc_index: f.proc,
                            proc_name: f.name,
                            site: f.site,
                            message: f.message,
                        })
                        .collect(),
                ),
            };
            (pv, faults, Some(sums), Some(cost::infer(m)))
        }
        None => (false, Vec::new(), None, None),
    };

    let infos: Vec<&ProcInfo> = checked
        .as_ref()
        .map(|c| c.procs().map(|(_, info)| info).collect())
        .unwrap_or_default();

    let (proc_can_burn, main_can_burn) = transitive_can_burn(m, &proc_counts, &main_counts);
    let ctx = SummaryCtx {
        module: m,
        sums: sums.as_ref(),
        costs: costs.as_ref(),
        park_valid,
    };
    let procs: Vec<ProcChargeSummary> = proc_counts
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            build_proc_summary(
                &ctx,
                Some(idx),
                c,
                proc_can_burn[idx],
                infos.get(idx).copied(),
            )
        })
        .collect();
    let main = build_proc_summary(
        &ctx,
        None,
        &main_counts,
        main_can_burn,
        infos.get(m.procs.len()).copied(),
    );

    let reversible_ops = total_counts.reversible_ops();
    let burn_ops = total_counts.burn_ops;
    let non_io = reversible_ops.saturating_add(burn_ops);
    let reversible_fraction = if non_io == 0 {
        1.0
    } else {
        reversible_ops as f64 / non_io as f64
    };
    let burn_fraction = if non_io == 0 {
        0.0
    } else {
        burn_ops as f64 / non_io as f64
    };
    let reversible_to_burn_ratio = if burn_ops == 0 {
        None
    } else {
        Some(reversible_ops as f64 / burn_ops as f64)
    };
    let worst_case_burn_words = if wf_valid {
        main.worst_case_burn_words
    } else {
        None
    };
    let worst_case_erased_bits = worst_case_burn_words.map(|w| w.saturating_mul(WORD_BITS));

    let op_ratios = OpRatioSummary {
        reversible_data_ops: total_counts.reversible_data_ops,
        memory_ops: total_counts.memory_ops,
        call_ops: total_counts.call_ops,
        park_wake_ops: total_counts.park_wake_ops(),
        reversible_ops,
        burn_ops,
        erased_bits: burn_ops.saturating_mul(WORD_BITS),
        io_ops: total_counts.io_ops,
        total_ops: non_io.saturating_add(total_counts.io_ops),
        reversible_fraction,
        burn_fraction,
        reversible_to_burn_ratio,
        worst_case_burn_words,
        worst_case_erased_bits,
    };

    let involution = check_involution(m);
    let roundtrip = roundtrip_cfg.map(|cfg| check_roundtrip(checked.as_ref(), cfg));

    let unbounded_burn = procs.iter().chain(std::iter::once(&main)).find_map(|p| {
        p.burn_unbounded_reason
            .as_ref()
            .map(|r| (p.name.as_str(), r.as_str()))
    });

    let (classification, classification_reason) = classify_audit(&ClassificationInput {
        wf_valid,
        wf_violation_count: wf_violations.len(),
        park_valid,
        park_violation_count: park_violations.len(),
        involution,
        burn_ops,
        worst_case_burn_words,
        unbounded_burn,
    });

    ChargeAudit {
        schema: CHARGE_AUDIT_SCHEMA,
        module_name,
        var_count: m.vars.len(),
        proc_count: m.procs.len() + 1,
        classification,
        classification_reason,
        wf_valid,
        park_valid,
        wf_violations,
        park_violations,
        sites,
        op_ratios,
        procs,
        main,
        involution,
        roundtrip,
    }
}

struct ClassificationInput<'a> {
    wf_valid: bool,
    wf_violation_count: usize,
    park_valid: bool,
    park_violation_count: usize,
    involution: InvolutionCheck,
    burn_ops: u64,
    worst_case_burn_words: Option<u64>,
    unbounded_burn: Option<(&'a str, &'a str)>,
}

fn classify_audit(input: &ClassificationInput<'_>) -> (ChargeClassification, String) {
    if !input.wf_valid {
        (
            ChargeClassification::ChargeFault,
            format!(
                "well-formedness check failed with {} violation(s)",
                input.wf_violation_count
            ),
        )
    } else if !input.park_valid {
        (
            ChargeClassification::ChargeFault,
            format!(
                "park-flag soundness check failed with {} violation(s)",
                input.park_violation_count
            ),
        )
    } else if !input.involution.holds {
        (
            ChargeClassification::ChargeFault,
            "structural involution check invert(invert(m)) == m failed".to_string(),
        )
    } else if !input.involution.inverse_wf_valid || !input.involution.inverse_park_valid {
        (
            ChargeClassification::ChargeFault,
            format!(
                "inverted module failed soundness checks (inverse_wf_valid={}, inverse_park_valid={})",
                input.involution.inverse_wf_valid, input.involution.inverse_park_valid
            ),
        )
    } else if input.burn_ops == 0 {
        (
            ChargeClassification::ZeroBurn,
            "well-formed, park-sound, involutive, and zero burn/unburn sites".to_string(),
        )
    } else if let Some((proc_name, reason)) = input.unbounded_burn {
        (
            ChargeClassification::ChargeFault,
            format!("burn site in `{proc_name}` lacks a proven static upper bound: {reason}"),
        )
    } else {
        (
            ChargeClassification::BoundedBurn,
            format!(
                "well-formed, park-sound, involutive, with {} static burn site(s) and bounded worst-case erasure ({} word(s) in main)",
                input.burn_ops,
                input.worst_case_burn_words.unwrap_or(0)
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_wf_or_park_failure_classifies_as_charge_fault() {
        let base = InvolutionCheck {
            module_ir_equal: true,
            module_text_equal: true,
            all_procs_ir_equal: true,
            inverse_wf_valid: true,
            inverse_park_valid: true,
            holds: true,
        };
        let (class_wf, reason_wf) = classify_audit(&ClassificationInput {
            wf_valid: true,
            wf_violation_count: 0,
            park_valid: true,
            park_violation_count: 0,
            involution: InvolutionCheck {
                inverse_wf_valid: false,
                ..base
            },
            burn_ops: 0,
            worst_case_burn_words: Some(0),
            unbounded_burn: None,
        });
        assert_eq!(class_wf, ChargeClassification::ChargeFault);
        assert!(reason_wf.contains("inverse_wf_valid=false"));

        let (class_park, reason_park) = classify_audit(&ClassificationInput {
            wf_valid: true,
            wf_violation_count: 0,
            park_valid: true,
            park_violation_count: 0,
            involution: InvolutionCheck {
                inverse_park_valid: false,
                ..base
            },
            burn_ops: 0,
            worst_case_burn_words: Some(0),
            unbounded_burn: None,
        });
        assert_eq!(class_park, ChargeClassification::ChargeFault);
        assert!(reason_park.contains("inverse_park_valid=false"));
    }
}
