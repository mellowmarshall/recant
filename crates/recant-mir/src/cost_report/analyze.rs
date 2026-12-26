#![doc = "Refusal blame extraction, deterministic architecture ranking, and report assembly."]

use super::breakdown::{
    ALL_DIMS, ARCH_COUNT, COUNT_DIMS, MODEL_DIMS, SINGLE_DIMS, build_symbolic, decode_breakdown,
    infer_breakdown_rows, provenance_for,
};
use super::{
    ArchCostProjection, ArchRankEntry, BlamedRefusal, COST_REPORT_SCHEMA, CostReport,
    ProcCostBound, ProcCostReport, RANKING_TIE_BREAKER_RULE, RefusalKind, ReportProvenance,
};
use crate::cost::{self, Costs, ProcId, Refused, Unbounded, Worst};
use crate::cost_target::{self, Projection};
use crate::interp::Site;
use crate::ir::{Dir, Module, Proc};
use crate::print;
use crate::target::{TargetArch, TargetCostModel};
use crate::wf::{Checked, WfError};

fn blamed_ir_at(m: &Module, proc_id: ProcId, site: Site) -> Option<String> {
    let p = cost::proc(m, proc_id);
    match site {
        Site::Instr(b, k) => p
            .blocks
            .get(b)
            .and_then(|blk| blk.body.get(k))
            .map(|i| print::instr(m, i)),
        Site::Head(b) => p.blocks.get(b).map(|blk| print::head(&blk.head)),
        Site::Tail(b) => p.blocks.get(b).map(|blk| print::tail(&blk.tail)),
    }
}

fn make_refusal(m: &Module, proc_id: ProcId, why: Unbounded) -> BlamedRefusal {
    let site = why.site();
    let reason = why.reason(m);
    let blamed_ir = blamed_ir_at(m, proc_id, site);
    let (kind, callee_index, callee_name, direction, refused, other_direction_bounded) = match &why
    {
        Unbounded::Loop { .. } => (RefusalKind::UnboundedLoop, None, None, None, None, None),
        Unbounded::Overflow { .. } => (RefusalKind::CountOverflow, None, None, None, None, None),
        Unbounded::Recursion { callee, .. } => (
            RefusalKind::MutualRecursion,
            Some(*callee),
            m.procs.get(*callee).map(|p| p.name.clone()),
            None,
            None,
            None,
        ),
        Unbounded::Callee { callee, .. } => (
            RefusalKind::UnboundedCallee,
            Some(*callee),
            m.procs.get(*callee).map(|p| p.name.clone()),
            None,
            None,
            None,
        ),
        Unbounded::SelfCall {
            dir, why: r, other, ..
        } => (
            RefusalKind::SelfCallRefused,
            None,
            None,
            Some(*dir),
            Some(*r),
            Some(*other),
        ),
    };
    BlamedRefusal {
        kind,
        site,
        callee_index,
        callee_name,
        direction,
        refused,
        other_direction_bounded,
        reason,
        blamed_ir,
        unbounded: why,
    }
}

fn proc_instr_count(p: &Proc) -> usize {
    p.blocks.iter().map(|b| b.body.len()).sum()
}

fn arch_order(arch: TargetArch) -> usize {
    TargetArch::ALL
        .iter()
        .position(|&a| a == arch)
        .unwrap_or(usize::MAX)
}

pub(super) fn rank_projections(projections: &[ArchCostProjection]) -> Vec<ArchRankEntry> {
    let mut ordered: Vec<&ArchCostProjection> = projections.iter().collect();
    ordered.sort_by_key(|p| {
        (
            p.total_cost,
            p.projection.execution_cost,
            p.projection.burn_penalty,
            p.projection.depth,
            arch_order(p.arch),
        )
    });
    let best = ordered.first().map(|p| p.total_cost);
    ordered
        .into_iter()
        .enumerate()
        .map(|(idx, p)| {
            let relative_to_best = match best {
                Some(0) if p.total_cost == 0 => Some(1.0),
                Some(0) | None => None,
                Some(b) => Some(p.total_cost as f64 / b as f64),
            };
            ArchRankEntry {
                rank: idx + 1,
                arch: p.arch,
                total_cost: p.total_cost,
                weighted_cost: p.projection.weighted_cost,
                execution_cost: p.projection.execution_cost,
                burn_penalty: p.projection.burn_penalty,
                depth: p.projection.depth,
                relative_to_best,
            }
        })
        .collect()
}

pub(super) fn build_default_report(module_name: String, checked: &Checked<'_>) -> CostReport {
    let m = checked.module();
    let models = TargetArch::ALL.map(TargetArch::default_model);
    let refs = models.each_ref().map(|b| b.as_ref());
    let projected = cost_target::project_all(checked);
    let rows = infer_breakdown_rows::<ALL_DIMS>(checked, &refs);

    let make_proc = |proc_id: ProcId,
                     proj_res: Worst<[Projection; ARCH_COUNT]>,
                     row_res: Worst<[u64; ALL_DIMS]>|
     -> ProcCostReport {
        let p = cost::proc(m, proc_id);
        let bound = match (proj_res, row_res) {
            (Ok(projs), Ok(row)) => {
                let counts: [u64; COUNT_DIMS] = std::array::from_fn(|k| row[k]);
                let (cost_chunks, _) = row[COUNT_DIMS..].as_chunks::<MODEL_DIMS>();
                let entries = projs
                    .into_iter()
                    .enumerate()
                    .map(|(idx, projection)| {
                        let (breakdown, total_cost) = decode_breakdown(&counts, &cost_chunks[idx]);
                        let symbolic = build_symbolic(
                            refs[idx],
                            m.vars.len(),
                            projection,
                            breakdown,
                            total_cost,
                        );
                        ArchCostProjection {
                            arch: projection.arch,
                            provenance: provenance_for(projection.arch),
                            projection,
                            breakdown,
                            total_cost,
                            symbolic,
                        }
                    })
                    .collect();
                ProcCostBound::Bounded(entries)
            }
            (Err(why), _) | (Ok(_), Err(why)) => {
                ProcCostBound::Unbounded(make_refusal(m, proc_id, why))
            }
        };
        ProcCostReport {
            proc_index: proc_id,
            name: p.name.clone(),
            block_count: p.blocks.len(),
            instr_count: proc_instr_count(p),
            bound,
        }
    };

    let procs: Vec<_> = projected
        .procs
        .into_iter()
        .zip(rows.procs)
        .enumerate()
        .map(|(i, (pr, rr))| make_proc(Some(i), pr, rr))
        .collect();
    let main = make_proc(None, projected.main, rows.main);
    let main_ranking = main.ranking();

    CostReport {
        schema: COST_REPORT_SCHEMA,
        module_name,
        var_count: m.vars.len(),
        proc_count: m.procs.len() + 1,
        wf_valid: true,
        wf_errors: Vec::new(),
        provenance: ReportProvenance::default(),
        ranking_rule: RANKING_TIE_BREAKER_RULE,
        main,
        procs,
        main_ranking,
    }
}

pub(super) fn build_custom_report(
    module_name: String,
    checked: &Checked<'_>,
    models: &[&dyn TargetCostModel],
) -> CostReport {
    let m = checked.module();
    if models.is_empty() {
        let inferred = cost::infer(m);
        let make_empty_proc = |proc_id: ProcId| -> ProcCostReport {
            let p = cost::proc(m, proc_id);
            let bound = match inferred.of(proc_id) {
                Ok(_) => ProcCostBound::Bounded(Vec::new()),
                Err(why) => ProcCostBound::Unbounded(make_refusal(m, proc_id, why.clone())),
            };
            ProcCostReport {
                proc_index: proc_id,
                name: p.name.clone(),
                block_count: p.blocks.len(),
                instr_count: proc_instr_count(p),
                bound,
            }
        };
        let procs = (0..m.procs.len())
            .map(|i| make_empty_proc(Some(i)))
            .collect();
        let main = make_empty_proc(None);
        return CostReport {
            schema: COST_REPORT_SCHEMA,
            module_name,
            var_count: m.vars.len(),
            proc_count: m.procs.len() + 1,
            wf_valid: true,
            wf_errors: Vec::new(),
            provenance: ReportProvenance::default(),
            ranking_rule: RANKING_TIE_BREAKER_RULE,
            main,
            procs,
            main_ranking: Vec::new(),
        };
    }
    let per_model_proj: Vec<Costs<Projection>> = models
        .iter()
        .map(|&model| cost_target::project(checked, model))
        .collect();
    let per_model_rows: Vec<Costs<[u64; SINGLE_DIMS]>> = models
        .iter()
        .map(|&model| infer_breakdown_rows::<SINGLE_DIMS>(checked, &[model]))
        .collect();

    let make_proc = |proc_id: ProcId| -> ProcCostReport {
        let p = cost::proc(m, proc_id);
        let mut entries = Vec::with_capacity(models.len());
        let mut refusal = None;
        for (idx, &model) in models.iter().enumerate() {
            let proj_res = per_model_proj[idx].of(proc_id).clone();
            let row_res = per_model_rows[idx].of(proc_id).clone();
            match (proj_res, row_res) {
                (Ok(projection), Ok(row)) => {
                    let counts: [u64; COUNT_DIMS] = std::array::from_fn(|k| row[k]);
                    let costs: [u64; MODEL_DIMS] = std::array::from_fn(|k| row[COUNT_DIMS + k]);
                    let (breakdown, total_cost) = decode_breakdown(&counts, &costs);
                    let symbolic =
                        build_symbolic(model, m.vars.len(), projection, breakdown, total_cost);
                    entries.push(ArchCostProjection {
                        arch: projection.arch,
                        provenance: provenance_for(projection.arch),
                        projection,
                        breakdown,
                        total_cost,
                        symbolic,
                    });
                }
                (Err(why), _) | (Ok(_), Err(why)) => {
                    refusal = Some(make_refusal(m, proc_id, why));
                    break;
                }
            }
        }
        let bound = match refusal {
            Some(r) => ProcCostBound::Unbounded(r),
            None => ProcCostBound::Bounded(entries),
        };
        ProcCostReport {
            proc_index: proc_id,
            name: p.name.clone(),
            block_count: p.blocks.len(),
            instr_count: proc_instr_count(p),
            bound,
        }
    };

    let procs: Vec<_> = (0..m.procs.len()).map(|i| make_proc(Some(i))).collect();
    let main = make_proc(None);
    let main_ranking = main.ranking();

    CostReport {
        schema: COST_REPORT_SCHEMA,
        module_name,
        var_count: m.vars.len(),
        proc_count: m.procs.len() + 1,
        wf_valid: true,
        wf_errors: Vec::new(),
        provenance: ReportProvenance::default(),
        ranking_rule: RANKING_TIE_BREAKER_RULE,
        main,
        procs,
        main_ranking,
    }
}

pub(super) fn malformed_report(
    module_name: String,
    m: &Module,
    wf_errors: Vec<WfError>,
) -> CostReport {
    let skipped_proc = |proc_id: ProcId| {
        let p = cost::proc(m, proc_id);
        ProcCostReport {
            proc_index: proc_id,
            name: p.name.clone(),
            block_count: p.blocks.len(),
            instr_count: proc_instr_count(p),
            bound: ProcCostBound::Skipped,
        }
    };
    let procs = (0..m.procs.len()).map(|i| skipped_proc(Some(i))).collect();
    let main = skipped_proc(None);
    CostReport {
        schema: COST_REPORT_SCHEMA,
        module_name,
        var_count: m.vars.len(),
        proc_count: m.procs.len() + 1,
        wf_valid: false,
        wf_errors,
        provenance: ReportProvenance::default(),
        ranking_rule: RANKING_TIE_BREAKER_RULE,
        main,
        procs,
        main_ranking: Vec::new(),
    }
}

pub(super) fn refused_code_name(r: Refused) -> &'static str {
    match r {
        Refused::Uncall => "uncall",
        Refused::Guard => "guard",
        Refused::Step => "step",
        Refused::Tree => "tree",
    }
}

pub(super) fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::Forward => "forward",
        Dir::Backward => "backward",
    }
}
