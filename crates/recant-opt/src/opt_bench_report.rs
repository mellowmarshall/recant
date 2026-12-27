//! Verified, deterministic static R-MIR comparisons. Every row requires
//! paired L8 traces and exact round trips on both modules. L6 and L7 are
//! lowered by the front end, so MIR reports L1–L5 and L8. Expected stops
//! get separate differential probes because law audits require success.

use crate::pebble::compare::push_json_str;
use crate::target_opt::{TargetOptConfig, extended_with_model};
use recant_mir::interp::{self, State, Stop};
use recant_mir::ir::{Dir, Instr, Module};
use recant_mir::law_audit::{self, LawAuditConfig, LawVerdict};
use recant_mir::target::{Adiabatic2LalCostModel, TargetArch, TargetCostModel};
use recant_mir::wf;
use std::fmt::Write;

/// Architecture profiles for the benchmark, in report order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchTarget {
    /// Backend instruction count, with R-MIR fallback.
    PisaT,
    /// Four-phase adiabatic profile.
    Adiabatic2Lal,
    /// Eight-phase S2LAL ramp estimate for RTWO.
    Rtwo8Phase,
    /// Photonic mesh with passive crossings.
    OpticalMzi,
}

impl BenchTarget {
    /// Canonical benchmark order.
    pub const ALL: [Self; 4] = [
        Self::PisaT,
        Self::Adiabatic2Lal,
        Self::Rtwo8Phase,
        Self::OpticalMzi,
    ];

    /// Stable report identifier.
    pub fn name(self) -> &'static str {
        match self {
            Self::PisaT => TargetArch::PisaT.name(),
            Self::Adiabatic2Lal => TargetArch::Adiabatic2Lal.name(),
            Self::Rtwo8Phase => "rtwo-8-phase",
            Self::OpticalMzi => TargetArch::OpticalMzi.name(),
        }
    }

    /// RTWO is a physical preset outside MIR. Approximate its eight taps
    /// with the S2LAL ramp model at fixed period and CV². Halving the
    /// evaluation window doubles RC/T from 40 to 80 parts per thousand.
    fn model(self) -> Box<dyn TargetCostModel> {
        match self {
            Self::PisaT => TargetArch::PisaT.default_model(),
            Self::Adiabatic2Lal => TargetArch::Adiabatic2Lal.default_model(),
            Self::Rtwo8Phase => Box::new(Adiabatic2LalCostModel::from_rc_ramp(80, 8)),
            Self::OpticalMzi => TargetArch::OpticalMzi.default_model(),
        }
    }
}

/// One input module, its successful law witnesses and any expected traps.
pub struct OptBenchCase {
    /// Workload label, escaped during rendering.
    pub name: String,
    /// Original program.
    pub module: Module,
    /// Successful paired inputs and their secret positions.
    pub audit: LawAuditConfig,
    /// Flat inputs that must stop for the given reason in both directions.
    pub traps: Vec<(Vec<u32>, Stop)>,
}

/// Count the whole procedure table and main, once per static body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Body instructions including calls.
    pub instructions: usize,
    /// Explicit register exchanges.
    pub swaps: usize,
    /// Static price under the selected profile.
    pub cost: u64,
}

impl Snapshot {
    fn new(m: &Module, cost: u64) -> Self {
        let mut instructions = 0;
        let mut swaps = 0;
        for b in m.procs.iter().chain([&m.main]).flat_map(|p| &p.blocks) {
            instructions += b.body.len();
            swaps += b
                .body
                .iter()
                .filter(|i| matches!(i, Instr::Swap { .. }))
                .count();
        }
        Self {
            instructions,
            swaps,
            cost,
        }
    }

    fn json(self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"instructions\":{},\"swaps\":{},\"cost\":{}}}",
            self.instructions, self.swaps, self.cost
        );
    }
}

/// A pair that passed structural, dynamic and law checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptBenchRow {
    /// Workload label.
    pub workload: String,
    /// Profile used to extract and price both modules.
    pub target: BenchTarget,
    /// Original program.
    pub before: Snapshot,
    /// Verified output.
    pub after: Snapshot,
    /// Accepted rewrites including inline sites.
    pub rewrites: usize,
    /// Exact round trips per module.
    pub restored: usize,
    /// L8 comparisons per module.
    pub trace_pairs: usize,
    /// Inputs checked for the expected trap in both directions.
    pub trap_pairs: usize,
}

/// Completed comparisons with matching audit coverage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptBenchReport {
    /// Case order, then canonical profile order.
    pub rows: Vec<OptBenchRow>,
}

fn audit(m: &Module, cfg: &LawAuditConfig) -> Result<(usize, usize), String> {
    let laws = law_audit::audit(m, cfg)?;
    for (law, verdict) in laws.verdicts() {
        if *verdict != LawVerdict::Pass {
            return Err(format!("{law} {verdict:?}"));
        }
    }
    if laws.restored != cfg.inputs.len() || laws.comparisons == 0 {
        return Err("incomplete round-trip or trace evidence".into());
    }
    Ok((laws.restored, laws.comparisons))
}

fn check_traps(case: &OptBenchCase, out: &Module) -> Result<(), String> {
    let a = wf::check(&case.module).map_err(|_| "invalid original module")?;
    let b = wf::check(out).map_err(|_| "invalid optimized module")?;
    for (index, (words, expected)) in case.traps.iter().enumerate() {
        let start = State::flat(out.vars.len(), words).ok_or("missing trap input words")?;
        for dir in [Dir::Forward, Dir::Backward] {
            let run = |c: &wf::Checked| {
                interp::run_traced_bounded(c, dir, case.audit.step_limit, start.clone(), 0)
            };
            let (x, y) = (run(&a), run(&b));
            if *expected == Stop::Fuel
                || x.result != Err(*expected)
                || y.result != x.result
                || x.store_at_stop.is_none()
                || x.store_at_stop != y.store_at_stop
            {
                return Err(format!(
                    "{dir:?} trap {index} failed to preserve {expected} and store"
                ));
            }
        }
    }
    Ok(())
}

/// Optimize each case in canonical target order. Any missing proof, stop
/// mismatch or failed bounded comparison aborts the report.
pub fn run_opt_bench_suite(cases: &[OptBenchCase]) -> Result<OptBenchReport, String> {
    let mut rows = Vec::new();
    for case in cases {
        let evidence =
            audit(&case.module, &case.audit).map_err(|e| format!("{} input {e}", case.name))?;
        let config = TargetOptConfig {
            samples: case.audit.inputs.clone(),
            step_limit: case.audit.step_limit,
            ..TargetOptConfig::default()
        };
        for target in BenchTarget::ALL {
            let context = |e: String| format!("{} {} {e}", case.name, target.name());
            let (out, metrics) =
                extended_with_model(&case.module, target.model().as_ref(), &config)
                    .map_err(|e| context(e.to_string()))?;
            check_traps(case, &out).map_err(context)?;
            let (restored, trace_pairs) = audit(&out, &case.audit).map_err(context)?;
            if (restored, trace_pairs) != evidence {
                return Err(context("different audit coverage".into()));
            }
            rows.push(OptBenchRow {
                workload: case.name.clone(),
                target,
                before: Snapshot::new(&case.module, metrics.baseline_cost),
                after: Snapshot::new(&out, metrics.optimized_cost),
                rewrites: metrics.rewrites_applied,
                restored,
                trace_pairs,
                trap_pairs: case.traps.len(),
            });
        }
    }
    Ok(OptBenchReport { rows })
}

pub(crate) fn cell(text: &str) -> String {
    let mut result = String::new();
    for c in text.chars() {
        match c {
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                let _ = write!(result, "\\u{:04x}", c as u32);
            }
            '|' | '`' | '&' | '<' | '>' | '\\' | '[' | ']' | '*' | '~' => {
                let _ = write!(result, "&#{};", c as u32);
            }
            _ => result.push(c),
        }
    }
    result
}

impl OptBenchReport {
    /// RFC 8259 JSON. Counts and prices are integers, even for empty code.
    pub fn to_json(&self) -> String {
        let mut out = String::from(
            "{\"schema\":\"recant.opt.bench.v1\",\"rtwo_model\":\"s2lal-rc-ramp-80-8\",\"rows\":[",
        );
        for (index, r) in self.rows.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str("{\"workload\":");
            push_json_str(&mut out, &r.workload);
            out.push_str(",\"target\":");
            push_json_str(&mut out, r.target.name());
            out.push_str(",\"before\":");
            r.before.json(&mut out);
            out.push_str(",\"after\":");
            r.after.json(&mut out);
            let _ = write!(
                out,
                ",\"rewrites\":{},\"restored\":{},\"trace_pairs\":{},\"trap_pairs\":{}}}",
                r.rewrites, r.restored, r.trace_pairs, r.trap_pairs
            );
        }
        out.push_str("]}");
        out
    }

    /// One sanitized table row per workload and profile.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from(
            "| Workload | Target | Instructions | Swaps | Cost | Rewrites | Restored | L8 pairs | Trap pairs |\n|---|---|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        for r in &self.rows {
            let (a, b) = (r.before, r.after);
            let _ = writeln!(
                out,
                "| {} | {} | {} → {} | {} → {} | {} → {} | {} | {} | {} | {} |",
                cell(&r.workload),
                r.target.name(),
                a.instructions,
                b.instructions,
                a.swaps,
                b.swaps,
                a.cost,
                b.cost,
                r.rewrites,
                r.restored,
                r.trace_pairs,
                r.trap_pairs
            );
        }
        out.push_str(
            "\nRTWO uses an eight-phase S2LAL ramp estimate. Costs are static profile units.\n",
        );
        out
    }
}
