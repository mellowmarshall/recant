use std::fmt::Write;

use crate::system_envelope::{SystemConfig, json_number, json_string, markdown_cell};

use super::{FACTORS, ObjectiveYield, PROJECTION, PvtCorner, Witness, YieldReport};

const ANCHORS: &str = "[A] TT 0.70 V at 25, 85 and 125 °C with unit Q and optical scales";
const BASIS: &str = "The five inputs vary independently and uniformly within their bounds. \
    Each process draw sets capacitance, resistance and leakage together. \
    Yield counts draws where cost falls below the corresponding CMOS cost times (1 − margin). \
    EDP is in J·s. Maxima cover the base draws and the 32 vertices separately.";

fn number(x: f64) -> String {
    if x == 0.0 {
        "0.0".into()
    } else {
        json_number(x)
    }
}

fn members<const N: usize>(fields: [(&str, f64); N]) -> String {
    let fields = fields.map(|(k, v)| format!("\"{k}\":{}", number(v)));
    fields.join(",")
}

fn object<const N: usize>(fields: [(&str, f64); N]) -> String {
    format!("{{{}}}", members(fields))
}

fn corner(p: PvtCorner) -> String {
    let v = p.values();
    let fields = std::array::from_fn::<_, 5, _>(|i| (FACTORS[i], v[i]));
    object(fields)
}

fn witness(w: Witness) -> String {
    format!(
        "{{\"value\":{},\"corner\":{},\"input_tag\":{}}}",
        number(w.value),
        corner(w.corner),
        json_string(w.corner.provenance_tag())
    )
}

fn objective(o: &ObjectiveYield) -> String {
    let q = o.quantiles;
    let stats = object([
        ("min", q.min),
        ("p05", q.p05),
        ("p50", q.p50),
        ("p95", q.p95),
        ("max", q.max),
    ]);
    let indices = FACTORS
        .iter()
        .zip(&o.sensitivity)
        .map(|(name, s)| format!("\"{name}\":{}", object([("s_i", s.s_i), ("s_ti", s.s_ti)])))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            "{{\"win_rate\":{},\"yield_rate\":{},\"quantiles\":{},",
            "\"worst_sample\":{},\"worst_vertex\":{},\"sensitivity\":{{{}}}}}"
        ),
        number(o.win_rate),
        number(o.yield_rate),
        stats,
        witness(o.worst_sample),
        witness(o.worst_vertex),
        indices
    )
}

fn system(c: SystemConfig) -> String {
    let costs = members([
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
    ]);
    format!(
        "{{\"batch_ops\":{},\"batch_cycles\":{},\"idle_bits\":{},\"islands\":{},{costs}}}",
        c.batch_ops, c.batch_cycles, c.idle_bits, c.islands
    )
}

fn workload(r: &YieldReport) -> String {
    let c = r.config;
    let rows = r
        .architectures
        .iter()
        .map(|a| {
            format!(
                "{{\"arch\":{},\"energy_pj_per_op\":{},\"edp\":{}}}",
                json_string(a.arch.key()),
                objective(&a.energy_pj_per_op),
                objective(&a.edp)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            "{{\"name\":{},\"system\":{},\"samples\":{},\"nominal_hz\":{},",
            "\"target_margin\":{},\"space\":{{\"lo\":{},\"hi\":{}}},\"architectures\":[{}]}}"
        ),
        json_string(&r.workload.name),
        system(r.workload.system),
        c.samples,
        number(c.nominal_hz),
        number(c.target_margin),
        corner(c.space.lo),
        corner(c.space.hi),
        rows
    )
}

/// Deterministic RFC 8259 output. A non-finite value inserted by a caller
/// after analysis is represented by null.
pub fn render_json(reports: &[YieldReport]) -> String {
    let rows = reports.iter().map(workload).collect::<Vec<_>>().join(",");
    format!(
        "{{\"calibrated\":false,\"provenance_tag\":{},\"anchors\":{},\"basis\":{},\"workloads\":[{}]}}",
        json_string(PROJECTION),
        json_string(ANCHORS),
        json_string(BASIS),
        rows
    )
}

fn short(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        number(x)
    } else if (0.1..1e5).contains(&x.abs()) {
        format!("{x:.5}")
    } else {
        format!("{x:.5e}")
    }
}

fn coordinates(p: PvtCorner) -> String {
    p.values().map(number).join(", ")
}

/// Escaped Markdown tables with round-trip coordinates for replay.
pub fn render_markdown(reports: &[YieldReport]) -> String {
    let mut out = format!("# PVT yield — {PROJECTION}\n\n{ANCHORS}.\n\n{BASIS}\n\n");
    writeln!(out, "Coordinate order is {}.\n", FACTORS.join(", ")).unwrap();
    for r in reports {
        let c = r.config;
        writeln!(out, "## {}\n", markdown_cell(&r.workload.name)).unwrap();
        writeln!(
            out,
            "{} Sobol draws at {} Hz nominal, margin {}.\n",
            c.samples,
            number(c.nominal_hz),
            number(c.target_margin)
        )
        .unwrap();
        writeln!(
            out,
            "Bounds ({}) to ({}).\n",
            coordinates(c.space.lo),
            coordinates(c.space.hi)
        )
        .unwrap();
        let rows = || {
            r.architectures.iter().flat_map(|a| {
                [
                    (a.arch.key(), "pJ/op", &a.energy_pj_per_op),
                    (a.arch.key(), "EDP", &a.edp),
                ]
            })
        };
        out.push_str("| Architecture | Cost | Win rate | Yield | Min | p05 | p50 | p95 | Max |\n|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
        for (arch, metric, o) in rows() {
            let q = o.quantiles;
            let cells = [o.win_rate, o.yield_rate, q.min, q.p05, q.p50, q.p95, q.max].map(short);
            writeln!(out, "| {arch} | {metric} | {} |", cells.join(" | ")).unwrap();
        }
        writeln!(out, "\n### Sobol S_i / S_Ti\n\n| Architecture | Cost | {} |\n|---|---|---:|---:|---:|---:|---:|", FACTORS.join(" | ")).unwrap();
        for (arch, metric, o) in rows() {
            let cells = o
                .sensitivity
                .map(|s| format!("{} / {}", short(s.s_i), short(s.s_ti)));
            writeln!(out, "| {arch} | {metric} | {} |", cells.join(" | ")).unwrap();
        }
        out.push_str("\n### Worst cases\n\n| Architecture | Cost | Sample maximum | Sample coordinates | Vertex maximum | Vertex coordinates |\n|---|---|---:|---|---:|---|\n");
        for (arch, metric, o) in rows() {
            let (s, v) = (o.worst_sample, o.worst_vertex);
            writeln!(
                out,
                "| {arch} | {metric} | {} | {} | {} | {} |",
                number(s.value),
                coordinates(s.corner),
                number(v.value),
                coordinates(v.corner)
            )
            .unwrap();
        }
        out.push('\n');
    }
    out
}
