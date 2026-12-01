//! The differential η report as text (`recant-diff-eta`): markdown for
//! people and one TSV row per algorithm for tools. [`crate::diff_eta`],
//! [`crate::diff_eta_run`] and [`crate::diff_eta_price`] state what each
//! column means.

use crate::diff_eta::Lang;
use crate::diff_eta_price::{SWEEP, nominal};
use crate::diff_eta_report::{Line, Report, Spread, Summary, nominal_n_min};
use crate::diff_eta_run::{Fate, Measured, SOURCES};
use crate::profile::{CLASSES, Class};
use recant_energy::Range;
use std::collections::BTreeMap;
use std::fmt::Write;

/// A number for people: 4 significant digits at most.
pub fn num(x: f64) -> String {
    match x.abs() {
        a if a >= 1000.0 => format!("{x:.0}"),
        a if a >= 10.0 => format!("{x:.1}"),
        a if a >= 1.0 => format!("{x:.2}"),
        _ => format!("{x:.4}"),
    }
}

/// A range for people.
fn span(r: Range) -> String {
    format!("{}–{}", num(r.lo), num(r.hi))
}

/// A spread for people.
fn spread(s: Spread) -> String {
    s.map_or("–".into(), |(lo, mid, hi)| {
        format!("{} / {} / {}", num(lo), num(mid), num(hi))
    })
}

/// A share as a percentage.
fn pct(x: f64) -> String {
    format!("{:.1} %", 100.0 * x)
}

/// The calls of `m` by source.
fn calls(m: &Measured) -> String {
    let parts: Vec<String> = SOURCES
        .iter()
        .zip(m.by_source)
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| format!("{n} {}", s.name()))
        .collect();
    parts.join(", ")
}

/// The summary table.
fn summary_table(o: &mut String, ss: &[Summary]) {
    o.push_str("| Language | Algorithms | Lifted, checked, priced | Refused | Failed | Calls (published / edge / golden) | PISA-T steps per call, min / median / max | N_CMOS_min per call, η 0.977 (10 MHz, high end) | Floor (η = 1, high end) | Control share | Adiabatic share |\n|---|---|---|---|---|---|---|---|---|---|---|\n");
    for s in ss {
        let c = s.calls;
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} / {} / {} | {} | {} | {} | {} | {} |",
            s.lang.name(),
            s.algorithms,
            s.priced,
            s.refused,
            s.failed,
            c[0],
            c[1],
            c[2],
            spread(s.steps),
            spread(s.n_min),
            spread(s.floor),
            spread(s.control.map(|(a, b, c)| (100.0 * a, 100.0 * b, 100.0 * c))),
            spread(
                s.adiabatic
                    .map(|(a, b, c)| (100.0 * a, 100.0 * b, 100.0 * c))
            ),
        );
    }
    o.push_str("\n(min / median / max over each language's priced algorithms; shares in %.)\n");
}

/// The distinct labels of set `k` over the priced lines, with how many
/// figures carry each.
fn labels(r: &Report, k: usize) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (_, p) in r.lines.iter().filter_map(Line::ran) {
        *out.entry(p.sets[k].label.clone()).or_insert(0) += 1;
    }
    out
}

/// The report as markdown.
pub fn markdown(r: &Report) -> String {
    let (ten, one) = (&r.sets[0], &r.sets[1]);
    let mut o = String::from("# Differential suite η report (#53)\n\n");
    o += "Written by `recant-diff-eta` (crates/recant-cli/src/diff_eta*.rs). Every algorithm of the two \
differential suites is lifted from real compiler RV32IM LLVM IR (rustc's `crates/recant-lift-kernels/ir32/suite.ll`; \
clang's `crates/recant-lift/tests/data/clang_c99/*_rv32im.ll`), compiled to PISA-T, and run forward and backward on the \
R-MIR interpreter and the emulator on each golden call (native code's or the compiled C's result), then counted by class \
(`recant profile`) and priced on its PISA-T counts by `recant_energy::estimate`. Figures are of the unoptimized lifts \
(`--opt` needs a Z3 certificate per program).\n\n";
    o += "**No CMOS count is made up.** None of these algorithms is a Baseline A workload and none has a measured RV32IM \
count, so there is no multiplier M and no η* against a CMOS program. **N_CMOS_min** is a call's energy in units of \
E_CMOS: the RV32 instructions a CMOS program must retire per call for Recant to tie at that η (more: Recant wins). The \
**floor** is N_CMOS_min at η = 1 (fewer CMOS instructions than this beat Recant at every η: `Breakeven::Never`), the \
**ceiling** at η = 0 (at least this many lose to Recant at every η: `Breakeven::Always`); both are checked against \
`recant_energy::eta_breakeven`. Ranges are the sets' low–high ends.\n\n";
    let _ = writeln!(
        o,
        "Sets: `{}` (η {:?}, nominal {}) and `{}` (η {:?}, nominal {}).\n",
        ten.calibration.name,
        ten.eta.0,
        nominal(ten),
        one.calibration.name,
        one.eta.0,
        nominal(one)
    );
    for (k, p) in r.sets.iter().enumerate() {
        let _ = writeln!(o, "Labels of the `{}` figures:\n", p.calibration.name);
        for (label, n) in labels(r, k) {
            let _ = writeln!(o, "- {n} algorithms: {label}");
        }
        o.push('\n');
    }
    if let Some(om) = &ten.omitted {
        let _ = writeln!(o, "Omitted from every figure: {om}\n");
    }
    o += "## Summary\n\n";
    summary_table(&mut o, &r.summaries());
    o += "\n## Per algorithm\n\nCounts are PISA-T steps per call (the mean over the calls); u is R-MIR's \
uncompute/forward (`recant profile`). N_CMOS_min columns are per call.\n\n";
    let etas: Vec<String> = ten.eta.0.iter().map(|e| format!("η {e}")).collect();
    let _ = writeln!(
        o,
        "| Suite | Algorithm | Contract | Calls | R-MIR steps | PISA-T steps (min–max) | forward | uncompute | burn | park | memory | control | u | {} (10 MHz) | η {} (1 MHz) | Floor | Ceiling | Control share | Adiabatic share |",
        etas.join(" | "),
        nominal(one)
    );
    o += &format!("|{}\n", "---|".repeat(18 + etas.len()));
    for l in &r.lines {
        let Some((m, p)) = l.ran() else { continue };
        let n = m.calls() as f64;
        let per = |c: Class| num(m.pisa.get(c) as f64 / n);
        let cs: Vec<String> = CLASSES.iter().map(|(c, _)| per(*c)).collect();
        let ten_at: Vec<String> = p.sets[0].at.iter().map(|(_, r)| span(*r)).collect();
        let one_at = p.sets[1]
            .at
            .iter()
            .find(|(e, _)| *e == nominal(one))
            .map_or("–".into(), |(_, r)| span(*r));
        let _ = writeln!(
            o,
            "| {} | `{}` | {:?} | {} | {} | {} ({}–{}) | {} | {} | {} | {} | {} | {} | {} | {} |",
            l.row.suite,
            l.row.name,
            m.contract,
            calls(m),
            num(m.rmir.steps as f64 / n),
            num(m.pisa.steps as f64 / n),
            m.pisa_range.0,
            m.pisa_range.1,
            cs.join(" | "),
            m.rmir.u().map_or("–".into(), num),
            ten_at.join(" | "),
            one_at,
            span(p.floor),
            span(p.ceiling),
            pct(p.shares[Class::Control as usize]),
            pct(p.adiabatic),
        );
    }
    o += "\n## η sensitivity\n\nN_CMOS_min per call with the 10 MHz set's other inputs, at each η.\n\n";
    let sw: Vec<String> = SWEEP.iter().map(|e| format!("η {e}")).collect();
    let _ = writeln!(o, "| Suite | Algorithm | {} |", sw.join(" | "));
    o += &format!("|{}\n", "---|".repeat(2 + sw.len()));
    for l in &r.lines {
        let Some((_, p)) = l.ran() else { continue };
        let at: Vec<String> = p.sweep.iter().map(|(_, r)| span(*r)).collect();
        let _ = writeln!(
            o,
            "| {} | `{}` | {} |",
            l.row.suite,
            l.row.name,
            at.join(" | ")
        );
    }
    o += "\n## Without a figure\n\n| Suite | Algorithm | Why |\n|---|---|---|\n";
    for l in &r.lines {
        if let Some(why) = l.why_none() {
            let why = why.replace('|', "\\|").replace('\n', " ");
            let _ = writeln!(o, "| {} | `{}` | {why} |", l.row.suite, l.row.name);
        }
    }
    o
}

/// The report as TSV: one row per algorithm (an empty figure where it
/// has none).
pub fn tsv(r: &Report) -> String {
    let classes: Vec<&str> = CLASSES.iter().map(|(_, n)| *n).collect();
    let mut o = format!(
        "suite\tlanguage\talgorithm\tstatus\tcalls\trmir_steps\tpisa_steps\t{}\tn_cmos_min_lo\tn_cmos_min_hi\tfloor_hi\tceiling_hi\tcontrol_share\tadiabatic_share\n",
        classes.join("\t")
    );
    for l in &r.lines {
        let lang = match l.row.lang {
            Lang::Rust => "rust",
            Lang::C99 => "c99",
        };
        let head = format!("{}\t{lang}\t{}", l.row.suite, l.row.name);
        let Some((m, p)) = l.ran() else {
            let status = match l.row.outcome {
                Fate::Refused(_) => "refused",
                _ => "failed",
            };
            let _ = writeln!(o, "{head}\t{status}{}", "\t".repeat(classes.len() + 9));
            continue;
        };
        let counts: Vec<String> = CLASSES
            .iter()
            .map(|(c, _)| m.pisa.get(*c).to_string())
            .collect();
        let eta = nominal(&r.sets[0]);
        let at = p.sets[0]
            .at
            .iter()
            .find(|(e, _)| *e == eta)
            .map(|(_, r)| *r);
        let at = at.unwrap_or(Range {
            lo: f64::NAN,
            hi: f64::NAN,
        });
        let _ = writeln!(
            o,
            "{head}\tpriced\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            m.calls(),
            m.rmir.steps,
            m.pisa.steps,
            counts.join("\t"),
            at.lo,
            nominal_n_min(p, &r.sets[0]),
            p.floor.hi,
            p.ceiling.hi,
            p.shares[Class::Control as usize],
            p.adiabatic
        );
    }
    o
}
