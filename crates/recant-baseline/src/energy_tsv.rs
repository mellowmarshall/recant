//! Baseline A's measured energy per workload as one tab-separated table,
//! the input of the stage-2 energy parameters (issue #23,
//! `recant-calibrate` in crates/recant-energy): read back from the "Every
//! workload (gated)" tables of reports this crate wrote
//! ([`crate::model_markdown::SUITE_HEAD`]), because a report outlives its
//! run directory (the raw outputs are deleted for disk). A later report's
//! row replaces an earlier one's for the same workload; the flop count is
//! the last report's. `combinational_nj` is the Combinational group's
//! energy per run of the workload's "Power and energy" section (gated,
//! timed), `-` where the report has none (sampled workloads). The clock is
//! the design's ([`crate::design::PERIOD_PS`]).
//!
//! `recant-baseline energy-tsv OUT.tsv [--read-by WHO] LABEL=REPORT.md...`
//! writes it; each LABEL (for example `#272 run, PR #277`) names its
//! report in the header, since the report files are not in the
//! repository, and WHO (default [`READ_BY`]) names the table's reader. A
//! run of a few workloads gets a table of its own (#341's
//! `data/baseline_a_crc32_table.tsv`), not rows added to another run's.

use crate::design::PERIOD_PS;
use crate::model_markdown::SUITE_HEAD;

/// The column names, in order.
pub const COLUMNS: [&str; 9] = [
    "workload",
    "figure",
    "cycles",
    "retired",
    "energy_nj",
    "pj_per_instr",
    "alpha_cmos",
    "combinational_nj",
    "report",
];

/// The reader of `data/baseline_a.tsv`, the header's default.
pub const READ_BY: &str = "scripts/generate/all.sh";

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
    /// The Combinational group's energy per run (nJ), as written, or `-`.
    pub combinational: String,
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
            combinational: combinational(text, c[0]).unwrap_or_else(|| "-".into()),
            report,
        });
    }
    Ok((rows, flops))
}

/// The Combinational group's energy per run of `workload`'s gated, timed
/// power section, as written.
fn combinational(text: &str, workload: &str) -> Option<String> {
    let head = format!("## Power and energy: {workload}, gated, gate-level sdf\n");
    let at = text.find(&head)? + head.len();
    let row = text[at..]
        .lines()
        .take_while(|l| !l.starts_with("## "))
        .find(|l| l.starts_with("| Combinational |"))?;
    let cell = row.trim_matches('|').split('|').map(str::trim).nth(5)?;
    cell.parse::<f64>().ok().map(|_| cell.to_string())
}

/// The table of `reports` (each a name and its text), in order, read by
/// `read_by` (the header says so).
pub fn table(reports: &[(String, String)], read_by: &str) -> Result<String, String> {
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
    // the command as run: `--read-by` shown when it was given
    let reader = match read_by {
        READ_BY => "",
        _ => " --read-by WHO",
    };
    let mut s = format!(
        "# Baseline A (issue #22): energy per workload, gated PicoRV32, ASAP7 TT, timed gate-level\n\
         # activity, written by `recant-baseline energy-tsv OUT.tsv{reader} LABEL=REPORT.md...` from the tool's own\n\
         # reports (the run directories and the report files are not kept; this table is the record).\n\
         # It is the source of its facts in the repo: no committed input reproduces it, so it is not a generated file (PLAYBOOK §4); a new run is a new measurement. Columns: crates/recant-baseline/src/energy_tsv.rs.\n\
         # {read_by} reads this file.\n\
         {names}flops\t{flops}\nclock_hz\t{}\n{}\n",
        1e12 / f64::from(PERIOD_PS),
        COLUMNS.join("\t")
    );
    for r in &rows {
        s += &format!(
            "{}\t{}\t{}\t{}\t{}\n",
            r.workload,
            r.figure,
            r.cells.join("\t"),
            r.combinational,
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
        let t = table(&[("a".into(), a), ("b".into(), b)], READ_BY).unwrap();
        assert!(t.contains("flops\t1953\n"), "{t}");
        assert!(
            t.contains("\n# scripts/generate/all.sh reads this file.\n"),
            "{t}"
        );
        assert!(
            t.contains("`recant-baseline energy-tsv OUT.tsv LABEL=REPORT.md...`"),
            "{t}"
        );
        assert!(
            t.contains("crc32\tmeasured\t10\t2\t2.0\t1.0\t0.03\t-\t1\n"),
            "{t}"
        );
        assert!(
            t.contains("fft\tsampled\t10\t2\t3.0\t1.5\t0.04\t-\t2\n"),
            "{t}"
        );
        assert!(!t.contains("fft\tmeasured"), "{t}");
    }

    #[test]
    fn the_combinational_group_is_read_from_its_section() {
        let mut a = report("| crc32 | measured | 10 | 2 | 5.0 | 2.0 | 1.0 | 0.03 | x |");
        a += "## Power and energy: crc32, gated, gate-level sdf\n\n| group | a | b | c | d | e |\n\
              | Sequential | 1 | 1 | 1 | 1 | 9.5 |\n| Combinational | 1 | 1 | 1 | 1 | 1.25 |\n";
        let t = table(&[("a".into(), a)], "crates/x").unwrap();
        assert!(t.contains("\n# crates/x reads this file.\n"), "{t}");
        assert!(
            t.contains("`recant-baseline energy-tsv OUT.tsv --read-by WHO LABEL=REPORT.md...`"),
            "{t}"
        );
        assert!(
            t.contains("crc32\tmeasured\t10\t2\t2.0\t1.0\t0.03\t1.25\t1\n"),
            "{t}"
        );
        assert!(t.contains("clock_hz\t500000000\n"), "{t}");
    }

    #[test]
    fn a_foreign_table_is_refused() {
        let bad = report("| fft | measured | 10 | 2 |");
        assert!(table(&[("a".into(), bad)], READ_BY).is_err());
        let head = report("").replace(SUITE_HEAD, "| workload | figure |");
        assert!(read(&head, 1).is_err());
    }
}
