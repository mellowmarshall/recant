//! Deterministic Markdown signoff table exporter clearly separating
//! `[I] UNCALIBRATED` estimates from `[S] SPICE-SIMULATED (ngspice 45.2)`.

use std::fmt::Write as _;

use super::SPICE_PROVENANCE;
use super::runner::{BenchmarkSignoffReport, SuiteSignoffReport};

fn md_cell(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('`', "\\`")
        .replace(['\r', '\n'], " ")
}

fn write_md_benchmark(out: &mut String, b: &BenchmarkSignoffReport) {
    let topology = match b.secondary_family {
        Some(sec) => format!("{} + {} (Hybrid-Bond)", b.family.label(), sec.label()),
        None => b.family.label().to_string(),
    };
    let _ = writeln!(
        out,
        "## `{}` — {} (Edition `\"{}\"`)\n",
        md_cell(&b.benchmark_id),
        md_cell(&topology),
        md_cell(&b.edition)
    );
    let _ = writeln!(out, "### Analytical Estimates (`[I] UNCALIBRATED`)\n");
    let _ = writeln!(
        out,
        "| Candidate | Kind | Load Std (fF) | Mod Depth | Elmore Skew (ps) | Max Detuning (%) | Anal. eta | Anal. PAPR | Anal. E_diss (fJ) |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for c in &b.candidates {
        let a = &c.analytical;
        let _ = writeln!(
            out,
            "| `{}` | {} | {:.2} | {:.4} | {:.2} | {:.3} | {:.4} | {:.2} | {:.2} |",
            md_cell(&c.name),
            c.kind.label(),
            a.phase_load_std_f * 1e15,
            a.modulation_depth,
            a.elmore_skew_ps,
            a.max_detuning_frac * 100.0,
            a.analytical_eta_recovery,
            a.analytical_ripple_papr,
            a.analytical_dissipation_fj,
        );
    }
    out.push('\n');

    let has_spice = b.candidates.iter().any(|c| c.spice.is_some());
    if has_spice {
        let _ = writeln!(out, "### Live Transient Signoff (`{SPICE_PROVENANCE}`)\n");
        let _ = writeln!(
            out,
            "| Candidate | Kind | eta_recovery | PAPR (I_pk/I_avg) | Leaf Skew (ps) | E_diss (fJ/cyc) | dE_stored/E_in | Bridge Loss (fJ) |"
        );
        let _ = writeln!(
            out,
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |"
        );
        for c in &b.candidates {
            if let Some(s) = &c.spice {
                let bridge = match s.hybrid_bridge_loss_fj {
                    Some(v) => format!("{v:.3}"),
                    None => "n/a".to_string(),
                };
                let _ = writeln!(
                    out,
                    "| `{}` | {} | {:.4} | {:.2} | {:.2} | {:.2} | {:.5} | {} |",
                    md_cell(&c.name),
                    c.kind.label(),
                    s.eta_recovery,
                    s.i_ripple_papr,
                    s.skew_ps,
                    s.e_diss_fj,
                    s.stored_energy_drift_ratio,
                    bridge
                );
            }
        }
        out.push('\n');
    } else {
        let _ = writeln!(out, "### Live Transient Signoff (Not Executed)\n");
    }

    let r = &b.ranking;
    let spice_rank = match r.spice_beats_unbalanced {
        Some(true) => "PASS (PhaseBalanced beats Unbalanced)",
        Some(false) => "FAIL",
        None => "n/a",
    };
    let agreement = match r.ranking_agrees {
        Some(true) => "AGREE",
        Some(false) => "DISAGREE",
        None => "n/a",
    };
    let _ = writeln!(
        out,
        "- **Analytical Ranking (`[I] UNCALIBRATED`)**: {}",
        if r.analytical_beats_unbalanced {
            "PASS (PhaseBalanced beats Unbalanced)"
        } else {
            "FAIL"
        }
    );
    if !has_spice {
        let _ = writeln!(out, "- **SPICE Ranking**: not executed");
        let _ = writeln!(out, "- **Ranking Agreement**: n/a\n");
        return;
    }
    let _ = writeln!(
        out,
        "- **SPICE Ranking (`{SPICE_PROVENANCE}`)**: {spice_rank}"
    );
    let _ = writeln!(out, "- **Ranking Agreement**: {agreement}");
    if let (Some(dr), Some(pr), Some(sr), Some(eg)) = (
        r.dissipation_reduction_pct,
        r.papr_reduction_pct,
        r.skew_reduction_pct,
        r.eta_gain_pct_pts,
    ) {
        let _ = writeln!(
            out,
            "- **PhaseBalanced vs Unbalanced Delta (`[S]`)**: E_diss {:+.2}%, PAPR {:+.2}%, Skew {:+.2}%, eta {eg:+.3} pp",
            -dr, -pr, -sr
        );
    }
    out.push('\n');
}

/// Export a [`SuiteSignoffReport`] as deterministic Markdown signoff tables.
pub fn suite_to_markdown(report: &SuiteSignoffReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Post-Layout Resonant Clock Schedule Signoff Report\n"
    );
    let _ = writeln!(out, "| Field | Value |");
    let _ = writeln!(out, "| --- | --- |");
    let _ = writeln!(
        out,
        "| Schema Version | `{}` |",
        md_cell(report.schema_version)
    );
    let _ = writeln!(
        out,
        "| Analytical Provenance | `{}` |",
        md_cell(report.analytical_provenance)
    );
    if let Some(tag) = report.spice_provenance {
        let _ = writeln!(out, "| SPICE Provenance | `{}` |", md_cell(tag));
    } else {
        let _ = writeln!(out, "| SPICE Provenance | not executed |");
    }
    let _ = writeln!(
        out,
        "| Live SPICE Executed | {} |",
        if report.spice_executed { "yes" } else { "no" }
    );
    let _ = writeln!(out, "| Benchmarks | {} |\n", report.benchmarks.len());
    for b in &report.benchmarks {
        write_md_benchmark(&mut out, b);
    }
    out
}
