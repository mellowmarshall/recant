//! The measured summary of the 2LAL domain stop and restart runs of issue
//! #301 ([`crate::lal2_restart_report`]) as one tab-separated table, the
//! input of the core model's idle-stopped row (#363, through
//! `recant_energy::RESTART_TSV`). `recant-s2lal --restart-tsv OUT.tsv
//! CACHE.tsv` writes it from the run cache alone (nothing is simulated).
//!
//! One row per run of the chosen sequence ([`Plan::CHOSEN`]) at a pick's
//! supply, at every pick and corner × temperature pair (the droop runs are
//! not in it). Energies are joules, the domain's ([`STAGES`] stages: its
//! units' rail taps and the supply, no bank loss), from
//! [`crate::lal2_restart::account`] against the never-stopped reference at
//! the same pick and condition:
//! - `clocked_j`, `stopped_j`: the domain's energy per cycle, clocked and
//!   stopped;
//! - `restart_j`: its own stages' energy above an ideal stop and start,
//!   with ideal enable switches;
//! - `switches_j`: the enable switches' gate energy per stop, an estimate
//!   [I] computed (not simulated) by [`crate::lal2_enable::gate_energy`];
//! - `breakeven_cycles`: `(restart_j + switches_j) / (clocked_j −
//!   stopped_j)`, the idle length above which stopping saves energy.

use crate::lal2_restart::{self as rs, Plan};
use crate::lal2_restart_report::{Run, account_of};
use crate::vdd_flavor::Cond;

/// The domain's stages (two chains of [`rs::STAGES`]).
pub const STAGES: usize = 2 * rs::STAGES as usize;

/// The column names, in order.
pub const COLUMNS: [&str; 12] = [
    "clock_hz",
    "flavor",
    "vdd_v",
    "wire",
    "corner",
    "temp_c",
    "stages",
    "clocked_j",
    "stopped_j",
    "restart_j",
    "switches_j",
    "breakeven_cycles",
];

/// One row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The pick's clock, Hz.
    pub hz: f64,
    /// The pick's device flavor (its library name).
    pub flavor: &'static str,
    /// The pick's supply, volts.
    pub vdd: f64,
    /// The condition.
    pub cond: Cond,
    /// Energy per cycle, clocked.
    pub clocked: f64,
    /// Energy per cycle, stopped.
    pub stopped: f64,
    /// Restart energy of the domain's own stages.
    pub restart: f64,
    /// The enable switches' gate energy per stop [I].
    pub switches: f64,
}

impl Row {
    /// The break-even idle length with the switches, cycles.
    pub fn breakeven(&self) -> f64 {
        (self.restart + self.switches) / (self.clocked - self.stopped)
    }
}

fn line(r: &Row) -> String {
    format!(
        "{}\t{}\t{:.2}\tmedian\t{}\t{}\t{STAGES}\t{:e}\t{:e}\t{:e}\t{:e}\t{:.1}\n",
        r.hz,
        r.flavor,
        r.vdd,
        r.cond.corner,
        r.cond.temp,
        r.clocked,
        r.stopped,
        r.restart,
        r.switches,
        r.breakeven(),
    )
}

/// The rows of `runs`: the chosen sequence at each pick's supply, with its
/// account against the reference. An error names a run with no account.
pub fn rows(runs: &[Run]) -> Result<Vec<Row>, String> {
    let chosen = runs.iter().filter(|r| r.plan == Plan::CHOSEN && !r.droop);
    chosen
        .map(|r| {
            let a = account_of(runs, r).ok_or(format!(
                "{} MHz {}: no account (no reference run)",
                r.pick.hz / 1e6,
                r.cond.label()
            ))?;
            Ok(Row {
                hz: r.pick.hz,
                flavor: r.pick.flavor.lib(),
                vdd: r.pick.vdd,
                cond: r.cond,
                clocked: a.clocked,
                stopped: a.stopped,
                restart: a.restart,
                switches: r.switch,
            })
        })
        .collect()
}

/// The table of `rows`, with its header comment naming `cache` (the run
/// cache it was read from).
pub fn table(rows: &[Row], cache: &str, decks: &str) -> String {
    let mut s = format!(
        "# 2LAL domain stop and restart runs of issue #301 (PR #303), recorded by `recant-s2lal --restart-tsv OUT.tsv CACHE.tsv`\n\
         # from the run cache {cache} (real ngspice runs; the cache keys carry the deck). This table is the measured record, the source of its facts in the repo (not a generated file).\n\
         # The cache is not committed, so no committed input reproduces this file (PLAYBOOK §4). To measure again: `recant-s2lal --restart REPORT.md CACHE.tsv` from an empty CACHE.tsv\n\
         # (100 runs, the ASAP7 tools of scripts/spice/setup.sh), then `recant-s2lal --restart-tsv OUT.tsv CACHE.tsv`.\n\
         # Columns: crates/recant-spice/src/lal2_restart_tsv.rs (switches_j is an estimate [I]).\n\
         # The decks' fingerprints, LABEL=HASH as each run's cache key carries them (crates/recant-spice/src/lal2_deck_record.rs): the writer reads each row by such a key, so a record that it writes holds the measured runs' hashes; a test recomputes them, so a deck change marks this table a stale measurement.\n\
         {decks}{}\n",
        COLUMNS.join("\t")
    );
    for r in rows {
        s += &line(r);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_has_every_column_and_its_break_even() {
        let r = Row {
            hz: 10e6,
            flavor: "SRAM",
            vdd: 0.7,
            cond: Cond::TYPICAL,
            clocked: 62.1e-18,
            stopped: 0.87e-18,
            restart: 0.15e-18,
            switches: 15.2e-15,
        };
        let t = table(std::slice::from_ref(&r), "c.tsv", "");
        let body: Vec<&str> = t.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(body[0].split('\t').collect::<Vec<_>>(), COLUMNS);
        let cells: Vec<&str> = body[1].split('\t').collect();
        assert_eq!(cells.len(), COLUMNS.len());
        assert_eq!(
            &cells[..7],
            ["10000000", "SRAM", "0.70", "median", "TT", "25", "8"]
        );
        let num = |i: usize| cells[i].parse::<f64>().unwrap();
        assert_eq!(num(7), r.clocked);
        assert_eq!(num(10), r.switches);
        assert_eq!(num(11), (r.breakeven() * 10.0).round() / 10.0);
        assert!((r.breakeven() - 15.20015e-15 / 61.23e-18).abs() < 1e-9);
        assert!(t.contains("from the run cache c.tsv"));
    }
}
