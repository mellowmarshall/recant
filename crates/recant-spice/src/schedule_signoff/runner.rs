//! Live `ngspice 45.2` signoff oracle, tool locator, and analytical-vs-SPICE
//! schedule ranking comparison.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{asap7, ngspice};

use super::analytical::{AnalyticalMetrics, analyze_candidate};
use super::deck::emit_deck;
use super::deck_validate::DeckSummary;
use super::model::{ClockFamily, ScheduleKind, SignoffBenchmark};
use super::parse::{SpiceMetrics, parse_spice_measurements};
use super::{ANALYTICAL_PROVENANCE, SCHEMA_VERSION, SPICE_PROVENANCE, SignoffError};

/// Conservative peak memory estimate for one schedule signoff `ngspice` run (64 MiB).
pub const SIGNOFF_RUN_BYTES: u64 = 64 << 20;

/// Per-deck wall-time limit guarding against solver stalls.
pub const SIGNOFF_WALL_LIMIT: Duration = Duration::from_secs(60);

/// Resolved `ngspice` binary and library directory for live transient execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiceTools {
    /// Absolute path to the `ngspice` executable.
    pub ngspice: PathBuf,
    /// `SPICE_LIB_DIR` path passed to `ngspice -b -n`.
    pub lib_dir: PathBuf,
    /// Resolution provenance (`"tools_dir"` or `"path"`).
    pub source: &'static str,
}

/// Locate `ngspice` checking `tools_dir` (`RECANT_TOOLS` / `config/tools-dir`) before `path_env`.
pub fn locate_ngspice_in(
    tools_dir: &Path,
    path_env: Option<&OsStr>,
) -> Result<SpiceTools, SignoffError> {
    let candidate = tools_dir.join("bin/ngspice");
    if candidate.is_file() {
        return Ok(SpiceTools {
            ngspice: candidate,
            lib_dir: tools_dir.join("prefix/usr/share/ngspice"),
            source: "tools_dir",
        });
    }
    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            let bin = dir.join("ngspice");
            if bin.is_file() {
                let lib_dir = dir
                    .parent()
                    .map(|p| p.join("share/ngspice"))
                    .filter(|p| p.is_dir())
                    .unwrap_or(dir);
                return Ok(SpiceTools {
                    ngspice: bin,
                    lib_dir,
                    source: "path",
                });
            }
        }
    }
    Err(SignoffError::ToolUnavailable(format!(
        "ngspice not found under {}/bin/ngspice or PATH",
        tools_dir.display()
    )))
}

/// Locate live `ngspice` via [`asap7::tools_dir`] (`RECANT_TOOLS` or `config/tools-dir`)
/// before falling back to `PATH`.
pub fn locate_ngspice() -> Result<SpiceTools, SignoffError> {
    locate_ngspice_in(&asap7::tools_dir(), std::env::var_os("PATH").as_deref())
}

/// Analytical and optional live SPICE signoff bundle for one schedule candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateSignoff {
    /// Candidate schedule name.
    pub name: String,
    /// Schedule category.
    pub kind: ScheduleKind,
    /// Fast `[I] UNCALIBRATED` analytical estimates.
    pub analytical: AnalyticalMetrics,
    /// Live `[S] SPICE-SIMULATED (ngspice 45.2)` measurements when executed.
    pub spice: Option<SpiceMetrics>,
    /// Structural summary of the validated SPICE deck.
    pub deck_summary: DeckSummary,
}

/// Cross-check comparing analytical rankings against live `ngspice 45.2` rankings
/// between `PhaseBalanced` and `Unbalanced`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RankingAgreement {
    /// True when the analytical model ranks `PhaseBalanced` strictly better than `Unbalanced`.
    pub analytical_beats_unbalanced: bool,
    /// True when live `ngspice 45.2` ranks `PhaseBalanced` strictly better than `Unbalanced`.
    pub spice_beats_unbalanced: Option<bool>,
    /// True when analytical and live SPICE rankings agree.
    pub ranking_agrees: Option<bool>,
    /// Live SPICE dissipation reduction percentage from `Unbalanced` to `PhaseBalanced`.
    pub dissipation_reduction_pct: Option<f64>,
    /// Live SPICE supply ripple (`PAPR`) reduction percentage from `Unbalanced` to `PhaseBalanced`.
    pub papr_reduction_pct: Option<f64>,
    /// Live SPICE H-tree leaf skew reduction percentage from `Unbalanced` to `PhaseBalanced`.
    pub skew_reduction_pct: Option<f64>,
    /// Live SPICE adiabatic recovery efficiency gain in percentage points.
    pub eta_gain_pct_pts: Option<f64>,
}

/// Complete signoff comparison report for one placed benchmark.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkSignoffReport {
    /// Canonical benchmark identifier.
    pub benchmark_id: String,
    /// Placed kernel name.
    pub kernel: String,
    /// Recant edition (`"2026"` or `"2028"`).
    pub edition: String,
    /// Primary clock family.
    pub family: ClockFamily,
    /// Coupled secondary clock family when hybrid-bonded.
    pub secondary_family: Option<ClockFamily>,
    /// Per-candidate analytical and SPICE signoff results.
    pub candidates: Vec<CandidateSignoff>,
    /// Ranking agreement and delta summary between `PhaseBalanced` and `Unbalanced`.
    pub ranking: RankingAgreement,
}

/// Top-level schedule comparison suite report covering all benchmarks.
#[derive(Debug, Clone, PartialEq)]
pub struct SuiteSignoffReport {
    /// Canonical JSON schema version.
    pub schema_version: &'static str,
    /// Analytical provenance tag.
    pub analytical_provenance: &'static str,
    /// Live SPICE provenance tag when the suite ran.
    pub spice_provenance: Option<&'static str>,
    /// True when live `ngspice 45.2` simulations populated every candidate.
    pub spice_executed: bool,
    /// Per-benchmark signoff reports.
    pub benchmarks: Vec<BenchmarkSignoffReport>,
}

fn compute_ranking(candidates: &[CandidateSignoff]) -> RankingAgreement {
    let unbalanced = candidates
        .iter()
        .find(|c| c.kind == ScheduleKind::Unbalanced);
    let balanced = candidates
        .iter()
        .find(|c| c.kind == ScheduleKind::PhaseBalanced);
    let (Some(unb), Some(bal)) = (unbalanced, balanced) else {
        return RankingAgreement {
            analytical_beats_unbalanced: false,
            spice_beats_unbalanced: None,
            ranking_agrees: None,
            dissipation_reduction_pct: None,
            papr_reduction_pct: None,
            skew_reduction_pct: None,
            eta_gain_pct_pts: None,
        };
    };

    let anal_beats = bal.analytical.analytical_dissipation_fj
        < unb.analytical.analytical_dissipation_fj
        && bal.analytical.elmore_skew_ps < unb.analytical.elmore_skew_ps
        && bal.analytical.analytical_ripple_papr < unb.analytical.analytical_ripple_papr
        && bal.analytical.analytical_eta_recovery > unb.analytical.analytical_eta_recovery;

    let (spice_beats, agrees, diss_red, papr_red, skew_red, eta_gain) =
        match (&bal.spice, &unb.spice) {
            (Some(bs), Some(us)) => {
                let sb = bs.e_diss_fj < us.e_diss_fj
                    && bs.skew_ps < us.skew_ps
                    && bs.i_ripple_papr < us.i_ripple_papr
                    && bs.eta_recovery > us.eta_recovery;
                let dr = 100.0 * (1.0 - bs.e_diss_fj / us.e_diss_fj);
                let pr = 100.0 * (1.0 - bs.i_ripple_papr / us.i_ripple_papr);
                let sr = if us.skew_ps > 0.0 {
                    100.0 * (1.0 - bs.skew_ps / us.skew_ps)
                } else {
                    0.0
                };
                let eg = 100.0 * (bs.eta_recovery - us.eta_recovery);
                (
                    Some(sb),
                    Some(anal_beats == sb),
                    Some(dr),
                    Some(pr),
                    Some(sr),
                    Some(eg),
                )
            }
            _ => (None, None, None, None, None, None),
        };

    RankingAgreement {
        analytical_beats_unbalanced: anal_beats,
        spice_beats_unbalanced: spice_beats,
        ranking_agrees: agrees,
        dissipation_reduction_pct: diss_red,
        papr_reduction_pct: papr_red,
        skew_reduction_pct: skew_red,
        eta_gain_pct_pts: eta_gain,
    }
}

/// Evaluate analytical metrics and structurally validate all SPICE decks without invoking `ngspice`.
pub fn run_benchmark_analytical(
    bench: &SignoffBenchmark,
) -> Result<BenchmarkSignoffReport, SignoffError> {
    bench.validate()?;
    let mut results = Vec::with_capacity(bench.candidates.len());
    for cand in &bench.candidates {
        let analytical = analyze_candidate(bench, cand)?;
        let emitted = emit_deck(bench, cand)?;
        results.push(CandidateSignoff {
            name: cand.name.clone(),
            kind: cand.kind,
            analytical,
            spice: None,
            deck_summary: emitted.summary,
        });
    }
    let ranking = compute_ranking(&results);
    Ok(BenchmarkSignoffReport {
        benchmark_id: bench.id.clone(),
        kernel: bench.kernel.clone(),
        edition: bench.edition.clone(),
        family: bench.family,
        secondary_family: bench.hybrid_bridge.map(|hb| hb.secondary_family),
        candidates: results,
        ranking,
    })
}

/// Execute live `ngspice 45.2` transient simulations for every candidate in `bench`.
pub fn run_benchmark_spice(
    bench: &SignoffBenchmark,
    tools: &SpiceTools,
) -> Result<BenchmarkSignoffReport, SignoffError> {
    bench.validate()?;
    let mut results = Vec::with_capacity(bench.candidates.len());
    for cand in &bench.candidates {
        let analytical = analyze_candidate(bench, cand)?;
        let emitted = emit_deck(bench, cand)?;
        let output = ngspice::sized(SIGNOFF_RUN_BYTES, || {
            ngspice::with_wall_limit(SIGNOFF_WALL_LIMIT, || {
                ngspice::run(&tools.ngspice, &tools.lib_dir, &emitted.deck)
            })
        })
        .map_err(|e| SignoffError::SimulationFailed {
            candidate: cand.name.clone(),
            detail: e.to_string(),
        })?;
        let spice = parse_spice_measurements(bench, cand, &emitted, &output)?;
        results.push(CandidateSignoff {
            name: cand.name.clone(),
            kind: cand.kind,
            analytical,
            spice: Some(spice),
            deck_summary: emitted.summary,
        });
    }
    let ranking = compute_ranking(&results);
    Ok(BenchmarkSignoffReport {
        benchmark_id: bench.id.clone(),
        kernel: bench.kernel.clone(),
        edition: bench.edition.clone(),
        family: bench.family,
        secondary_family: bench.hybrid_bridge.map(|hb| hb.secondary_family),
        candidates: results,
        ranking,
    })
}

/// Run analytical signoff and deck validation across a benchmark slice without invoking `ngspice`.
pub fn run_suite_analytical(
    benchmarks: &[SignoffBenchmark],
) -> Result<SuiteSignoffReport, SignoffError> {
    let mut reports = Vec::with_capacity(benchmarks.len());
    for bench in benchmarks {
        reports.push(run_benchmark_analytical(bench)?);
    }
    Ok(SuiteSignoffReport {
        schema_version: SCHEMA_VERSION,
        analytical_provenance: ANALYTICAL_PROVENANCE,
        spice_provenance: None,
        spice_executed: false,
        benchmarks: reports,
    })
}

/// Execute live `ngspice 45.2` transient signoff across every benchmark in `benchmarks`.
pub fn run_suite_spice(
    benchmarks: &[SignoffBenchmark],
    tools: &SpiceTools,
) -> Result<SuiteSignoffReport, SignoffError> {
    if benchmarks.is_empty() {
        return Err(SignoffError::InvalidParameter {
            field: "benchmarks",
            detail: "live signoff requires at least one benchmark".into(),
        });
    }
    let mut reports = Vec::with_capacity(benchmarks.len());
    for bench in benchmarks {
        reports.push(run_benchmark_spice(bench, tools)?);
    }
    Ok(SuiteSignoffReport {
        schema_version: SCHEMA_VERSION,
        analytical_provenance: ANALYTICAL_PROVENANCE,
        spice_provenance: Some(SPICE_PROVENANCE),
        spice_executed: true,
        benchmarks: reports,
    })
}
