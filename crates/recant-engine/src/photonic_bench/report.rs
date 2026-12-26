//! Fixed-order RFC 8259 JSON and side-by-side Markdown tables.

use std::fmt::Write;

use recant_sim::optical_yield::{YieldMetrics, YieldPoint};

use crate::hybrid_report::{push_adiabatic_json, push_json_str};

use super::{BenchmarkReport, PROVENANCE};

const METHOD: &str = "One four-mode vector per forward run. Array outputs share a normalization divisor. Optical energy includes steady-state tuning and any extra trimming. Lowest energy per vector wins among the array and meshes with at least 90% yield at fidelity 0.99.";

fn number(v: f64) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else {
        "null".into()
    }
}

fn metrics_json(out: &mut String, m: &YieldMetrics) {
    let f = m.fidelity;
    let _ = write!(
        out,
        concat!(
            "{{\"trim_power_w\":{},\"total_power_w\":{},\"energy_per_op_j\":{},",
            "\"energy_per_vector_j\":{},\"fidelity\":{{\"min\":{},\"p10\":{},",
            "\"p50\":{},\"p90\":{},\"max\":{},\"mean\":{},",
            "\"yield_99\":{},\"yield_95\":{},\"yield_90\":{}}}}}"
        ),
        number(m.trim_power_w),
        number(m.total_power_w),
        number(m.energy_per_op_j),
        number(m.energy_per_vector_j),
        number(f.min),
        number(f.p10),
        number(f.p50),
        number(f.p90),
        number(f.max),
        number(f.mean),
        number(f.yield_99),
        number(f.yield_95),
        number(f.yield_90)
    );
}

fn point_json(out: &mut String, point: &YieldPoint) {
    out.push_str("{\"technology\":");
    push_json_str(out, point.config.tech.key());
    out.push_str(",\"provenance\":");
    push_json_str(out, point.provenance);
    let _ = write!(
        out,
        ",\"mzi_count\":{},\"loss_db\":{},\"latency_s\":{},\"untrimmed\":",
        point.mzi_count,
        number(point.loss_db),
        number(point.latency_s)
    );
    metrics_json(out, &point.untrimmed);
    out.push_str(",\"trimmed\":");
    metrics_json(out, &point.trimmed);
    out.push('}');
}

fn display(value: f64) -> String {
    if value.is_finite() {
        format!("{value:.6}")
    } else {
        "—".into()
    }
}

impl BenchmarkReport {
    /// Compact fixed-schema JSON with round-tripping optical figures. Every
    /// string is escaped and non-finite numbers in edited reports become null.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema_version\":\"1.0.0\",\"provenance\":");
        push_json_str(&mut out, PROVENANCE);
        out.push_str(",\"method\":");
        push_json_str(&mut out, METHOD);
        let c = self.config;
        let _ = write!(
            out,
            concat!(
                ",\"seed\":{},\"samples\":{},\"sigma_phase_rad\":{},\"sigma_kappa\":{},",
                "\"trim_w_per_pi\":{},\"f_sym_hz\":{},\"kernels\":["
            ),
            c.seed,
            c.samples,
            number(c.sigma_phase_rad),
            number(c.sigma_kappa),
            number(c.trim_w_per_pi),
            number(c.f_sym_hz)
        );
        for (i, k) in self.kernels.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str("{\"kernel\":");
            push_json_str(&mut out, k.kernel.key());
            let digital = k.digital_energy_j();
            let _ = write!(
                out,
                ",\"modes\":4,\"depth\":{},\"denominator\":{},\"digital_energy_j\":{},\"adiabatic_2lal\":",
                k.depth,
                number(k.kernel.denominator()),
                number(digital)
            );
            push_adiabatic_json(&mut out, &k.adiabatic);
            out.push_str(",\"points\":[");
            for (j, p) in k.points.iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                let _ = write!(
                    out,
                    "{{\"phase_dac_bits\":{},\"delta_temp_k\":{},\"si\":",
                    p.si.config.phase_dac_bits,
                    number(p.si.config.delta_temp_k)
                );
                point_json(&mut out, &p.si);
                out.push_str(",\"ln\":");
                point_json(&mut out, &p.ln);
                out.push_str(",\"best_untrimmed\":");
                push_json_str(&mut out, p.best_target(digital, false).key());
                out.push_str(",\"best_trimmed\":");
                push_json_str(&mut out, p.best_target(digital, true).key());
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("]}\n");
        out
    }

    /// Per-kernel array, optical cost and fabrication distribution tables.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Reversible photonic kernels\n\n{PROVENANCE}\n\n{METHOD}\n\n");
        let c = self.config;
        let _ = writeln!(
            out,
            "Seed {}, {} dies per point, {} GHz, phase σ {} rad, split σ {}, trim {} mW/π.",
            c.seed,
            c.samples,
            display(c.f_sym_hz / 1e9),
            display(c.sigma_phase_rad),
            display(c.sigma_kappa),
            display(c.trim_w_per_pi * 1e3)
        );
        for k in &self.kernels {
            let digital = k.digital_energy_j();
            let ad = &k.adiabatic;
            let _ = writeln!(
                out,
                "\n## `{}`\n\n{} layers, {} MZIs. Array divisor {}, {} issued operations in {} cycles, {} pJ/op [SIM on I].\n",
                k.kernel.key(),
                k.depth,
                k.points.first().map_or(0, |p| p.si.mzi_count),
                display(k.kernel.denominator()),
                ad.issued_ops,
                ad.cycles,
                display(ad.energy_per_op_j * 1e12)
            );
            out.push_str("| DAC bits | ΔT (K) | Trim | 2LAL pJ/vector | Si pJ/vector | LiNbO3 pJ/vector | 2LAL ns | Si ns | LiNbO3 ns | Lowest eligible energy |\n");
            out.push_str("|---:|---:|:---|---:|---:|---:|---:|---:|---:|:---|\n");
            for p in &k.points {
                for trimmed in [false, true] {
                    let (si, ln) = p.policies(trimmed);
                    let _ = writeln!(
                        out,
                        "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                        p.si.config.phase_dac_bits,
                        display(p.si.config.delta_temp_k),
                        if trimmed { "on" } else { "off" },
                        display(digital * 1e12),
                        display(si.energy_per_vector_j * 1e12),
                        display(ln.energy_per_vector_j * 1e12),
                        display(ad.cycle_latency_s * 1e9),
                        display(p.si.latency_s * 1e9),
                        display(p.ln.latency_s * 1e9),
                        p.best_target(digital, trimmed).label()
                    );
                }
            }
            out.push_str("\n[I] UNCALIBRATED optical fidelity and yield fractions\n\n");
            out.push_str("| DAC bits | ΔT (K) | Modulator | Trim | Trim mW | Total mW | pJ/MZI | Min | P10 | P50 | P90 | Max | Mean | ≥0.99 | ≥0.95 | ≥0.90 |\n");
            out.push_str("|---:|---:|:---|:---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
            for p in &k.points {
                for point in [&p.si, &p.ln] {
                    for (policy, m) in [("off", &point.untrimmed), ("on", &point.trimmed)] {
                        let f = m.fidelity;
                        let _ = write!(
                            out,
                            "| {} | {} | {} | {} |",
                            point.config.phase_dac_bits,
                            display(point.config.delta_temp_k),
                            point.config.tech.label(),
                            policy
                        );
                        for v in [
                            m.trim_power_w * 1e3,
                            m.total_power_w * 1e3,
                            m.energy_per_op_j * 1e12,
                            f.min,
                            f.p10,
                            f.p50,
                            f.p90,
                            f.max,
                            f.mean,
                            f.yield_99,
                            f.yield_95,
                            f.yield_90,
                        ] {
                            let _ = write!(out, " {} |", display(v));
                        }
                        out.push('\n');
                    }
                }
            }
        }
        out
    }
}
