#![doc = "Static zero-burn purity and `needs`/`fails` compatibility verification for `law` and `proof` blocks."]

use crate::ed2027_law::{LawMeta, LawRegistry, TemplateInfo};
use crate::effects_infer::Summary;
use crate::effects_parse::{Cap, ClauseDecl, ProcEffects, Trap};
use crate::imports_span::strip_private_scope;
use crate::params::RawProc;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

const ZERO_BURN_MASK: u8 = Cap::Memory.bit() | Cap::Park.bit();

#[doc = "Check whether any procedure in `procs[from..]` needs law/proof effect analysis."]
pub(crate) fn has_laws(procs: &[RawProc], from: usize, laws: &LawRegistry) -> bool {
    procs[from..]
        .iter()
        .any(|p| laws.get(&p.name.text).is_some())
}

#[doc = "Verify effect/burn purity for a `law` or `proof` and `needs`/`fails` compatibility with its target procedure."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_law_or_proof(
    proc: &RawProc,
    eff: Option<&ProcEffects>,
    sum: &Summary,
    all_procs: &[RawProc],
    all_summaries: &[Summary],
    declared: &HashMap<String, ProcEffects>,
    laws: &LawRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    let Some(meta) = laws.get(&proc.name.text) else {
        return;
    };
    let kind = if meta.is_proof { "proof" } else { "law" };
    let shown = strip_private_scope(&proc.name.text);
    let explicit_needs = eff.and_then(|e| e.needs);
    let explicit_fails = eff.and_then(|e| e.fails);
    let allows_horizon_fail =
        explicit_fails.is_some_and(|f| !f.malformed && (f.mask & Trap::Horizon.bit()) != 0);

    if meta.is_proof {
        if let Some(decl) = explicit_needs
            && !decl.malformed
        {
            for cap in [Cap::Burn, Cap::Horizon] {
                if (decl.mask & cap.bit()) != 0 {
                    errors.push(Diagnostic::new(
                        Code::UndeclaredCapability,
                        meta.span,
                        format!(
                            "proof `{shown}` enforces zero-burn reversibility and cannot declare `{}` in `needs`",
                            cap.name()
                        ),
                    ));
                }
            }
        }
        if allows_horizon_fail {
            errors.push(Diagnostic::new(
                Code::UndeclaredTrap,
                meta.span,
                format!(
                    "proof `{shown}` enforces zero-burn reversibility and cannot declare `Horizon` in `fails`"
                ),
            ));
        }
        check_forbidden_caps(kind, &shown, sum, [Cap::Burn, Cap::Horizon], errors);
    } else {
        let effective_mask = match explicit_needs {
            Some(decl) if !decl.malformed => decl.mask,
            _ => ZERO_BURN_MASK,
        };
        for cap in [Cap::Burn, Cap::Horizon] {
            if (effective_mask & cap.bit()) == 0
                && let Some(origin) = &sum.caps[cap as usize]
            {
                let how = origin.via.as_deref().map_or_else(String::new, |v| {
                    let v = strip_private_scope(v);
                    if origin.uncall {
                        format!(" via `recant {v}`")
                    } else {
                        format!(" via `{v}`")
                    }
                });
                errors.push(Diagnostic::new(
                    Code::UndeclaredCapability,
                    origin.span,
                    format!(
                        "law `{shown}` requires zero-burn purity and cannot use capability `{}`{how}",
                        cap.name()
                    ),
                ));
            }
        }
    }

    if let Some(target) = meta.target.as_deref() {
        let mut matched_any = false;
        let instances = laws.instances_of(target);
        for (t_idx, candidate) in all_procs.iter().enumerate() {
            if candidate.name.text == target
                || instances.iter().any(|inst| inst == &candidate.name.text)
            {
                matched_any = true;
                check_proof_target_compat(
                    &shown,
                    target,
                    meta.span,
                    explicit_needs,
                    explicit_fails,
                    &all_summaries[t_idx],
                    declared.get(&candidate.name.text),
                    errors,
                );
            }
        }
        if !matched_any && let Some(tinfo) = laws.templates.get(target) {
            check_template_target_compat(
                &shown,
                target,
                meta.span,
                explicit_needs,
                explicit_fails,
                tinfo,
                laws,
                errors,
            );
        }
    }
}

fn check_forbidden_caps(
    kind: &str,
    shown: &str,
    sum: &Summary,
    caps: [Cap; 2],
    errors: &mut Vec<Diagnostic>,
) {
    for cap in caps {
        if let Some(origin) = &sum.caps[cap as usize] {
            let how = origin.via.as_deref().map_or_else(String::new, |v| {
                let v = strip_private_scope(v);
                if origin.uncall {
                    format!(" via `recant {v}`")
                } else {
                    format!(" via `{v}`")
                }
            });
            errors.push(Diagnostic::new(
                Code::UndeclaredCapability,
                origin.span,
                format!(
                    "{kind} `{shown}` requires zero-burn reversibility and cannot use capability `{}`{how}",
                    cap.name()
                ),
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_proof_target_compat(
    proof_shown: &str,
    target: &str,
    proof_span: Span,
    proof_needs: Option<ClauseDecl>,
    proof_fails: Option<ClauseDecl>,
    target_sum: &Summary,
    target_decl: Option<&ProcEffects>,
    errors: &mut Vec<Diagnostic>,
) {
    let target_shown = strip_private_scope(target);
    for cap in [Cap::Burn, Cap::Horizon] {
        let used = target_sum.caps[cap as usize].is_some();
        let declared = target_decl
            .and_then(|e| e.needs)
            .is_some_and(|n| !n.malformed && (n.mask & cap.bit()) != 0);
        if used || declared {
            errors.push(Diagnostic::new(
                Code::UndeclaredCapability,
                proof_span,
                format!(
                    "proof `{proof_shown}` targets `{target_shown}`, which requires non-reversible capability `{}`",
                    cap.name()
                ),
            ));
        }
    }
    if target_decl
        .and_then(|e| e.fails)
        .is_some_and(|f| !f.malformed && (f.mask & Trap::Horizon.bit()) != 0)
    {
        errors.push(Diagnostic::new(
            Code::UndeclaredTrap,
            proof_span,
            format!(
                "proof `{proof_shown}` targets `{target_shown}`, which declares non-reversible trap `Horizon`"
            ),
        ));
    }
    let target_explicit_needs = target_decl
        .and_then(|e| e.needs)
        .filter(|n| !n.malformed)
        .map_or(0, |n| n.mask);
    if proof_needs.is_some_and(|d| !d.malformed) || target_explicit_needs != 0 {
        let proof_mask = proof_needs.filter(|d| !d.malformed).map_or(0, |d| d.mask);
        for cap in Cap::ALL {
            if (proof_mask & cap.bit()) != 0 {
                continue;
            }
            let target_needs = (target_explicit_needs & cap.bit()) != 0
                || (proof_needs.is_some() && target_sum.caps[cap as usize].is_some());
            if target_needs {
                errors.push(Diagnostic::new(
                    Code::UndeclaredCapability,
                    proof_span,
                    format!(
                        "proof `{proof_shown}` omits capability `{}` required by target `{target_shown}`",
                        cap.name()
                    ),
                ));
            }
        }
    }
    let target_explicit_fails = target_decl
        .and_then(|e| e.fails)
        .filter(|f| !f.malformed)
        .map_or(0, |f| f.mask);
    if proof_fails.is_some_and(|d| !d.malformed) || target_explicit_fails != 0 {
        let proof_mask = proof_fails.filter(|d| !d.malformed).map_or(0, |d| d.mask);
        for trap in Trap::ALL {
            if (proof_mask & trap.bit()) != 0 {
                continue;
            }
            let target_fails = (target_explicit_fails & trap.bit()) != 0
                || (proof_fails.is_some() && target_sum.traps[trap as usize].is_some());
            if target_fails {
                errors.push(Diagnostic::new(
                    Code::UndeclaredTrap,
                    proof_span,
                    format!(
                        "proof `{proof_shown}` omits trap domain `{}` declared or triggered by target `{target_shown}`",
                        trap.name()
                    ),
                ));
            }
        }
    }
}

#[doc = "Validate `proof` target compatibility against a pre-monomorphization template summary when no concrete target instance was emitted."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_template_target_compat(
    proof_shown: &str,
    target: &str,
    proof_span: Span,
    proof_needs: Option<ClauseDecl>,
    proof_fails: Option<ClauseDecl>,
    tinfo: &TemplateInfo,
    registry: &LawRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    let target_shown = strip_private_scope(target);
    let mut visited = HashSet::new();
    let (burn, horizon) = template_forbidden_caps(target, registry, &mut visited);
    for (cap, found) in [(Cap::Burn, burn), (Cap::Horizon, horizon)] {
        if found.is_some() {
            errors.push(Diagnostic::new(
                Code::UndeclaredCapability,
                proof_span,
                format!(
                    "proof `{proof_shown}` targets `{target_shown}`, which requires non-reversible capability `{}`",
                    cap.name()
                ),
            ));
        }
    }
    let target_decl = &tinfo.effects;
    if target_decl
        .fails
        .is_some_and(|f| !f.malformed && (f.mask & Trap::Horizon.bit()) != 0)
    {
        errors.push(Diagnostic::new(
            Code::UndeclaredTrap,
            proof_span,
            format!(
                "proof `{proof_shown}` targets `{target_shown}`, which declares non-reversible trap `Horizon`"
            ),
        ));
    }
    let target_explicit_needs = target_decl
        .needs
        .filter(|n| !n.malformed)
        .map_or(0, |n| n.mask);
    if proof_needs.is_some_and(|d| !d.malformed) || target_explicit_needs != 0 {
        let proof_mask = proof_needs.filter(|d| !d.malformed).map_or(0, |d| d.mask);
        for cap in Cap::ALL {
            if (proof_mask & cap.bit()) == 0 && (target_explicit_needs & cap.bit()) != 0 {
                errors.push(Diagnostic::new(
                    Code::UndeclaredCapability,
                    proof_span,
                    format!(
                        "proof `{proof_shown}` omits capability `{}` required by target `{target_shown}`",
                        cap.name()
                    ),
                ));
            }
        }
    }
    let target_explicit_fails = target_decl
        .fails
        .filter(|f| !f.malformed)
        .map_or(0, |f| f.mask);
    if proof_fails.is_some_and(|d| !d.malformed) || target_explicit_fails != 0 {
        let proof_mask = proof_fails.filter(|d| !d.malformed).map_or(0, |d| d.mask);
        for trap in Trap::ALL {
            if (proof_mask & trap.bit()) == 0 && (target_explicit_fails & trap.bit()) != 0 {
                errors.push(Diagnostic::new(
                    Code::UndeclaredTrap,
                    proof_span,
                    format!(
                        "proof `{proof_shown}` omits trap domain `{}` declared or triggered by target `{target_shown}`",
                        trap.name()
                    ),
                ));
            }
        }
    }
}

#[doc = "Verify zero-burn purity and target compatibility for generic `law`/`proof` CST templates before monomorphization."]
pub(crate) fn check_generic_template(
    name: &str,
    meta: &LawMeta,
    registry: &LawRegistry,
    errors: &mut Vec<Diagnostic>,
) {
    let Some(info) = registry.templates.get(name) else {
        return;
    };
    let shown = strip_private_scope(name);
    let explicit_needs = info.effects.needs.filter(|d| !d.malformed);
    let explicit_fails = info.effects.fails.filter(|d| !d.malformed);
    let mut visited = HashSet::new();
    let (burn_span, hor_span) = template_forbidden_caps(name, registry, &mut visited);
    if meta.is_proof {
        if let Some(decl) = explicit_needs {
            for cap in [Cap::Burn, Cap::Horizon] {
                if (decl.mask & cap.bit()) != 0 {
                    errors.push(Diagnostic::new(
                        Code::UndeclaredCapability,
                        meta.span,
                        format!(
                            "proof `{shown}` enforces zero-burn reversibility and cannot declare `{}` in `needs`",
                            cap.name()
                        ),
                    ));
                }
            }
        }
        if explicit_fails.is_some_and(|f| (f.mask & Trap::Horizon.bit()) != 0) {
            errors.push(Diagnostic::new(
                Code::UndeclaredTrap,
                meta.span,
                format!(
                    "proof `{shown}` enforces zero-burn reversibility and cannot declare `Horizon` in `fails`"
                ),
            ));
        }
        for (cap, span) in [(Cap::Burn, burn_span), (Cap::Horizon, hor_span)] {
            if let Some(span) = span {
                errors.push(Diagnostic::new(
                    Code::UndeclaredCapability,
                    span,
                    format!(
                        "proof `{shown}` requires zero-burn reversibility and cannot use capability `{}`",
                        cap.name()
                    ),
                ));
            }
        }
        if let Some(target) = meta.target.as_deref()
            && let Some(tinfo) = registry.templates.get(target)
        {
            check_template_target_compat(
                &shown,
                target,
                meta.span,
                explicit_needs,
                explicit_fails,
                tinfo,
                registry,
                errors,
            );
        }
    } else {
        let mask = explicit_needs.map_or(ZERO_BURN_MASK, |d| d.mask);
        for (cap, span) in [(Cap::Burn, burn_span), (Cap::Horizon, hor_span)] {
            if (mask & cap.bit()) == 0
                && let Some(span) = span
            {
                errors.push(Diagnostic::new(
                    Code::UndeclaredCapability,
                    span,
                    format!(
                        "law `{shown}` requires zero-burn purity and cannot use capability `{}`",
                        cap.name()
                    ),
                ));
            }
        }
    }
}

pub(crate) fn template_forbidden_caps(
    name: &str,
    registry: &LawRegistry,
    visited: &mut HashSet<String>,
) -> (Option<Span>, Option<Span>) {
    if !visited.insert(name.to_owned()) {
        return (None, None);
    }
    let Some(info) = registry.templates.get(name) else {
        return (None, None);
    };
    let mut burn = info.direct_burn;
    let mut horizon = info.direct_horizon;
    if let Some(n) = info.effects.needs.filter(|d| !d.malformed) {
        if (n.mask & Cap::Burn.bit()) != 0 {
            burn = burn.or(Some(Span::default()));
        }
        if (n.mask & Cap::Horizon.bit()) != 0 {
            horizon = horizon.or(Some(Span::default()));
        }
    }
    for (callee, span) in &info.callees {
        let (cb, ch) = template_forbidden_caps(callee, registry, visited);
        if cb.is_some() {
            burn.get_or_insert(*span);
        }
        if ch.is_some() {
            horizon.get_or_insert(*span);
        }
    }
    (burn, horizon)
}
