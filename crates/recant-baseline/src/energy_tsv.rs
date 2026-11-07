//! Baseline A's measured energy per workload as one tab-separated table,
//! the input of the calibrated energy parameters (issue #23,
//! `recant-calibrate` in crates/recant-energy): read back from the "Every
//! workload (gated)" tables of reports this crate wrote
//! ([`crate::model_markdown::SUITE_HEAD`]), because a report outlives its
//! run directory (the raw outputs are deleted for disk). A later report's
//! row replaces an earlier one's for the same workload; the flop count is
//! the last report's.
//!
//! `recant-baseline energy-tsv OUT.tsv REPORT.md...` writes it.

use crate::model_markdown::SUITE_HEAD;

/// The column names, in order.
pub const COLUMNS: [&str; 8] = [
    "workload",
    "figure",
    "cycles",
    "retired",
    "energy_nj",
    "pj_per_instr",
    "alpha_cmos",
    "report",
];

/// One workload's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The workload.
    pub workload: String,
    /// `measured` (a full timed gate-level run) or `sampled` (timed windows).
    pub figure: String,
    /// The cells of the report's columns 3, 4, 6, 7 and 8 (cycles, retired,
    /// energy/run, energy/instr, α_CMOS), as written.
    pub cells: [String; 5],
    /// The report it was read from (its index in the inputs, from 1).
    pub report: usize,
}

/// The gated design's rows of one report, and its flop count (`gated`:
/// `A of N flops`).
pub fn read(text: &str, report: usize) -> Result<(Vec<Row>, Option<u64>), String> {
    let flops = text
        .lines()
        .find(|l| l.starts_with("- `gated`: ") && l.contains(" flops ("))
        .and_then(|l| l.split(" of ").nth(1)?.split(' ').next()?.parse().ok());
    let start = text
        .find("## Every workload (gated)")
        .ok_or("no \"Every workload (gated)\" table")?;
    let mut lines = text[start..].lines().skip(2);
    if lines.next() != Some(SUITE_HEAD) {
        return Err("the table's header is not this crate's SUITE_HEAD".into());
    }
    let mut rows = Vec::new();
    for l in lines.skip(1).take_while(|l| l.starts_with('|')) {
        let c: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
        if c.len() != 9 {
            return Err(format!("row `{l}`: {} cells, 9 expected", c.len()));
        }
        for k in [2, 3, 5, 6, 7] {
            c[k].parse::<f64>()
                .map_err(|_| format!("row `{l}`: `{}` is not a number", c[k]))?;
        }
        rows.push(Row {
            workload: c[0].to_string(),
            figure: c[1].to_string(),
            cells: [c[2], c[3], c[5], c[6], c[7]].map(String::from),
            report,
        });
    }
    Ok((rows, flops))
}

/// The table of `reports` (each a name and its text), in order.
pub fn table(reports: &[(String, String)]) -> Result<String, String> {
    let mut rows: Vec<Row> = Vec::new();
    let mut flops = None;
    let mut names = String::new();
    for (k, (name, text)) in reports.iter().enumerate() {
        let (rs, f) = read(text, k + 1).map_err(|e| format!("{name}: {e}"))?;
        flops = f.or(flops);
        for r in rs {
            rows.retain(|x| x.workload != r.workload);
            rows.push(r);
        }
        names += &format!("# report {}: {name}\n", k + 1);
    }
    let flops = flops.ok_or("no report states the gated design's flop count")?;
    let mut s = format!(
        "# Baseline A (issue #22; PRs #272, #276, #278): energy per workload, gated PicoRV32, ASAP7 TT,\n\
         # timed gate-level activity, written by `recant-baseline energy-tsv OUT.tsv REPORT.md...` from the\n\
         # tool's own reports (the run directories are deleted). Do not edit: rerun the command.\n\
         # Columns: crates/recant-baseline/src/energy_tsv.rs. scripts/generate/all.sh reads this file.\n\
         {names}flops\t{flops}\n{}\n",
        COLUMNS.join("\t")
    );
    for r in &rows {
        s += &format!(
            "{}\t{}\t{}\t{}\n",
            r.workload,
            r.figure,
            r.cells.join("\t"),
            r.report
        );
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(rows: &str) -> String {
        format!(
            "- `gated`: 1707 of 1953 flops (87.4 %) are behind\n\n## Every workload (gated)\n\n{SUITE_HEAD}\n|---|\n{rows}\n## Next\n"
        )
    }

    #[test]
    fn a_later_report_replaces_a_workload() {
        let a = report(
            "| fft | measured | 10 | 2 | 5.0 | 1.0 | 0.5 | 0.02 | x |\n| crc32 | measured | 10 | 2 | 5.0 | 2.0 | 1.0 | 0.03 | x |",
        );
        let b = report("| fft | sampled | 10 | 2 | 5.0 | 3.0 | 1.5 | 0.04 | x |");
        let t = table(&[("a".into(), a), ("b".into(), b)]).unwrap();
        assert!(t.contains("flops\t1953\n"), "{t}");
        assert!(
            t.contains("crc32\tmeasured\t10\t2\t2.0\t1.0\t0.03\t1\n"),
            "{t}"
        );
        assert!(
            t.contains("fft\tsampled\t10\t2\t3.0\t1.5\t0.04\t2\n"),
            "{t}"
        );
        assert!(!t.contains("fft\tmeasured"), "{t}");
    }

    #[test]
    fn a_foreign_table_is_refused() {
        let bad = report("| fft | measured | 10 | 2 |");
        assert!(table(&[("a".into(), bad)]).is_err());
        let head = report("").replace(SUITE_HEAD, "| workload | figure |");
        assert!(read(&head, 1).is_err());
    }
}
