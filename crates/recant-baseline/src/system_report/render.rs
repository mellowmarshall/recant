use std::fmt::Write;

use super::{CornerReport, Decision, Sample, SystemReport, WorkloadReport};
use crate::system_envelope::{
    FrequencyEnvelope, SystemConfig, SystemPoint, TrafficLimit, json_number as number,
    json_string as quoted, markdown_cell,
};

const PROVENANCE: &str = "Only the measured Baseline A gate-level inputs are calibrated. RV32I uses a fixed PicoRV32 RV32IM workload proxy. All system results are [I] UNCALIBRATED, including S2LAL parking, RTWO/SerDes and Clements MZI/Kerr WDM.";
const ASSUMPTIONS: &str = "TT 0.70 V. One cycle per counted R-MIR step. Neural schedules count serial MACs and exclude normalization, pooling and control. One idle-context stop/restart per nonzero duty interval. Optical work gates its electronic share at unchanged latency. Flight stalls extend electrical island cycles.";

fn array<T>(values: &[T], emit: impl Fn(&T) -> String) -> String {
    format!(
        "[{}]",
        values.iter().map(emit).collect::<Vec<_>>().join(",")
    )
}

fn config(c: SystemConfig) -> String {
    let mut s = format!(
        "{{\"batch_ops\":{},\"batch_cycles\":{},\"idle_bits\":{},\"islands\":{}",
        c.batch_ops, c.batch_cycles, c.idle_bits, c.islands
    );
    for (key, value) in [
        ("batch_steps", c.batch_steps),
        ("tank_q", c.tank_q),
        ("park_duty_cycle", c.park_duty_cycle),
        ("hold_j_per_bit_cycle", c.hold_j_per_bit_cycle),
        ("parked_w_per_bit", c.parked_w_per_bit),
        ("wake_park_j_per_bit", c.wake_park_j_per_bit),
        ("rtwo_tap_j_per_cycle", c.rtwo_tap_j_per_cycle),
        ("flight_stall_fraction", c.flight_stall_fraction),
        ("link_bits_per_op", c.link_bits_per_op),
        ("serdes_pj_per_bit", c.serdes_pj_per_bit),
        ("alpha", c.alpha),
        ("mzi_launch_j_per_op", c.mzi_launch_j_per_op),
        ("wdm_launch_pj_per_bit", c.wdm_launch_pj_per_bit),
        ("eoe_pj_per_bit", c.eoe_pj_per_bit),
        ("eta_wpe", c.eta_wpe),
        ("e_cmos_j_per_op", c.e_cmos_j_per_op),
        ("f_cmos_hz", c.f_cmos_hz),
        ("cmos_cycles_per_op", c.cmos_cycles_per_op),
    ] {
        write!(s, ",\"{key}\":{}", number(value)).unwrap();
    }
    s.push('}');
    s
}

fn decision(d: &Decision) -> String {
    format!(
        concat!(
            "{{\"link_bits_per_op\":{},\"eta_wpe\":{},\"min_energy_per_op\":{},",
            "\"min_edp_per_op\":{},\"curves\":{}}}"
        ),
        number(d.link_bits_per_op),
        number(d.eta_wpe),
        d.min_energy_per_op.to_json(),
        d.min_edp_per_op.to_json(),
        array(&d.curves, FrequencyEnvelope::to_json)
    )
}

fn sample(s: &Sample) -> String {
    format!(
        "{{\"thresholds\":{},\"points\":{}}}",
        s.thresholds.to_json(),
        array(&s.points, SystemPoint::to_json)
    )
}

fn corner(row: &CornerReport) -> String {
    format!(
        "{{\"temperature_c\":{},\"nominal\":{},\"samples\":{},\"sensitivity\":{}}}",
        row.corner.celsius(),
        decision(&row.nominal),
        array(&row.samples, sample),
        array(&row.sensitivity, decision)
    )
}

fn workload(w: &WorkloadReport) -> String {
    let p = &w.profile;
    let a = &p.anchor;
    format!(
        concat!(
            "{{\"name\":{},\"basis\":{},\"anchor\":{{\"kernel\":{},",
            "\"calibrated\":true,\"provenance_tag\":\"[S] CALIBRATED\",\"cycles\":{},",
            "\"retired\":{},\"energy_j\":{},\"clock_hz\":{},\"logical_ops\":{}}},",
            "\"config\":{},\"corners\":{}}}"
        ),
        quoted(&p.name),
        quoted(&p.basis),
        quoted(a.kernel),
        a.cycles,
        a.retired,
        number(a.energy_j),
        number(a.clock_hz),
        a.logical_ops,
        config(p.config),
        array(&w.corners, corner)
    )
}

fn traffic(x: TrafficLimit) -> String {
    match x {
        TrafficLimit::Never => "none".into(),
        TrafficLimit::Unbounded => "unbounded".into(),
        TrafficLimit::At(n) => format!("{n:.3}"),
    }
}

fn fraction(x: Option<f64>) -> String {
    x.map_or_else(|| "none".into(), |n| format!("{:.4}%", n * 100.0))
}

fn window(curve: &FrequencyEnvelope) -> String {
    if curve.windows.is_empty() {
        return "none".into();
    }
    curve
        .windows
        .iter()
        .map(|w| format!("[{:.6e}, {:.6e}]", w.f_min_hz, w.f_max_hz))
        .collect::<Vec<_>>()
        .join(" or ")
}

impl SystemReport {
    /// Deterministic RFC 8259 JSON with all assumptions, samples, optima and ledgers.
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\"schema_version\":\"1.0.0\",\"provenance\":{},",
                "\"assumptions\":{},\"workloads\":{}}}"
            ),
            quoted(PROVENANCE),
            quoted(ASSUMPTIONS),
            array(&self.workloads, workload)
        )
    }

    /// Headline decisions, connected frequency windows and sensitivity tables.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# System breakeven\n\n{PROVENANCE}\n\n{ASSUMPTIONS}\n\n");
        out.push_str("## Nominal decisions\n\nEnergy and EDP use independent clocks. Ties favor monolithic, barrel, RTWO, hybrid, then CMOS.\n\n");
        out.push_str("| Workload | °C | Min energy | pJ/op | MHz | Min EDP | J·s/op | MHz |\n|---|---:|---|---:|---:|---|---:|---:|\n");
        for w in &self.workloads {
            let name = markdown_cell(&w.profile.name);
            for row in &w.corners {
                let e = row.nominal.min_energy_per_op;
                let d = row.nominal.min_edp_per_op;
                writeln!(
                    out,
                    "| {name} | {} | {} | {:.4} | {:.4} | {} | {:.5e} | {:.4} |",
                    row.corner.celsius(),
                    e.arch.key(),
                    e.energy_per_op_j * 1e12,
                    e.freq_hz / 1e6,
                    d.arch.key(),
                    d.edp_per_op_js,
                    d.freq_hz / 1e6
                )
                .unwrap();
            }
        }
        out.push_str("\nTraffic limits are bits/op at parity with CMOS. A strict win requires WPE or duty above the listed threshold. “none” means infeasible.\n");
        for w in &self.workloads {
            let p = &w.profile;
            let c = p.config;
            let a = &p.anchor;
            writeln!(
                out,
                "\n## {}\n\n{}\n",
                markdown_cell(&p.name),
                markdown_cell(&p.basis)
            )
            .unwrap();
            writeln!(out, "Measured {} anchor [S] CALIBRATED with {} cycles and {:.3} nJ over {} proxy ops at {:.0} MHz.\n",
                markdown_cell(a.kernel), a.cycles, a.energy_j * 1e9, a.logical_ops, a.clock_hz / 1e6).unwrap();
            writeln!(out, "Batch of {} ops in {} cycles, Q {:.0}, {:.3} bits/op, optical fraction {:.2}, WPE {:.2}, park duty {:.2}.\n",
                c.batch_ops, c.batch_cycles, c.tank_q, c.link_bits_per_op, c.alpha, c.eta_wpe, c.park_duty_cycle).unwrap();
            out.push_str("| °C | Architecture [I] | Min pJ/op | Optimal Hz | Min EDP (J·s/op) | CMOS parity or better (Hz) |\n|---:|---|---:|---:|---:|---|\n");
            for row in &w.corners {
                for curve in &row.nominal.curves {
                    let e = curve.min_energy;
                    writeln!(
                        out,
                        "| {} | {} | {:.4} | {:.6e} | {:.5e} | {} |",
                        row.corner.celsius(),
                        e.arch.key(),
                        e.energy_per_op_j * 1e12,
                        e.freq_hz,
                        curve.min_edp.edp_per_op_js,
                        window(curve)
                    )
                    .unwrap();
                }
            }
            out.push_str("\n| °C | MHz | Max SerDes | Max WDM | WPE vs mono | WPE vs CMOS | WPE vs both | Min park duty |\n|---:|---:|---:|---:|---:|---:|---:|---:|\n");
            for row in &w.corners {
                for s in &row.samples {
                    let t = s.thresholds;
                    writeln!(
                        out,
                        "| {} | {} | {} | {} | {} | {} | {} | {} |",
                        row.corner.celsius(),
                        t.freq_hz / 1e6,
                        traffic(t.serdes_max_link_bits_per_op),
                        traffic(t.wdm_max_link_bits_per_op),
                        fraction(t.min_wpe_vs_monolithic),
                        fraction(t.min_wpe_vs_cmos),
                        fraction(t.min_wpe),
                        fraction(t.min_park_duty)
                    )
                    .unwrap();
                }
            }
            out.push_str("\n| °C | Bits/op | WPE | Min energy | pJ/op | Min EDP | J·s/op |\n|---:|---:|---:|---|---:|---|---:|\n");
            for row in &w.corners {
                for d in &row.sensitivity {
                    writeln!(
                        out,
                        "| {} | {:.3} | {:.2} | {} | {:.4} | {} | {:.5e} |",
                        row.corner.celsius(),
                        d.link_bits_per_op,
                        d.eta_wpe,
                        d.min_energy_per_op.arch.key(),
                        d.min_energy_per_op.energy_per_op_j * 1e12,
                        d.min_edp_per_op.arch.key(),
                        d.min_edp_per_op.edp_per_op_js
                    )
                    .unwrap();
                }
            }
        }
        out
    }
}
