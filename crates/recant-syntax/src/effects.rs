use crate::arrays::ArrayLayout;
use crate::effects_infer::{CollectCtx, Origin, Summary};
use crate::effects_parse::{Cap, Trap, report_missing_cap, report_missing_trap};
use crate::frames::Cycles;
use crate::params::RawProc;
use crate::structs::StructLayout;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::HashMap;

pub(crate) use crate::effects_parse::ProcEffects;

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_from(
    procs: &[RawProc],
    check_from: usize,
    layout: &ArrayLayout,
    structs: &StructLayout,
    declared: &HashMap<String, ProcEffects>,
    laws: &crate::ed2027_law::LawRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    if !has_any_clause(&procs[check_from..], declared)
        && !crate::law_check::has_laws(procs, check_from, laws)
    {
        return;
    }
    let summaries = analyze(procs, layout, structs, declared);
    for (idx, proc) in procs.iter().enumerate().skip(check_from) {
        let eff = declared.get(&proc.name.text);
        if let Some(eff) = eff {
            verify_proc(proc, eff, &summaries[idx], errors);
        }
        crate::law_check::verify_law_or_proof(
            proc,
            eff,
            &summaries[idx],
            procs,
            &summaries,
            declared,
            laws,
            errors,
        );
    }
}

pub(crate) fn check_imported(
    procs: &[RawProc],
    layout: &ArrayLayout,
    structs: &StructLayout,
    declared: &HashMap<String, ProcEffects>,
    laws: &crate::ed2027_law::LawRegistry,
) -> Vec<(usize, Diagnostic)> {
    let mut out = Vec::new();
    if !has_any_clause(procs, declared) && !crate::law_check::has_laws(procs, 0, laws) {
        return out;
    }
    let summaries = analyze(procs, layout, structs, declared);
    for (idx, proc) in procs.iter().enumerate() {
        let eff = declared.get(&proc.name.text);
        let mut proc_errs = Vec::new();
        if let Some(eff) = eff {
            verify_proc(proc, eff, &summaries[idx], &mut proc_errs);
        }
        crate::law_check::verify_law_or_proof(
            proc,
            eff,
            &summaries[idx],
            procs,
            &summaries,
            declared,
            laws,
            &mut proc_errs,
        );
        out.extend(proc_errs.into_iter().map(|d| (idx, d)));
    }
    out
}

fn has_any_clause(procs: &[RawProc], declared: &HashMap<String, ProcEffects>) -> bool {
    procs.iter().any(|p| {
        declared
            .get(&p.name.text)
            .is_some_and(|e| e.needs.is_some() || e.fails.is_some())
    })
}

fn analyze(
    procs: &[RawProc],
    layout: &ArrayLayout,
    structs: &StructLayout,
    declared: &HashMap<String, ProcEffects>,
) -> Vec<Summary> {
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        by_name.entry(p.name.text.as_str()).or_insert(i);
    }
    let cycles = Cycles::new(procs);
    let mut summaries = vec![Summary::default(); procs.len()];
    let mut edges: Vec<Vec<(usize, bool, Span)>> = vec![Vec::new(); procs.len()];
    for (i, p) in procs.iter().enumerate() {
        if let Some(eff) = declared.get(&p.name.text) {
            if let Some(span) = eff.direct_bounds {
                summaries[i].add_trap(
                    Trap::Bounds,
                    Origin {
                        span,
                        via: None,
                        uncall: false,
                    },
                );
            }
            if let Some(span) = eff.direct_assert {
                summaries[i].add_trap(
                    Trap::Assert,
                    Origin {
                        span,
                        via: None,
                        uncall: false,
                    },
                );
            }
        }
        let mut ctx = CollectCtx {
            caller: i,
            procs,
            params: &p.params,
            layout,
            structs,
            by_name: &by_name,
            cycles: &cycles,
            sum: &mut summaries[i],
            edges: &mut edges[i],
        };
        ctx.body(&p.body);
        if cycles.recursive(i) {
            let rec_span = edges[i]
                .iter()
                .find(|&&(dst, _, _)| dst == i || cycles.recursive(dst))
                .map_or(p.name.span, |&(_, _, sp)| sp);
            summaries[i].add_trap(
                Trap::Frame,
                Origin {
                    span: rec_span,
                    via: None,
                    uncall: false,
                },
            );
        }
    }
    loop {
        let mut changed = false;
        for i in 0..procs.len() {
            for &(dst, uncall, call_span) in &edges[i] {
                let dst_caps = summaries[dst].caps.clone();
                let dst_traps = summaries[dst].traps.clone();
                let dst_horizon_cap = summaries[dst].has_horizon_cap();
                let callee_name = procs[dst].name.text.clone();
                for cap in Cap::ALL {
                    if dst_caps[cap as usize].is_some() {
                        changed |= summaries[i].add_cap(
                            cap,
                            Origin {
                                span: call_span,
                                via: Some(callee_name.clone()),
                                uncall,
                            },
                        );
                    }
                }
                for trap in Trap::ALL {
                    if dst_traps[trap as usize].is_some() {
                        changed |= summaries[i].add_trap(
                            trap,
                            Origin {
                                span: call_span,
                                via: Some(callee_name.clone()),
                                uncall,
                            },
                        );
                    }
                }
                if uncall && dst_horizon_cap {
                    changed |= summaries[i].add_trap(
                        Trap::Horizon,
                        Origin {
                            span: call_span,
                            via: Some(callee_name),
                            uncall: true,
                        },
                    );
                }
            }
        }
        if !changed {
            break;
        }
    }
    summaries
}

fn verify_proc(proc: &RawProc, eff: &ProcEffects, sum: &Summary, errors: &mut Vec<Diagnostic>) {
    if let Some(decl) = eff.needs
        && !decl.malformed
    {
        for cap in Cap::ALL {
            if (decl.mask & cap.bit()) == 0
                && let Some(origin) = &sum.caps[cap as usize]
            {
                report_missing_cap(
                    &proc.name.text,
                    cap,
                    origin.span,
                    origin.via.as_deref(),
                    origin.uncall,
                    errors,
                );
            }
        }
    }
    if let Some(decl) = eff.fails
        && !decl.malformed
    {
        for trap in Trap::ALL {
            if (decl.mask & trap.bit()) == 0
                && let Some(origin) = &sum.traps[trap as usize]
            {
                report_missing_trap(
                    &proc.name.text,
                    trap,
                    origin.span,
                    origin.via.as_deref(),
                    origin.uncall,
                    errors,
                );
            }
        }
    }
}
