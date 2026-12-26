//! Deterministic JSON and Markdown hybrid co-design report builder for `recant-engine`.

use std::fmt::Write;

use recant_energy::pareto::{ParetoObjective, ParetoPoint, pareto_frontier};

use crate::optical_map::{
    AdiabaticTileMapping, HybridKernelMapping, PhotonicMeshMapping, map_all_report_cases,
};

/// Schema version for [`render_hybrid_json`].
pub const HYBRID_REPORT_SCHEMA: &str = "1.0.0";

/// End-to-end hybrid adiabatic + photonic + CMOS co-design report over engine kernels.
#[derive(Debug, Clone, PartialEq)]
pub struct HybridCodesignReport {
    /// Output schema version string.
    pub schema_version: &'static str,
    /// Photonic optical symbol rate evaluated, hertz.
    pub symbol_rate_hz: f64,
    /// Stage-2 adiabatic pick provenance label.
    pub stage2_pick_label: String,
    /// Explicit calibration and model-boundary disclaimer.
    pub provenance_banner: String,
    /// Per-kernel hybrid mappings in report order.
    pub kernels: Vec<HybridKernelMapping>,
    /// Exact 2D Pareto frontier (`energy_per_op_j`, `latency_s`) across all mapped kernel-arch points.
    pub frontier_2d: Vec<ParetoPoint>,
    /// Exact 3D Pareto frontier (`energy_per_op_j`, `latency_s`, `fidelity`) across all mapped points.
    pub frontier_3d_fidelity: Vec<ParetoPoint>,
}

/// Build the full hybrid co-design report across all engine benchmark kernels.
pub fn build_hybrid_report(f_sym_hz: f64) -> Result<HybridCodesignReport, String> {
    let kernels = map_all_report_cases(f_sym_hz)?;
    let stage2_pick_label = kernels
        .first()
        .map(|k| k.adiabatic_2lal.provenance_label.clone())
        .unwrap_or_else(|| "UNCALIBRATED".into());
    let pooled: Vec<ParetoPoint> = kernels.iter().flat_map(|k| k.to_pareto_points()).collect();
    let frontier_2d =
        pareto_frontier(&pooled, ParetoObjective::EnergyLatency2D).map_err(|e| e.to_string())?;
    let frontier_3d_fidelity = pareto_frontier(&pooled, ParetoObjective::EnergyLatencyFidelity3D)
        .map_err(|e| e.to_string())?;
    Ok(HybridCodesignReport {
        schema_version: HYBRID_REPORT_SCHEMA,
        symbol_rate_hz: f_sym_hz,
        stage2_pick_label,
        provenance_banner: "Hybrid co-design report: 2LAL tile figures use stage2-10MHz [SIM on I] ledgers with [I] PE unit assumptions; Baseline A CMOS rows are [S] gate-level post-route simulation; ALL photonic Clements MZI mappings are UNCALIBRATED analytical [I] budgets (no measured silicon claims).".into(),
        kernels,
        frontier_2d,
        frontier_3d_fidelity,
    })
}

pub(crate) fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_f64(out: &mut String, v: f64) {
    if v.is_finite() {
        let _ = write!(out, "{v:.6e}");
    } else {
        out.push_str("null");
    }
}

fn push_json_f64_fixed(out: &mut String, v: f64, prec: usize) {
    if v.is_finite() {
        let _ = write!(out, "{v:.prec$}");
    } else {
        out.push_str("null");
    }
}

pub(crate) fn push_adiabatic_json(out: &mut String, ad: &AdiabaticTileMapping) {
    let _ = write!(
        out,
        "{{\"tile_count\":{},\"mesh_wirelength_hops\":{},\"max_channel_congestion\":{},\"issued_ops\":{},\"issued_stage_equivalents\":{},\"cycles\":{},\"clock_hz\":",
        ad.tile_count,
        ad.mesh_wirelength_hops,
        ad.max_channel_congestion,
        ad.issued_ops,
        ad.issued_stage_equivalents,
        ad.cycles,
    );
    push_json_f64(out, ad.clock_hz);
    out.push_str(",\"tank_recovery_eta\":");
    push_json_f64_fixed(out, ad.tank_recovery_eta, 6);
    out.push_str(",\"clocked_energy_j_lo\":");
    push_json_f64(out, ad.clocked_energy_j_lo);
    out.push_str(",\"clocked_energy_j_hi\":");
    push_json_f64(out, ad.clocked_energy_j_hi);
    out.push_str(",\"gated_energy_j_lo\":");
    push_json_f64(out, ad.gated_energy_j_lo);
    out.push_str(",\"gated_energy_j_hi\":");
    push_json_f64(out, ad.gated_energy_j_hi);
    out.push_str(",\"energy_per_op_j\":");
    push_json_f64(out, ad.energy_per_op_j);
    out.push_str(",\"cycle_latency_s\":");
    push_json_f64(out, ad.cycle_latency_s);
    out.push_str(",\"area_proxy_mm2\":");
    push_json_f64(out, ad.area_proxy_mm2);
    let _ = write!(
        out,
        ",\"calibrated\":{},\"provenance_label\":",
        ad.calibrated
    );
    push_json_str(out, &ad.provenance_label);
    out.push('}');
}

fn push_photonic_json(out: &mut String, pm: &PhotonicMeshMapping) {
    let _ = write!(
        out,
        "{{\"mode_count\":{},\"mzi_count\":{},\"optical_depth\":{},\"modulator_tech\":",
        pm.mode_count, pm.mzi_count, pm.optical_depth
    );
    push_json_str(out, pm.modulator_tech.key());
    out.push_str(",\"insertion_loss_db\":");
    push_json_f64_fixed(out, pm.insertion_loss_db, 6);
    out.push_str(",\"laser_wallplug_w\":");
    push_json_f64(out, pm.laser_wallplug_w);
    out.push_str(",\"heater_tuning_w\":");
    push_json_f64(out, pm.heater_tuning_w);
    out.push_str(",\"total_power_w\":");
    push_json_f64(out, pm.total_power_w);
    out.push_str(",\"energy_per_op_j\":");
    push_json_f64(out, pm.energy_per_op_j);
    out.push_str(",\"latency_s\":");
    push_json_f64(out, pm.latency_s);
    let _ = write!(
        out,
        ",\"kernel_passes\":{},\"kernel_latency_s\":",
        pm.kernel_passes
    );
    push_json_f64(out, pm.kernel_latency_s);
    out.push_str(",\"unitary_fidelity\":");
    push_json_f64_fixed(out, pm.unitary_fidelity, 6);
    out.push_str(",\"snr_db\":");
    push_json_f64_fixed(out, pm.snr_db, 4);
    out.push_str(",\"throughput_ops_per_s\":");
    push_json_f64(out, pm.throughput_ops_per_s);
    out.push_str(",\"area_proxy_mm2\":");
    push_json_f64(out, pm.area_proxy_mm2);
    let _ = write!(
        out,
        ",\"linear_reversible_fit\":{},\"provenance_tag\":",
        pm.linear_reversible_fit
    );
    push_json_str(out, pm.provenance_tag);
    out.push('}');
}

fn push_frontier_ids_json(out: &mut String, pts: &[ParetoPoint]) {
    out.push('[');
    for (idx, pt) in pts.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_json_str(out, &pt.id);
        out.push_str(",\"architecture\":");
        push_json_str(out, pt.architecture.key());
        out.push_str(",\"energy_per_op_j\":");
        push_json_f64(out, pt.energy_per_op_j);
        out.push_str(",\"latency_s\":");
        push_json_f64(out, pt.latency_s);
        out.push_str(",\"fidelity\":");
        push_json_f64_fixed(out, pt.fidelity, 6);
        out.push_str(",\"provenance_tag\":");
        push_json_str(out, pt.provenance_tag);
        out.push('}');
    }
    out.push(']');
}

/// Render [`HybridCodesignReport`] as deterministic compact JSON.
pub fn render_hybrid_json(report: &HybridCodesignReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"symbol_rate_hz\":");
    push_json_f64(&mut out, report.symbol_rate_hz);
    out.push_str(",\"stage2_pick_label\":");
    push_json_str(&mut out, &report.stage2_pick_label);
    out.push_str(",\"provenance_banner\":");
    push_json_str(&mut out, &report.provenance_banner);
    out.push_str(",\"kernels\":[");
    for (idx, k) in report.kernels.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        out.push_str("{\"kernel_key\":");
        push_json_str(&mut out, &k.kernel_key);
        out.push_str(",\"kernel_name\":");
        push_json_str(&mut out, &k.kernel_name);
        out.push_str(",\"adiabatic_2lal\":");
        push_adiabatic_json(&mut out, &k.adiabatic_2lal);
        out.push_str(",\"photonic_si\":");
        push_photonic_json(&mut out, &k.photonic_si);
        out.push_str(",\"photonic_ln\":");
        push_photonic_json(&mut out, &k.photonic_ln);
        out.push_str(",\"cmos_reference\":");
        match &k.cmos_reference {
            Some(c) => {
                out.push_str("{\"workload\":");
                push_json_str(&mut out, &c.workload);
                out.push_str(",\"energy_j\":");
                push_json_f64(&mut out, c.energy_j);
                out.push_str(",\"latency_s\":");
                push_json_f64(&mut out, c.latency_s);
                out.push_str(",\"energy_per_op_j\":");
                push_json_f64(&mut out, c.energy_per_op_j);
                out.push_str(",\"provenance_tag\":");
                push_json_str(&mut out, c.provenance_tag);
                out.push('}');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"recommended_target\":");
        push_json_str(&mut out, k.recommended_target.key());
        out.push_str(",\"recommendation_reason\":");
        push_json_str(&mut out, &k.recommendation_reason);
        out.push('}');
    }
    out.push_str("],\"frontier_2d\":");
    push_frontier_ids_json(&mut out, &report.frontier_2d);
    out.push_str(",\"frontier_3d_fidelity\":");
    push_frontier_ids_json(&mut out, &report.frontier_3d_fidelity);
    out.push_str("}\n");
    out
}

/// Render [`HybridCodesignReport`] as deterministic Markdown.
pub fn render_hybrid_markdown(report: &HybridCodesignReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Hybrid Adiabatic & Photonic Co-Design Report\n");
    let _ = writeln!(out, "- **Schema**: `{}`", report.schema_version);
    let _ = writeln!(
        out,
        "- **Photonic Symbol Rate**: `{:.2} GHz` `[I]`",
        report.symbol_rate_hz / 1.0e9
    );
    let _ = writeln!(out, "- **Stage-2 Pick**: `{}`", report.stage2_pick_label);
    let _ = writeln!(out, "- **Provenance**: {}\n", report.provenance_banner);

    let _ = writeln!(out, "## Adiabatic 2LAL Tile-Array Mapping `[SIM on I]`\n");
    let _ = writeln!(
        out,
        "| Kernel | Tiles | Mesh Hops | Cycles | Tank `eta` | Clocked (nJ) | Energy/op (pJ) | Latency (us) |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for k in &report.kernels {
        let ad = &k.adiabatic_2lal;
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {:.4} | {:.3}..{:.3} | {:.4} | {:.2} |",
            k.kernel_key,
            ad.tile_count,
            ad.mesh_wirelength_hops,
            ad.cycles,
            ad.tank_recovery_eta,
            ad.clocked_energy_j_lo * 1.0e9,
            ad.clocked_energy_j_hi * 1.0e9,
            ad.energy_per_op_j * 1.0e12,
            ad.cycle_latency_s * 1.0e6,
        );
    }

    let _ = writeln!(
        out,
        "\n## Photonic Clements MZI Mesh Mapping `[I]` (UNCALIBRATED)\n"
    );
    let _ = writeln!(
        out,
        "| Kernel | Modes `N` | MZIs | Passes | Linear Fit | Si Loss (dB) | Si E/op (pJ) | LN Loss (dB) | LN E/op (pJ) | LN Kernel Latency (ns) | LN Fidelity | Recommended Target |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |"
    );
    for k in &report.kernels {
        let si = &k.photonic_si;
        let ln = &k.photonic_ln;
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} | {:.2} | {:.4} | {:.2} | {:.4} | {:.4} | {:.5} | {} |",
            k.kernel_key,
            ln.mode_count,
            ln.mzi_count,
            ln.kernel_passes,
            if ln.linear_reversible_fit {
                "yes"
            } else {
                "no"
            },
            si.insertion_loss_db,
            si.energy_per_op_j * 1.0e12,
            ln.insertion_loss_db,
            ln.energy_per_op_j * 1.0e12,
            ln.kernel_latency_s * 1.0e9,
            ln.unitary_fidelity,
            k.recommended_target.label(),
        );
    }

    let _ = writeln!(
        out,
        "\n## Pooled 2D Pareto Frontier (Energy/op, Full-Kernel Latency)\n"
    );
    let _ = writeln!(
        out,
        "| Point ID | Architecture | Tag | Energy/op (pJ) | Kernel Latency (ns) | Fidelity |"
    );
    let _ = writeln!(out, "| --- | --- | --- | ---: | ---: | ---: |");
    for pt in &report.frontier_2d {
        let _ = writeln!(
            out,
            "| `{}` | {} | `{}` | {:.4} | {:.4} | {:.5} |",
            pt.id,
            pt.architecture.label(),
            pt.provenance_tag,
            pt.energy_per_op_j * 1.0e12,
            pt.latency_s * 1.0e9,
            pt.fidelity,
        );
    }
    out
}
