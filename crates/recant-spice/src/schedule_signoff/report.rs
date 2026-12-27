//! Canonical RFC 8259 JSON exporter for schedule signoff suites separating
//! `[I] UNCALIBRATED` analytical estimates from `[S] SPICE-SIMULATED (ngspice 45.2)`.

use std::fmt::Write as _;

use crate::audit_report::{escape_json_str, format_json_f64};

use super::analytical::AnalyticalMetrics;
use super::parse::SpiceMetrics;
use super::runner::{CandidateSignoff, RankingAgreement, SuiteSignoffReport};

fn json_opt_f64(val: Option<f64>) -> String {
    match val {
        Some(v) => format_json_f64(v),
        None => "null".to_string(),
    }
}

fn json_opt_bool(val: Option<bool>) -> &'static str {
    match val {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    }
}

fn json_f64_array(values: &[f64]) -> String {
    let mut out = String::from("[");
    for (idx, &v) in values.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push_str(&format_json_f64(v));
    }
    out.push(']');
    out
}

fn write_json_analytical(out: &mut String, m: &AnalyticalMetrics) {
    let _ = writeln!(out, "          \"analytical\": {{");
    let _ = writeln!(
        out,
        "            \"provenance\": {},",
        escape_json_str(m.provenance)
    );
    let _ = writeln!(
        out,
        "            \"mean_phase_cap_f\": {},",
        format_json_f64(m.mean_phase_cap_f)
    );
    let _ = writeln!(
        out,
        "            \"min_phase_cap_f\": {},",
        format_json_f64(m.min_phase_cap_f)
    );
    let _ = writeln!(
        out,
        "            \"max_phase_cap_f\": {},",
        format_json_f64(m.max_phase_cap_f)
    );
    let _ = writeln!(
        out,
        "            \"phase_load_variance_f2\": {},",
        format_json_f64(m.phase_load_variance_f2)
    );
    let _ = writeln!(
        out,
        "            \"phase_load_std_f\": {},",
        format_json_f64(m.phase_load_std_f)
    );
    let _ = writeln!(
        out,
        "            \"modulation_depth\": {},",
        format_json_f64(m.modulation_depth)
    );
    let _ = writeln!(
        out,
        "            \"peak_to_mean_load\": {},",
        format_json_f64(m.peak_to_mean_load)
    );
    let _ = writeln!(
        out,
        "            \"elmore_delays_ps\": {},",
        json_f64_array(&m.elmore_delays_ps)
    );
    let _ = writeln!(
        out,
        "            \"elmore_skew_ps\": {},",
        format_json_f64(m.elmore_skew_ps)
    );
    let _ = writeln!(
        out,
        "            \"max_detuning_frac\": {},",
        format_json_f64(m.max_detuning_frac)
    );
    let _ = writeln!(
        out,
        "            \"eta_recovery\": {},",
        format_json_f64(m.analytical_eta_recovery)
    );
    let _ = writeln!(
        out,
        "            \"e_diss_fj\": {},",
        format_json_f64(m.analytical_dissipation_fj)
    );
    let _ = writeln!(
        out,
        "            \"i_ripple_papr\": {}",
        format_json_f64(m.analytical_ripple_papr)
    );
    let _ = writeln!(out, "          }},");
}

fn write_json_spice(out: &mut String, spice: Option<&SpiceMetrics>) {
    let Some(s) = spice else {
        let _ = writeln!(out, "          \"spice\": null,");
        return;
    };
    let _ = writeln!(out, "          \"spice\": {{");
    let _ = writeln!(
        out,
        "            \"provenance\": {},",
        escape_json_str(s.provenance)
    );
    let _ = writeln!(
        out,
        "            \"eta_recovery\": {},",
        format_json_f64(s.eta_recovery)
    );
    let _ = writeln!(
        out,
        "            \"i_sup_avg_ua\": {},",
        format_json_f64(s.i_sup_avg_ua)
    );
    let _ = writeln!(
        out,
        "            \"i_sup_peak_ua\": {},",
        format_json_f64(s.i_sup_peak_ua)
    );
    let _ = writeln!(
        out,
        "            \"i_sup_rms_ua\": {},",
        format_json_f64(s.i_sup_rms_ua)
    );
    let _ = writeln!(
        out,
        "            \"i_ripple_papr\": {},",
        format_json_f64(s.i_ripple_papr)
    );
    let _ = writeln!(
        out,
        "            \"skew_ps\": {},",
        format_json_f64(s.skew_ps)
    );
    let _ = writeln!(
        out,
        "            \"e_diss_fj\": {},",
        format_json_f64(s.e_diss_fj)
    );
    let _ = writeln!(
        out,
        "            \"e_cmos_ref_fj\": {},",
        format_json_f64(s.e_cmos_ref_fj)
    );
    let _ = writeln!(
        out,
        "            \"stored_energy_start_fj\": {},",
        format_json_f64(s.stored_energy_start_fj)
    );
    let _ = writeln!(
        out,
        "            \"stored_energy_end_fj\": {},",
        format_json_f64(s.stored_energy_end_fj)
    );
    let _ = writeln!(
        out,
        "            \"stored_energy_drift_ratio\": {},",
        format_json_f64(s.stored_energy_drift_ratio)
    );
    let _ = writeln!(
        out,
        "            \"cycle_supply_energy_fj\": {},",
        json_f64_array(&s.cycle_supply_energy_fj)
    );
    let _ = writeln!(
        out,
        "            \"min_rail_swing_v\": {},",
        format_json_f64(s.min_rail_swing_v)
    );
    let _ = writeln!(
        out,
        "            \"max_rail_swing_v\": {},",
        format_json_f64(s.max_rail_swing_v)
    );
    let _ = writeln!(
        out,
        "            \"hybrid_bridge_loss_fj\": {}",
        json_opt_f64(s.hybrid_bridge_loss_fj)
    );
    let _ = writeln!(out, "          }},");
}

fn write_json_candidate(out: &mut String, cand: &CandidateSignoff, trailing_comma: bool) {
    let d = &cand.deck_summary;
    let _ = writeln!(out, "        {{");
    let _ = writeln!(out, "          \"name\": {},", escape_json_str(&cand.name));
    let _ = writeln!(
        out,
        "          \"kind\": {},",
        escape_json_str(cand.kind.as_str())
    );
    write_json_analytical(out, &cand.analytical);
    write_json_spice(out, cand.spice.as_ref());
    let _ = writeln!(out, "          \"deck_summary\": {{");
    let _ = writeln!(out, "            \"subckt_count\": {},", d.subckt_count);
    let _ = writeln!(out, "            \"instance_count\": {},", d.instance_count);
    let _ = writeln!(out, "            \"resistor_count\": {},", d.resistor_count);
    let _ = writeln!(
        out,
        "            \"capacitor_count\": {},",
        d.capacitor_count
    );
    let _ = writeln!(out, "            \"inductor_count\": {},", d.inductor_count);
    let _ = writeln!(out, "            \"switch_count\": {},", d.switch_count);
    let _ = writeln!(out, "            \"meas_count\": {}", d.meas_count);
    let _ = writeln!(out, "          }}");
    let comma = if trailing_comma { "," } else { "" };
    let _ = writeln!(out, "        }}{comma}");
}

fn write_json_ranking(out: &mut String, r: &RankingAgreement) {
    let _ = writeln!(out, "      \"ranking\": {{");
    let _ = writeln!(
        out,
        "        \"analytical_beats_unbalanced\": {},",
        r.analytical_beats_unbalanced
    );
    let _ = writeln!(
        out,
        "        \"spice_beats_unbalanced\": {},",
        json_opt_bool(r.spice_beats_unbalanced)
    );
    let _ = writeln!(
        out,
        "        \"ranking_agrees\": {},",
        json_opt_bool(r.ranking_agrees)
    );
    let _ = writeln!(
        out,
        "        \"dissipation_reduction_pct\": {},",
        json_opt_f64(r.dissipation_reduction_pct)
    );
    let _ = writeln!(
        out,
        "        \"papr_reduction_pct\": {},",
        json_opt_f64(r.papr_reduction_pct)
    );
    let _ = writeln!(
        out,
        "        \"skew_reduction_pct\": {},",
        json_opt_f64(r.skew_reduction_pct)
    );
    let _ = writeln!(
        out,
        "        \"eta_gain_pct_pts\": {}",
        json_opt_f64(r.eta_gain_pct_pts)
    );
    let _ = writeln!(out, "      }}");
}

/// Export a [`SuiteSignoffReport`] as canonical RFC 8259 JSON.
pub fn suite_to_json(report: &SuiteSignoffReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(
        out,
        "  \"schema_version\": {},",
        escape_json_str(report.schema_version)
    );
    let _ = writeln!(
        out,
        "  \"analytical_provenance\": {},",
        escape_json_str(report.analytical_provenance)
    );
    let _ = writeln!(
        out,
        "  \"spice_provenance\": {},",
        report
            .spice_provenance
            .map_or_else(|| "null".into(), escape_json_str)
    );
    let _ = writeln!(out, "  \"spice_executed\": {},", report.spice_executed);
    if report.benchmarks.is_empty() {
        let _ = writeln!(out, "  \"benchmarks\": []");
    } else {
        let _ = writeln!(out, "  \"benchmarks\": [");
        for (bi, b) in report.benchmarks.iter().enumerate() {
            let b_comma = if bi + 1 < report.benchmarks.len() {
                ","
            } else {
                ""
            };
            let _ = writeln!(out, "    {{");
            let _ = writeln!(
                out,
                "      \"benchmark_id\": {},",
                escape_json_str(&b.benchmark_id)
            );
            let _ = writeln!(out, "      \"kernel\": {},", escape_json_str(&b.kernel));
            let _ = writeln!(out, "      \"edition\": {},", escape_json_str(&b.edition));
            let _ = writeln!(
                out,
                "      \"family\": {},",
                escape_json_str(b.family.as_str())
            );
            let sec = match b.secondary_family {
                Some(f) => escape_json_str(f.as_str()),
                None => "null".to_string(),
            };
            let _ = writeln!(out, "      \"secondary_family\": {sec},");
            let _ = writeln!(out, "      \"candidates\": [");
            for (ci, c) in b.candidates.iter().enumerate() {
                write_json_candidate(&mut out, c, ci + 1 < b.candidates.len());
            }
            let _ = writeln!(out, "      ],");
            write_json_ranking(&mut out, &b.ranking);
            let _ = writeln!(out, "    }}{b_comma}");
        }
        let _ = writeln!(out, "  ]");
    }
    let _ = writeln!(out, "}}");
    out
}
