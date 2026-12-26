//! Deterministic comparison of static target costs.

use crate::park_safe::ParkSafeReport;
use crate::pebble::compare::push_json_str;
use recant_mir::target::TargetArch;
use std::fmt::Write;

/// JSON wire format version for target optimization comparisons.
pub const TARGET_OPT_SCHEMA_VERSION: &str = "1.0.0";

/// A verified target run with prices in static model units.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetOptMetrics {
    /// Architecture used for both optimization and scoring.
    pub target: TargetArch,
    /// Price of the original module.
    pub baseline_cost: u64,
    /// Price of the optimized module.
    pub optimized_cost: u64,
    /// Savings, baseline minus optimized.
    pub cost_delta: u64,
    /// Savings relative to baseline, zero for a free baseline.
    pub reduction_pct: f64,
    /// Accepted rewrites, including cancellations.
    pub rewrites_applied: usize,
}

impl TargetOptMetrics {
    pub(crate) fn new(target: TargetArch, report: ParkSafeReport) -> Self {
        let baseline_cost = report.cost_before;
        let optimized_cost = report.cost_after;
        let cost_delta = baseline_cost - optimized_cost;
        let reduction_pct = if baseline_cost == 0 {
            0.0
        } else {
            100.0 * cost_delta as f64 / baseline_cost as f64
        };
        Self {
            target,
            baseline_cost,
            optimized_cost,
            cost_delta,
            reduction_pct,
            rewrites_applied: report.rewrites_applied,
        }
    }
}

/// Comparison of the four built-in profiles in canonical target order.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetOptReport {
    /// Name of the entry procedure.
    pub kernel: String,
    /// One row per architecture.
    pub entries: Vec<TargetOptMetrics>,
    /// Lowest optimized score, with ties resolved in canonical order.
    pub best_target: TargetArch,
}

impl TargetOptReport {
    pub(crate) fn new(kernel: String, entries: Vec<TargetOptMetrics>) -> Self {
        let best_target = entries
            .iter()
            .min_by_key(|e| e.optimized_cost)
            .expect("four target profiles")
            .target;
        Self {
            kernel,
            entries,
            best_target,
        }
    }

    /// RFC 8259 JSON. Externally supplied non-finite percentages become null.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema_version\":");
        push_json_str(&mut out, TARGET_OPT_SCHEMA_VERSION);
        out.push_str(",\"kernel\":");
        push_json_str(&mut out, &self.kernel);
        out.push_str(",\"best_target\":");
        push_json_str(&mut out, self.best_target.name());
        out.push_str(",\"targets\":[");
        for (i, e) in self.entries.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str("{\"target\":");
            push_json_str(&mut out, e.target.name());
            let _ = write!(
                out,
                ",\"baseline_cost\":{},\"optimized_cost\":{},\"cost_delta\":{},\"reduction_pct\":",
                e.baseline_cost, e.optimized_cost, e.cost_delta
            );
            if e.reduction_pct.is_finite() {
                let _ = write!(out, "{}", e.reduction_pct);
            } else {
                out.push_str("null");
            }
            let _ = write!(out, ",\"rewrites_applied\":{}}}", e.rewrites_applied);
        }
        out.push_str("]}");
        out
    }

    /// Markdown table in the same order as the JSON rows.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from(
            "| Target | Baseline | Optimized | Savings | Reduction | Rewrites |\n| :--- | ---: | ---: | ---: | ---: | ---: |\n",
        );
        for e in &self.entries {
            let reduction = if e.reduction_pct.is_finite() {
                format!("{:.2}%", e.reduction_pct)
            } else {
                "n/a".to_string()
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} |",
                e.target,
                e.baseline_cost,
                e.optimized_cost,
                e.cost_delta,
                reduction,
                e.rewrites_applied
            );
        }
        let _ = writeln!(
            out,
            "\nBest target by optimized score is **{}**.",
            self.best_target
        );
        out
    }
}
