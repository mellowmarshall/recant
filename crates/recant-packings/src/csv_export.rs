//! CSV tabular export matching `scripts/packings/__main__.py` plus width-scaled MAC fields.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::report::{PackingsReport, validate_finite};

fn py_bool(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

fn opt_usize(v: Option<usize>) -> String {
    v.map_or_else(String::new, |x| x.to_string())
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

const CSV_HEADER: &[&str] = &[
    "n",
    "input_bits",
    "scheme",
    "entries_checked",
    "max_rational_residual",
    "rank",
    "adds",
    "signed_numerator_bits",
    "max_denominator",
    "max_abs_w",
    "frobenius_product_squared",
    "frobenius_product",
    "unit_box_amplification_bound",
    "pareto_exact",
    "pareto_with_noise",
    "first_win_bits_vs_schoolbook_total_cnot",
    "first_win_bits_vs_schoolbook_total_toffoli",
    "first_win_bits_vs_schoolbook_total_gates",
    "first_win_bits_vs_schoolbook_both_gate_types",
    "first_win_bits_vs_Strassen_total_cnot",
    "first_win_bits_vs_Strassen_total_toffoli",
    "first_win_bits_vs_Strassen_total_gates",
    "first_win_bits_vs_Strassen_both_gate_types",
    "left_bits",
    "right_bits",
    "accumulator_bits",
    "adder_cnot",
    "adder_toffoli",
    "copy_cnot",
    "multiplier_cnot",
    "multiplier_toffoli",
    "total_cnot",
    "total_toffoli",
    "ancilla_bits",
    "workspace_bits",
    "forward_bit_adds",
    "total_gates",
    "adder_cnot_fJ",
    "multiplier_cnot_fJ",
    "cnot_fJ",
    "equal_gate_fJ",
    "operand_area_ratio",
    "width_scaled_mac_equivalent",
    "flat_mac_word_add_pj",
    "word_add_width_scaled_pj",
    "bit_add_break_even_vs_schoolbook",
    "bit_add_delta_vs_schoolbook_at_10",
    "bit_add_delta_vs_schoolbook_at_30",
    "bit_add_break_even_vs_Strassen",
    "bit_add_delta_vs_Strassen_at_10",
    "bit_add_delta_vs_Strassen_at_30",
    "pareto_gates",
    "observed_peak_abs",
    "fraction_guard_bits",
    "guarded_mismatches",
    "narrow_mismatches",
    "entries",
    "guarded_snr_db",
    "narrow_snr_db",
    "narrow_enob_loss",
    "mzi_0.001_snr_db",
    "mzi_0.001_min_snr_db",
    "mzi_0.001_loss_db",
    "mzi_0.001_enob_loss",
    "mzi_0.001_max_paired_loss_db",
    "mzi_0.001_max_paired_enob_loss",
    "mzi_0.01_snr_db",
    "mzi_0.01_min_snr_db",
    "mzi_0.01_loss_db",
    "mzi_0.01_enob_loss",
    "mzi_0.01_max_paired_loss_db",
    "mzi_0.01_max_paired_enob_loss",
];

/// Write one CSV row per `(tile_size, scheme, input_bits)` after strict finite-float validation.
pub fn write_csv(path: &Path, report: &PackingsReport) -> Result<(), String> {
    validate_finite(report)?;
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = BufWriter::new(file);
    writeln!(out, "{}", CSV_HEADER.join(",")).map_err(|e| e.to_string())?;

    for (&n, rows) in &report.tiles {
        for row in rows {
            let tm = &row.tile_metrics;
            let fw = &row.first_win_bits;
            for (&bits, cost) in &row.energy {
                let g = cost.gates;
                let ws = cost.workspace;
                let fx = row.fixed.get(&bits);
                let m001 = row
                    .mzi
                    .iter()
                    .find(|m| m.input_bits == bits && (m.sigma - 1e-3).abs() < 1e-12);
                let m01 = row
                    .mzi
                    .iter()
                    .find(|m| m.input_bits == bits && (m.sigma - 1e-2).abs() < 1e-12);
                let fields: Vec<String> = vec![
                    n.to_string(),
                    bits.to_string(),
                    csv_escape(&row.scheme),
                    row.entries_checked.to_string(),
                    row.max_rational_residual.clone(),
                    tm.rank.to_string(),
                    tm.adds.to_string(),
                    tm.signed_numerator_bits.to_string(),
                    tm.max_denominator.to_string(),
                    tm.max_abs_w.clone(),
                    tm.frobenius_product_squared.clone(),
                    tm.frobenius_product.to_string(),
                    tm.unit_box_amplification_bound.clone(),
                    py_bool(row.pareto_exact).to_string(),
                    py_bool(row.pareto_with_noise).to_string(),
                    opt_usize(fw.schoolbook_total_cnot),
                    opt_usize(fw.schoolbook_total_toffoli),
                    opt_usize(fw.schoolbook_total_gates),
                    opt_usize(fw.schoolbook_both_gate_types),
                    opt_usize(fw.strassen_total_cnot),
                    opt_usize(fw.strassen_total_toffoli),
                    opt_usize(fw.strassen_total_gates),
                    opt_usize(fw.strassen_both_gate_types),
                    cost.left_bits.to_string(),
                    cost.right_bits.to_string(),
                    cost.accumulator_bits.to_string(),
                    g.adder_cnot.to_string(),
                    g.adder_toffoli.to_string(),
                    g.copy_cnot.to_string(),
                    g.multiplier_cnot.to_string(),
                    g.multiplier_toffoli.to_string(),
                    g.total_cnot.to_string(),
                    g.total_toffoli.to_string(),
                    ws.ancilla_bits.to_string(),
                    ws.workspace_bits.to_string(),
                    cost.forward_bit_adds.to_string(),
                    cost.total_gates.to_string(),
                    cost.adder_cnot_fj.to_string(),
                    cost.multiplier_cnot_fj.to_string(),
                    cost.cnot_fj.to_string(),
                    cost.equal_gate_fj.to_string(),
                    cost.operand_area_ratio.to_string(),
                    cost.width_scaled_mac_equivalent.to_string(),
                    cost.flat_mac_word_add_pj.to_string(),
                    cost.word_add_width_scaled_pj.to_string(),
                    cost.bit_add_break_even_vs_schoolbook.clone(),
                    cost.bit_add_delta_vs_schoolbook_at_10.to_string(),
                    cost.bit_add_delta_vs_schoolbook_at_30.to_string(),
                    cost.bit_add_break_even_vs_strassen.clone(),
                    cost.bit_add_delta_vs_strassen_at_10.to_string(),
                    cost.bit_add_delta_vs_strassen_at_30.to_string(),
                    py_bool(cost.pareto_gates).to_string(),
                    fx.map_or_else(String::new, |f| f.observed_peak_abs.to_string()),
                    fx.map_or_else(String::new, |f| f.fraction_guard_bits.to_string()),
                    fx.map_or_else(String::new, |f| f.guarded_mismatches.to_string()),
                    fx.map_or_else(String::new, |f| f.narrow_mismatches.to_string()),
                    fx.map_or_else(String::new, |f| f.entries.to_string()),
                    fx.map_or_else(String::new, |f| f.guarded_snr_db.to_string()),
                    fx.map_or_else(String::new, |f| f.narrow_snr_db.to_string()),
                    fx.map_or_else(String::new, |f| f.narrow_enob_loss.to_string()),
                    m001.map_or_else(String::new, |m| m.snr_db.to_string()),
                    m001.map_or_else(String::new, |m| m.min_snr_db.to_string()),
                    m001.map_or_else(String::new, |m| m.loss_db.to_string()),
                    m001.map_or_else(String::new, |m| m.enob_loss.to_string()),
                    m001.map_or_else(String::new, |m| m.max_paired_loss_db.to_string()),
                    m001.map_or_else(String::new, |m| m.max_paired_enob_loss.to_string()),
                    m01.map_or_else(String::new, |m| m.snr_db.to_string()),
                    m01.map_or_else(String::new, |m| m.min_snr_db.to_string()),
                    m01.map_or_else(String::new, |m| m.loss_db.to_string()),
                    m01.map_or_else(String::new, |m| m.enob_loss.to_string()),
                    m01.map_or_else(String::new, |m| m.max_paired_loss_db.to_string()),
                    m01.map_or_else(String::new, |m| m.max_paired_enob_loss.to_string()),
                ];
                writeln!(out, "{}", fields.join(",")).map_err(|e| e.to_string())?;
            }
        }
    }
    out.flush().map_err(|e| e.to_string())
}
