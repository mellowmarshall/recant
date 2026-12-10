//! The verdict of `recant harness` (`crate::harness`), as JSON and as a
//! table for people.
//!
//! **The JSON form** (`--json`), one object on one line: `{"ok",
//! "candidate", "laws_checked": [ID, ...], "diagnostics": [DIAGNOSTIC,
//! ...], "vectors": null | {"file", "vector_count", "passed", "failed",
//! "mismatch": null | {"vector", "engine", "direction", "want", "got"}},
//! "proofs": null | PROOFS, "budgets": null | BUDGETS, "rejections":
//! [{"gate", "reason"}, ...]}`. DIAGNOSTIC is recant-syntax's JSON
//! diagnostic, with its `hint` and `laws`; PROOFS and BUDGETS are the
//! objects of `recant check --json` (src/check_gate.rs). `vectors` and
//! `budgets` are null only when the candidate has diagnostics, `proofs`
//! also without `--prove`. `gate` is `static`, `vectors`, `contracts` or
//! `budgets`; `ok` is true exactly when `rejections` is empty. With
//! `--zero-burn`, and only then, `"zero_burn": null | {"ok", "burns",
//! "procedures": [NAME, ...]}` comes between `budgets` and `rejections`
//! (null when the candidate has diagnostics; `ok` exactly when `burns` is
//! 0; each burning procedure once, as the source names it), and `gate`
//! may be `zero_burn`. Nothing in
//! it depends on time, so two runs on one input give the same bytes.

use crate::check_gate::budgets_json;
use crate::check_prove::Proofs;
use crate::energy_notes::words;
use crate::harness::Verdict;
use recant_syntax::laws::strings;
use recant_syntax::render::string;

/// The verdict as one JSON object, with its line end.
pub(crate) fn json(v: &Verdict) -> String {
    let null = || "null".to_string();
    let rejections: Vec<String> = (v.rejections.iter())
        .map(|(g, why)| format!("{{\"gate\":{},\"reason\":{}}}", string(g), string(why)))
        .collect();
    let zero_burn = match (v.zero_burn_asked, &v.zero_burn) {
        (false, _) => String::new(),
        (true, None) => ",\"zero_burn\":null".to_string(),
        (true, Some(z)) => {
            let procs: Vec<String> = z.procedures.iter().map(|p| string(p)).collect();
            format!(
                ",\"zero_burn\":{{\"ok\":{},\"burns\":{},\"procedures\":[{}]}}",
                z.burns == 0,
                z.burns,
                procs.join(",")
            )
        }
    };
    format!(
        "{{\"ok\":{},\"candidate\":{},\"laws_checked\":{},\"diagnostics\":{},\"vectors\":{},\"proofs\":{},\"budgets\":{}{zero_burn},\"rejections\":[{}]}}\n",
        v.ok,
        string(&v.candidate),
        strings(&v.laws),
        v.diagnostics,
        v.vectors.as_ref().map_or_else(null, |x| x.json()),
        v.proofs.as_ref().map_or_else(null, Proofs::json),
        v.budgets.as_ref().map_or_else(null, budgets_json),
        rejections.join(",")
    )
}

/// The verdict as a table: one row per gate, its details under it.
pub(crate) fn human(v: &Verdict) -> String {
    let mut o = format!("harness: {}\n", v.candidate);
    let mut row = |gate: &str, ran: bool, detail: String| {
        let verdict = match (ran, v.rejections.iter().any(|(g, _)| *g == gate)) {
            (false, _) => "skip",
            (true, true) => "FAIL",
            (true, false) => "pass",
        };
        o += &format!("  {gate:<10} {verdict:<5} {detail}\n");
    };
    row(
        "static",
        true,
        format!("{} diagnostics", v.diagnostic_count),
    );
    let vectors = v.vectors.as_ref().map_or("not run".into(), |x| {
        let mut d = format!(
            "{} of {} vectors forward and backward on R-MIR and PISA-T",
            x.passed, x.vector_count
        );
        if let Some(m) = &x.mismatch {
            d += &format!(
                "\n    vector {} {} {}: want {}, got {}",
                m.vector, m.engine, m.direction, m.want, m.got
            );
        }
        d
    });
    row("vectors", v.vectors.is_some(), vectors);
    let proofs = v.proofs.as_ref().map_or("not asked (--prove)".into(), |p| {
        let solver = p.solver.as_deref().unwrap_or("no solver");
        let mut d = format!("{} contracts, {solver}", p.contract_count);
        for r in &p.results {
            d += &format!("\n    {}", r.human());
        }
        d
    });
    row("contracts", v.proofs.is_some(), proofs);
    let budgets = v.budgets.as_ref().map_or("not run".into(), |b| {
        let label = b.label.as_deref().unwrap_or("no entry point priced");
        let mut d = format!(
            "entry points budgeted: {} by {} (aJ {label})",
            b.entries.len(),
            b.file
        );
        for e in &b.entries {
            let verdict = ["over its budget", "within its budget"][usize::from(e.ok)];
            let worst = e.worst.as_ref().map_or("unbounded".to_string(), words);
            d += &format!("\n    {}  {verdict}: {worst}", e.procedure);
        }
        for n in &b.refusals {
            d += &format!("\n    {}", n.human());
        }
        d
    });
    row("budgets", v.budgets.is_some(), budgets);
    if v.zero_burn_asked {
        let detail = v.zero_burn.as_ref().map_or("not run".into(), |z| {
            if z.burns == 0 {
                "0 burn/unburn instructions".to_string()
            } else {
                z.words()
            }
        });
        row("zero_burn", v.zero_burn.is_some(), detail);
    }
    for (g, why) in &v.rejections {
        o += &format!("  rejected by {g}: {why}\n");
    }
    let verdict = ["REJECTED", "ACCEPTED"][usize::from(v.ok)];
    o += &format!(
        "{}: {verdict} (laws checked: {})\n",
        v.candidate,
        v.laws.join(", ")
    );
    o
}
