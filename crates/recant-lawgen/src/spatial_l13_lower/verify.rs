//! Only evidence from a complete, successful run is reportable.

use super::{
    CAPACITIES, Obligation, Report, WIDTHS, generate_spatial_l13_lower, replay, report::Row,
};
use crate::spatial_l13_laws::{parse_model, solve};

pub(super) fn check(case: &Obligation, n: usize, w: usize) -> Result<Row, String> {
    for (part, script, expected) in [
        ("premises", &case.premises, "sat"),
        ("boundary", &case.boundary, "sat"),
        ("theorem", &case.theorem, "unsat"),
    ] {
        let answer = solve(script)?;
        if answer.trim() != expected {
            return Err(format!("{part} expected {expected}, got {answer}"));
        }
    }
    let model = parse_model(&solve(&case.mutant)?, &case.inputs)?;
    if !replay::violates(case.law, n, &model) {
        return Err(format!("fault was not reproduced for {model:?}"));
    }
    Ok(Row {
        n,
        w,
        id: case.id,
        fault: case.fault,
        boundary: super::smt::boundary(case.law, n, w),
        model,
    })
}

/// Require live Z3 on every bound. Fail on missing tools, unknown results,
/// unsatisfiable premises, incorrect model sorts or failed independent replay.
pub fn verify_spatial_l13_lower() -> Result<Report, String> {
    let info = solve("(get-info :version)\n")?;
    let z3 = info
        .trim()
        .strip_prefix("(:version \"")
        .and_then(|s| s.strip_suffix("\")"))
        .filter(|s| !s.is_empty())
        .ok_or("missing Z3 version")?
        .to_owned();
    let mut rows = Vec::new();
    let mut bend = Vec::new();
    for n in CAPACITIES {
        for w in WIDTHS {
            bend.push((
                n,
                w,
                super::generate_spatial_l13_lower_bend_laws(n, w)?.count,
            ));
            for case in generate_spatial_l13_lower(n, w)? {
                rows.push(check(&case, n, w).map_err(|e| format!("{} N={n} W={w}: {e}", case.id))?);
            }
        }
    }
    Ok(Report { z3, rows, bend })
}
