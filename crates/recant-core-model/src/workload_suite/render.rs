//! Stable RFC 8259 output with round-trip numbers, and Markdown signoff.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_energy::system_envelope::{
    json_number as num, json_string as quote, markdown_cell as cell,
};

use super::{CoreEnergy, EnergyPoint, LegReport, SuiteReport, WireEnd};

impl SuiteReport {
    /// Encode all points, including component costs.
    pub fn to_json(&self) -> String {
        render_workload_suite_json(self)
    }

    /// Render the activity and energy signoff tables.
    pub fn to_markdown(&self) -> String {
        render_workload_suite_markdown(self)
    }
}

fn pair((a, b): Pair) -> String {
    format!("[{},{}]", num(a), num(b))
}

fn optional<T>(v: Option<T>, format: impl FnOnce(T) -> String) -> String {
    v.map_or_else(|| "null".into(), format)
}

fn core(e: &CoreEnergy) -> String {
    format!(
        r#"{{"core_j":{},"total_j":{},"ratio_vs_baseline_a":{},"advantage_vs_baseline_a":{}}}"#,
        pair(e.core_j),
        pair(e.total_j),
        optional(e.ratio_vs_baseline_a, pair),
        optional(e.advantage_vs_baseline_a, pair),
    )
}

fn wire(e: &WireEnd) -> String {
    format!(
        concat!(
            r#"{{"parked_cycles":{},"stops":{},"stopped_j":{},"restart_j":{},"#,
            r#""peak_f":{},"mean_f":{},"papr":{}}}"#
        ),
        e.parked.cycles,
        e.parked.stops,
        num(e.stopped_j),
        num(e.restart_j),
        num(e.tank.peak_f),
        num(e.tank.mean_f),
        num(e.papr())
    )
}

fn components(p: &EnergyPoint) -> String {
    let b = &p.ledger.base;
    let f = &p.ledger.front;
    let fields = [
        ("datapath", b.datapath),
        ("hold_core_including_parking", b.hold_core),
        ("lane2_proxy_subtracted", f.lane2_proxy),
        ("pc_add", f.pc_add),
        ("control", f.control),
        ("restated_id", b.front.id),
        ("restated_rf_ports", b.front.rf_ports),
        ("restated_lane2", b.front.lane2),
        ("measured_id", f.id),
        ("measured_lane2", f.lane2),
        ("restated_ring_in_hold", p.restated_ring_j),
        ("rf_ring_delta", f.ring_delta),
        (
            "measured_ring",
            (
                p.restated_ring_j.0 + f.ring_delta.0,
                p.restated_ring_j.1 + f.ring_delta.1,
            ),
        ),
        ("rf_sense", f.sense),
        ("rf_select", f.thread_select),
        ("rf_bitline_idle", f.columns),
        ("rf_bitline_reads", f.reads),
        ("rf_decoders", f.decoders),
        ("compares", f.eq),
        ("data_hold", b.hold_mem),
        ("memory_exch", b.memory),
        ("rom_reads", b.rom_reads),
        ("imem_reads", b.imem_reads),
        ("imem_hold_sensitivity", b.imem_hold),
    ];
    fields
        .into_iter()
        .map(|(k, v)| format!(r#""{k}":{}"#, pair(v)))
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn point(p: &EnergyPoint) -> String {
    format!(
        concat!(
            r#"{{"clock_hz":{},"eta":{},"stage2":{},"restated":{},"measured":{},"#,
            r#""wire_ends":[{},{}],"components_j":{{{}}}}}"#
        ),
        num(p.clock_hz),
        num(p.eta),
        quote(p.provenance),
        core(&p.restated),
        core(&p.measured),
        wire(&p.ends[0]),
        wire(&p.ends[1]),
        components(p)
    )
}

fn leg(l: &LegReport) -> String {
    format!(
        concat!(
            r#"{{"cycles":{},"retired":{},"ipc":{},"active_issue_cycles":{},"#,
            r#""bundles":{},"bundle_pct":{},"energy":[{}]}}"#
        ),
        l.events.cycles,
        l.events.retired,
        num(l.ipc),
        l.active_issue_cycles,
        l.events.bundles,
        num(l.bundle_pct),
        l.energy.iter().map(point).collect::<Vec<_>>().join(",")
    )
}

/// Float pairs and wire ends always have the low-wire entry first.
pub fn render_workload_suite_json(report: &SuiteReport) -> String {
    let mut out = String::from(concat!(
        r#"{"schema_version":"1.0.0","wire_order":["low","high"],"#,
        r#""comparison_scope":"core_j only, excluding data banks and IMEM","#,
        r#""total_scope":"[I] core plus data hold, MEM, ROM and IMEM reads","#,
        r#""tank_provenance":"[I] UNCALIBRATED","workloads":["#
    ));
    for (i, w) in report.workloads.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        write!(
            out,
            r#"{{"name":{},"contexts":{},"baseline_a_j":{},"baseline_basis":{},"modes":["#,
            quote(&w.name),
            w.final_machines.len(),
            optional(w.baseline_a_j, num),
            quote(&w.baseline_basis)
        )
        .unwrap();
        for (j, m) in w.modes.iter().enumerate() {
            if j != 0 {
                out.push(',');
            }
            write!(
                out,
                r#"{{"mode":"{:?}","forward":{},"backward":{}}}"#,
                m.mode,
                leg(&m.forward),
                leg(&m.backward)
            )
            .unwrap();
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

fn display(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.6e}")
    } else {
        "—".into()
    }
}

fn range((a, b): Pair) -> String {
    format!("{} / {}", display(a), display(b))
}

fn comparison(e: &CoreEnergy) -> String {
    let show = |v: Option<Pair>| v.map_or_else(|| "—".into(), range);
    format!(
        "{} | {} | {}",
        range(e.core_j),
        show(e.ratio_vs_baseline_a),
        show(e.advantage_vs_baseline_a)
    )
}

/// Render one table of activity and one table of prices per workload.
pub fn render_workload_suite_markdown(report: &SuiteReport) -> String {
    let mut out = String::from(
        "# Recant-Core workload suite\n\n\
         Each leg includes fill and drain. Both legs use the same forward Baseline A reference. \
         Core comparisons exclude data and instruction memory. Pairs follow low / high wire order. \
         #410 is restated and #419 uses measured front-end rows. Stage-2 labels apply to prices. The η sweep is illustrative. \
         Tank current PAPR uses peak / mean load at fixed ramp slope [I] UNCALIBRATED.\n",
    );
    for w in &report.workloads {
        writeln!(
            out,
            "\n## {}\n\nBaseline A (J) {} · {}\n",
            cell(&w.name),
            w.baseline_a_j.map_or_else(|| "—".into(), display),
            cell(&w.baseline_basis)
        )
        .unwrap();
        out.push_str(
            "| Mode | Leg | Cycles | Retired | IPC | Active slots | Bundles | Bundle % |\n\
                      |---|---|---:|---:|---:|---:|---:|---:|\n",
        );
        let legs = w.modes.iter().flat_map(|m| {
            [
                (m.mode, "forward", &m.forward),
                (m.mode, "backward", &m.backward),
            ]
        });
        for (mode, dir, l) in legs.clone() {
            writeln!(
                out,
                "| {mode:?} | {dir} | {} | {} | {:.6} | {} | {} | {:.4} |",
                l.events.cycles,
                l.events.retired,
                l.ipc,
                l.active_issue_cycles,
                l.events.bundles,
                l.bundle_pct
            )
            .unwrap();
        }
        out.push_str(
            "\n| Mode | Leg | MHz | Stage-2 | η | Parked context-cycles | PAPR | \
            #410 J | #410 / A | A / #410 | #419 J | #419 / A | A / #419 |\n\
            |---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        for (mode, dir, l) in legs {
            for p in &l.energy {
                let [lo, hi] = &p.ends;
                writeln!(
                    out,
                    "| {mode:?} | {dir} | {} | {} | {} | {} / {} | {:.6} / {:.6} | {} | {} |",
                    p.clock_hz / 1e6,
                    cell(p.provenance),
                    p.eta,
                    lo.parked.cycles,
                    hi.parked.cycles,
                    lo.papr(),
                    hi.papr(),
                    comparison(&p.restated),
                    comparison(&p.measured)
                )
                .unwrap();
            }
        }
    }
    out
}
