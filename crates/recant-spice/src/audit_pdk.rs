#![doc = "PDK rule validation and per-transistor geometry bounds checks for [`crate::audit`]."]

use crate::audit::{PdkRules, Violation, ViolationKind};
use crate::audit_parse::ParsedFet;

pub(crate) fn validate_pdk_rules(pdk: &PdkRules, violations: &mut Vec<Violation>) -> bool {
    let mut ok = true;
    let mut bad = |msg: String| {
        ok = false;
        violations.push(Violation {
            kind: ViolationKind::DeviceBounds,
            subject: pdk.name.clone(),
            detail: msg,
        });
    };
    if !pdk.min_l_m.is_finite()
        || pdk.min_l_m <= 0.0
        || !pdk.max_l_m.is_finite()
        || pdk.max_l_m < pdk.min_l_m
    {
        bad(format!(
            "invalid PDK gate length bounds [{}, {}]",
            pdk.min_l_m, pdk.max_l_m
        ));
    }
    if !pdk.width_per_fin_m.is_finite() || pdk.width_per_fin_m <= 0.0 {
        bad(format!(
            "invalid PDK width_per_fin_m {}",
            pdk.width_per_fin_m
        ));
    }
    if !pdk.min_w_m.is_finite()
        || pdk.min_w_m <= 0.0
        || !pdk.max_w_m.is_finite()
        || pdk.max_w_m < pdk.min_w_m
    {
        bad(format!(
            "invalid PDK width bounds [{}, {}]",
            pdk.min_w_m, pdk.max_w_m
        ));
    }
    if pdk.min_nfin == 0 || pdk.max_nfin < pdk.min_nfin {
        bad(format!(
            "invalid PDK fin bounds [{}..={}]",
            pdk.min_nfin, pdk.max_nfin
        ));
    }
    if !pdk.rel_tol.is_finite() || pdk.rel_tol < 0.0 || pdk.rel_tol >= 1.0 {
        bad(format!("invalid PDK rel_tol {}", pdk.rel_tol));
    }
    ok
}

pub(crate) fn check_fet_bounds(
    f: &ParsedFet,
    pdk: &PdkRules,
    pdk_valid: bool,
    violations: &mut Vec<Violation>,
) -> (bool, i64, u32) {
    for err in &f.param_errors {
        violations.push(Violation {
            kind: ViolationKind::MalformedElement,
            subject: f.name.clone(),
            detail: err.clone(),
        });
    }
    let is_nmos = if f.model.starts_with("nmos") || f.model.starts_with("nfet") {
        true
    } else if f.model.starts_with("pmos") || f.model.starts_with("pfet") {
        false
    } else {
        violations.push(Violation {
            kind: ViolationKind::DeviceBounds,
            subject: f.name.clone(),
            detail: format!("unrecognized transistor model polarity '{}'", f.model),
        });
        matches!(f.b.as_str(), "0" | "vss" | "gnd")
    };
    if !pdk.allowed_models.is_empty() && !pdk.allowed_models.iter().any(|m| m == &f.model) {
        violations.push(Violation {
            kind: ViolationKind::DeviceBounds,
            subject: f.name.clone(),
            detail: format!("model '{}' is not allowed by {} PDK", f.model, pdk.name),
        });
    }
    let l_pm = check_length(f, pdk, pdk_valid, violations);
    let eff_fins = check_width_and_fins(f, pdk, pdk_valid, violations);
    (is_nmos, l_pm, eff_fins)
}

fn check_length(
    f: &ParsedFet,
    pdk: &PdkRules,
    pdk_valid: bool,
    violations: &mut Vec<Violation>,
) -> i64 {
    match f.l_m {
        Some(l) if l.is_finite() && l > 0.0 => {
            if pdk_valid {
                let lo = pdk.min_l_m * (1.0 - pdk.rel_tol);
                let hi = pdk.max_l_m * (1.0 + pdk.rel_tol);
                if !(l >= lo && l <= hi) {
                    violations.push(Violation {
                        kind: ViolationKind::DeviceBounds,
                        subject: f.name.clone(),
                        detail: format!(
                            "L={l:e} m outside {} bounds [{:e}, {:e}] m",
                            pdk.name, pdk.min_l_m, pdk.max_l_m
                        ),
                    });
                }
            }
            (l * 1e12).round() as i64
        }
        Some(l) => {
            violations.push(Violation {
                kind: ViolationKind::DeviceBounds,
                subject: f.name.clone(),
                detail: format!("non-positive or non-finite gate length L={l:e} m"),
            });
            0
        }
        None => {
            violations.push(Violation {
                kind: ViolationKind::DeviceBounds,
                subject: f.name.clone(),
                detail: "missing gate length parameter L".to_string(),
            });
            0
        }
    }
}

fn check_width_and_fins(
    f: &ParsedFet,
    pdk: &PdkRules,
    pdk_valid: bool,
    violations: &mut Vec<Violation>,
) -> u32 {
    let mut eff_fins = 0u32;
    if let Some(nf) = f.nfin {
        let rounded = nf.round();
        let is_int = nf.is_finite()
            && pdk.rel_tol.is_finite()
            && (nf - rounded).abs() <= pdk.rel_tol * rounded.abs().max(1.0);
        if !is_int || !(rounded >= pdk.min_nfin as f64 && rounded <= pdk.max_nfin as f64) {
            violations.push(Violation {
                kind: ViolationKind::DeviceBounds,
                subject: f.name.clone(),
                detail: format!(
                    "nfin={nf} outside {} integer bounds [{}..={}]",
                    pdk.name, pdk.min_nfin, pdk.max_nfin
                ),
            });
        } else {
            eff_fins = rounded as u32;
        }
    }
    if let Some(w) = f.w_m {
        if !w.is_finite() || w <= 0.0 {
            violations.push(Violation {
                kind: ViolationKind::DeviceBounds,
                subject: f.name.clone(),
                detail: format!("non-positive or non-finite W={w:e} m"),
            });
        } else if pdk_valid {
            let lo = pdk.min_w_m * (1.0 - pdk.rel_tol);
            let hi = pdk.max_w_m * (1.0 + pdk.rel_tol);
            if !(w >= lo && w <= hi) {
                violations.push(Violation {
                    kind: ViolationKind::DeviceBounds,
                    subject: f.name.clone(),
                    detail: format!(
                        "W={w:e} m outside {} bounds [{:e}, {:e}] m",
                        pdk.name, pdk.min_w_m, pdk.max_w_m
                    ),
                });
            } else {
                let fins_f = w / pdk.width_per_fin_m;
                let fins_r = fins_f.round();
                let err = (fins_f - fins_r).abs();
                let tol = pdk.rel_tol * fins_r.max(1.0);
                if !err.is_finite() || !tol.is_finite() || err > tol {
                    violations.push(Violation {
                        kind: ViolationKind::DeviceBounds,
                        subject: f.name.clone(),
                        detail: format!(
                            "W={w:e} m is not an integer multiple of {} fin width {:e} m",
                            pdk.name, pdk.width_per_fin_m
                        ),
                    });
                } else {
                    let w_fins = fins_r as u32;
                    if eff_fins > 0 && eff_fins != w_fins {
                        violations.push(Violation {
                            kind: ViolationKind::DeviceBounds,
                            subject: f.name.clone(),
                            detail: format!(
                                "W={w:e} m implies {w_fins} fins, inconsistent with nfin={eff_fins}"
                            ),
                        });
                    } else if eff_fins == 0 {
                        eff_fins = w_fins;
                    }
                }
            }
        }
    }
    if f.nfin.is_none() && f.w_m.is_none() {
        violations.push(Violation {
            kind: ViolationKind::DeviceBounds,
            subject: f.name.clone(),
            detail: "missing both nfin and W sizing parameters".to_string(),
        });
    }
    eff_fins
}
