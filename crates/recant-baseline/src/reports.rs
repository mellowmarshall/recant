//! Parsers for the tool reports the flow writes: OpenSTA's `report_power`
//! and `report_worst_slack`/`report_tns`, OpenROAD's design area, cell
//! usage and detailed-route DRC file, and yosys's `stat`.

/// One row of `report_power`: watts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PowerRow {
    /// Internal power.
    pub internal: f64,
    /// Switching power.
    pub switching: f64,
    /// Leakage power.
    pub leakage: f64,
    /// Total power.
    pub total: f64,
}

/// `report_power`, by group.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Power {
    /// The groups in report order (Sequential, Combinational, Clock, Macro, Pad).
    pub groups: Vec<(String, PowerRow)>,
    /// The Total row.
    pub total: PowerRow,
}

impl Power {
    /// Parse the text of `report_power`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut p = Power::default();
        let mut have_total = false;
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 5 {
                continue;
            }
            let nums: Result<Vec<f64>, _> = f[1..5].iter().map(|s| s.parse::<f64>()).collect();
            let Ok(n) = nums else { continue };
            let row = PowerRow {
                internal: n[0],
                switching: n[1],
                leakage: n[2],
                total: n[3],
            };
            if f[0] == "Total" {
                p.total = row;
                have_total = true;
            } else {
                p.groups.push((f[0].to_string(), row));
            }
        }
        if !have_total || p.groups.is_empty() {
            return Err("no power table".into());
        }
        Ok(p)
    }

    /// The group named `name`.
    pub fn group(&self, name: &str) -> Option<PowerRow> {
        self.groups.iter().find(|(n, _)| n == name).map(|&(_, r)| r)
    }

    /// The largest relative difference between a column's group sum and
    /// its Total, and between each row's components and its total.
    pub fn reconcile_error(&self) -> f64 {
        let rel = |a: f64, b: f64| {
            if b == 0.0 {
                a.abs()
            } else {
                (a - b).abs() / b.abs()
            }
        };
        let sum = |f: fn(&PowerRow) -> f64| self.groups.iter().map(|(_, r)| f(r)).sum::<f64>();
        let t = &self.total;
        let mut worst: f64 = [
            rel(sum(|r| r.internal), t.internal),
            rel(sum(|r| r.switching), t.switching),
            rel(sum(|r| r.leakage), t.leakage),
            rel(sum(|r| r.total), t.total),
        ]
        .into_iter()
        .fold(0.0, f64::max);
        for (_, r) in self
            .groups
            .iter()
            .chain([(String::new(), self.total)].iter())
        {
            if r.total > 0.0 {
                worst = worst.max(rel(r.internal + r.switching + r.leakage, r.total));
            }
        }
        worst
    }
}

/// Timing closure from `report_worst_slack -max/-min` and `report_tns`,
/// in the Liberty time unit (ps).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slack {
    /// Worst setup slack.
    pub setup: f64,
    /// Worst hold slack.
    pub hold: f64,
    /// Total negative setup slack.
    pub tns: f64,
}

fn value_after(text: &str, key: &str) -> Result<f64, String> {
    text.lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix(key)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .ok_or(format!("no {key:?}"))
}

impl Slack {
    /// Parse the slack report.
    pub fn parse(text: &str) -> Result<Self, String> {
        Ok(Slack {
            setup: value_after(text, "worst slack max")?,
            hold: value_after(text, "worst slack min")?,
            tns: value_after(text, "tns max")?,
        })
    }

    /// Setup and hold both met.
    pub fn met(&self) -> bool {
        self.setup >= 0.0 && self.hold >= 0.0
    }
}

/// OpenROAD's `report_design_area`: area in µm² and utilization in percent.
pub fn design_area(text: &str) -> Result<(f64, f64), String> {
    let l = text
        .lines()
        .find(|l| l.starts_with("Design area"))
        .ok_or("no Design area line")?;
    let f: Vec<&str> = l.split_whitespace().collect();
    let area = f
        .get(2)
        .and_then(|s| s.parse().ok())
        .ok_or(format!("bad line {l:?}"))?;
    let util = f
        .get(4)
        .and_then(|s| s.trim_end_matches('%').parse().ok())
        .ok_or(format!("bad line {l:?}"))?;
    Ok((area, util))
}

/// The "Cell type report" table of OpenROAD's `report_cell_usage`:
/// `(type, count, area µm²)` per line, as printed (Fill cell, Tap cell,
/// Clock buffer, Sequential cell, ..., Total).
pub fn cell_usage(text: &str) -> Result<Vec<(String, u64, f64)>, String> {
    let mut lines = text
        .lines()
        .skip_while(|l| !l.starts_with("Cell type report:"));
    lines.next().ok_or("no Cell type report")?;
    let mut out = Vec::new();
    for l in lines.take_while(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = l.split_whitespace().collect();
        let (name, nums) = f.split_at(f.len().saturating_sub(2));
        let (Some(count), Some(area)) = (
            nums.first().and_then(|s| s.parse().ok()),
            nums.get(1).and_then(|s| s.parse().ok()),
        ) else {
            return Err(format!("bad cell usage line {l:?}"));
        };
        out.push((name.join(" "), count, area));
    }
    Ok(out)
}

/// The violation count of TritonRoute's last iteration, from the P&R log
/// (`[INFO DRT-0199]   Number of violations = N.`).
pub fn drc_violations(log: &str) -> Result<u64, String> {
    log.lines()
        .filter_map(|l| {
            l.split_once("Number of violations =")?
                .1
                .trim()
                .trim_end_matches('.')
                .parse()
                .ok()
        })
        .next_back()
        .ok_or("no detailed-route violation count".into())
}

/// yosys `stat -liberty`: the cell count and chip area (µm²).
pub fn yosys_stat(text: &str) -> Result<(u64, f64), String> {
    let cells = text
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() == 3 && f[2] == "cells")
                .then(|| f[0].parse().ok())
                .flatten()
        })
        .ok_or("no cells line")?;
    let area = text
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("Chip area for module")?
                .rsplit(' ')
                .next()?
                .parse()
                .ok()
        })
        .ok_or("no chip area")?;
    Ok((cells, area))
}

/// The dummy loads clock-tree synthesis inserted, from the P&R log
/// (`[INFO CTS-0207]  Dummy loads inserted N`); 0 when it inserted none.
pub fn cts_dummy_loads(log: &str) -> u64 {
    log.lines()
        .filter_map(|l| {
            l.split_once("Dummy loads inserted")?
                .1
                .trim()
                .parse::<u64>()
                .ok()
        })
        .sum()
}
