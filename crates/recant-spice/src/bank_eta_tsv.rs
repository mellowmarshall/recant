//! The clock efficiency rows of issue #18's slice 3 ([`crate::bank_report`])
//! as one tab-separated table, the input of the stage-2 energy
//! parameters (issue #23, `recant-calibrate` in crates/recant-energy).
//! `recant-bank SUITE.ll OUT.md OUT.tsv` writes it beside the report.
//!
//! One row per run that is not a ballast bracket, with a ballast, locked on
//! every cycle: its kind (`main`, `drift`, `q-models`, `traces`), trace, pick
//! (Hz), class-cost end, Q model, and per driver efficiency (low, high):
//! - `eta_*`: η on #142's basis, 1 − clock loss / (C_T·V²)
//!   ([`crate::bank_lock::Account::eta`]);
//! - `ct_per_delivered`: C_T·V² over the energy delivered to the data load,
//!   both per cycle: the factor that turns the energy a 2LAL deck's clocks
//!   deliver into the C_T·V² that η is a fraction of.

use crate::bank_report::{Kind, Row};

/// The column names, in order.
pub const COLUMNS: [&str; 8] = [
    "kind",
    "trace",
    "pick_hz",
    "end",
    "qmodel",
    "eta_drive_lo",
    "eta_drive_hi",
    "ct_per_delivered",
];

fn kind(k: Kind) -> &'static str {
    match k {
        Kind::Main => "main",
        Kind::Bracket => "bracket",
        Kind::Drift => "drift",
        Kind::QModels => "q-models",
        Kind::Traces => "traces",
    }
}

/// The table of `rows` (`traces` names their traces).
pub fn table(traces: &[String], rows: &[Row]) -> String {
    let mut s = format!(
        "# Resonator bank (issue #18 slice 3, PR #296): η per locked run with a ballast, written by\n\
         # `recant-bank SUITE.ll OUT.md OUT.tsv` (a circuit model with exact time steps; its [I] inputs\n\
         # are in its report). This table is the measured record, the source of its facts in the repo (not a generated file); a new run is a new measurement. Columns: crates/recant-spice/src/bank_eta_tsv.rs.\n\
         # scripts/generate/all.sh reads this file.\n{}\n",
        COLUMNS.join("\t")
    );
    let kept = rows
        .iter()
        .filter(|r| r.case.kind != Kind::Bracket && r.case.ballast.is_some() && r.all_locked());
    for r in kept {
        let (a, b) = &r.account;
        s += &format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            kind(r.case.kind),
            traces[r.case.trace],
            r.case.pick.f,
            r.case.end.name(),
            r.case.qm.name(),
            a.eta(),
            b.eta(),
            a.ct_v2 * a.cycles as f64 / a.delivered,
        );
    }
    s
}
