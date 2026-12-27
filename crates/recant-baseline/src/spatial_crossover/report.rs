use super::{Breakeven, Config, Energy, Fabric, Workload, solve, workloads};
use crate::system_envelope::{json_number as number, json_string as quote, markdown_cell};
use std::fmt::Write;

const PROVENANCE: &str = "[M] Forward operation and traffic counts from software runs of the golden pipelines. [S] Gated ASAP7 TT 0.70 V gate-level inputs at 500 MHz. [I] UNCALIBRATED spatial energy, timing and breakeven projections.";
const SCHEDULE: &str = "RoundRobin at depth 2. One core per island. A FIFO move takes one issue slot per 32 bits at each endpoint. Frames overlap subject to FIFO capacity. Passes have a barrier. Latency excludes flight time. Arithmetic counts exclude control, normalization and softmax.";
const ACCOUNTING: &str = "CMOS uses measured energy and cycles per retired instruction, including local clock and leakage. The extra CMOS clock and leakage cover FIFOs. A lossy FFT stage or FIR frame operation adds one CMOS commit. For each adder equivalent, 2LAL ramp loss is CV² × (π²/8) × RC/T_ramp. Stage-2 swing and RC set this price. The clock term includes resonant sustain, taps and FIFO hold. Leakage covers the full makespan.";
const LINKS: &str = "Each link carries one CMOS rail or two adiabatic rails per bit. The 2.5D proxy uses two bumps and twice the wire cost. The 3D proxy uses one bond and 60% of the wire cost. WDM includes conversion and launch at 2 dB/cm. Crossings can extend beyond the slow-ramp regime or practical route lengths. A dash or JSON null means there is no positive crossing.";

struct Row {
    fabric: Fabric,
    roots: Breakeven,
}

struct Batch {
    trace: Workload,
    rows: Vec<Row>,
}

/// Immutable validated results in workload and then fabric order.
pub struct Scorecard {
    cfg: Config,
    batches: Vec<Batch>,
}

/// Run all five golden workloads at the nominal operating point.
pub fn scorecard() -> Result<Scorecard, String> {
    Scorecard::new(workloads()?, Config::default())
}

fn array<T>(items: &[T], emit: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(emit).collect::<Vec<_>>().join(","))
}

fn ledger(e: Energy) -> String {
    format!(
        concat!(
            "{{\"compute_pj\":{},\"link_pj\":{},\"clock_pj\":{},",
            "\"leakage_pj\":{},\"total_pj\":{},\"latency_ns\":{}}}"
        ),
        number(e.compute_pj),
        number(e.link_pj),
        number(e.clock_pj),
        number(e.leakage_pj),
        number(e.total_pj),
        number(e.latency_ns),
    )
}

fn row_json(row: &Row) -> String {
    let p = row.roots.point;
    let roots = row.roots;
    let root = |v: Option<f64>| v.map_or_else(|| "null".into(), number);
    format!(
        concat!(
            "{{\"fabric\":{},\"calibrated\":false,\"provenance_tag\":\"[I]\",\"cmos\":{},\"adiabatic\":{},",
            "\"energy_ratio\":{},\"edp_ratio\":{},\"minimum_mhz\":{},",
            "\"leakage_edge_mhz\":{},\"f_breakeven_mhz\":{},\"d_breakeven_mm\":{}}}"
        ),
        quote(row.fabric.key()),
        ledger(p.cmos),
        ledger(p.adiabatic),
        number(p.energy_ratio),
        number(p.edp_ratio),
        number(roots.minimum_mhz),
        root(roots.leakage_edge_mhz),
        root(roots.f_breakeven_mhz),
        root(roots.d_breakeven_mm),
    )
}

fn batch_json(batch: &Batch) -> String {
    let w = &batch.trace;
    let a = w.anchor;
    let keys = a.keys.map_or_else(
        || "null".into(),
        |k| {
            format!(
                "{{\"netlist\":\"{:016x}\",\"power\":\"{:016x}\"}}",
                k.netlist, k.power
            )
        },
    );
    let islands = array(&w.islands, |i| {
        format!(
            concat!(
                "{{\"name\":{},\"steps\":{},\"reversible\":{},\"commits\":{},",
                "\"instructions\":{},\"stages\":{}}}"
            ),
            quote(i.name),
            i.steps,
            i.steps - i.commits,
            i.commits,
            i.instructions,
            i.stages,
        )
    });
    let channels = array(&w.channels, |c| {
        format!(
            "{{\"words\":{},\"word_bits\":{},\"capacity\":{},\"peak\":{}}}",
            c.words, c.word_bits, c.capacity, c.peak,
        )
    });
    format!(
        concat!(
            "{{\"workload\":{},\"anchor\":{{\"calibrated\":true,\"provenance_tag\":\"[S]\",\"core\":{},",
            "\"kernel\":{},\"keys\":{},\"clock_mhz\":{},\"pj_per_instruction\":{},\"cpi\":{}}},",
            "\"islands\":{},\"channels\":{},\"payload_bits\":{},",
            "\"makespan_cycles\":{},\"issue_slots\":{},\"points\":{}}}"
        ),
        quote(&w.name),
        quote(a.core.name()),
        quote(a.kernel),
        keys,
        number(a.clock_mhz),
        number(a.pj_per_instruction),
        number(a.cpi),
        islands,
        channels,
        w.payload_bits(),
        w.makespan_cycles,
        w.issue_slots,
        array(&batch.rows, row_json),
    )
}

fn cell(s: &str) -> String {
    markdown_cell(s)
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('*', "&#42;")
        .replace('~', "&#126;")
}

impl Scorecard {
    /// Price every supplied workload on every fabric.
    pub fn new(traces: Vec<Workload>, cfg: Config) -> Result<Self, String> {
        if traces.is_empty() {
            return Err("empty workload list".into());
        }
        let mut batches = Vec::new();
        for trace in traces {
            if trace.anchor != super::Anchor::load(trace.anchor.kernel)? {
                return Err("changed gate-level anchor".into());
            }
            let mut rows = Vec::new();
            for fabric in Fabric::ALL {
                rows.push(Row {
                    fabric,
                    roots: solve(&trace, fabric, cfg)?,
                });
            }
            batches.push(Batch { trace, rows });
        }
        Ok(Self { cfg, batches })
    }

    /// RFC 8259 JSON with round-trip precision and a final newline.
    pub fn to_json(&self) -> String {
        let c = self.cfg;
        format!(
            concat!(
                "{{\"edition\":\"2028\",\"provenance\":{},\"schedule\":{},\"accounting\":{},",
                "\"links\":{},\"frequency_mhz\":{},\"distance_mm\":{},\"tank_q\":{},",
                "\"wire_pj_per_bit_mm\":{},\"bump_pj_per_bit\":{},\"eoe_pj_per_bit\":{},",
                "\"launch_pj_per_bit\":{},\"wall_plug\":{},\"workloads\":{}}}\n"
            ),
            quote(PROVENANCE),
            quote(SCHEDULE),
            quote(ACCOUNTING),
            quote(LINKS),
            number(c.frequency_mhz),
            number(c.distance_mm),
            number(c.tank_q),
            number(c.wire_pj_per_bit_mm),
            number(c.bump_pj_per_bit),
            number(c.eoe_pj_per_bit),
            number(c.launch_pj_per_bit),
            number(c.wall_plug),
            array(&self.batches, batch_json),
        )
    }

    /// GFM tables. Energy columns are batch totals in pJ.
    pub fn to_markdown(&self) -> String {
        let c = self.cfg;
        let mut out = format!(
            "# Edition 2028 spatial crossover\n\n{PROVENANCE}\n\n{SCHEDULE}\n\n{ACCOUNTING}\n\n{LINKS}\n\n"
        );
        writeln!(out, "## Scorecard [I]\n\nPower clock {} MHz, Q {}, route {} mm. Energy in pJ. Totals include clock and leakage as shown in the JSON ledgers. Both ratios divide CMOS by adiabatic. The last two columns give the upper frequency crossing and the distance crossing.\n",
            c.frequency_mhz, c.tank_q, c.distance_mm).unwrap();
        out.push_str("| Workload | Fabric | CMOS core | CMOS link | CMOS total | 2LAL islands | 2LAL link | 2LAL total | Energy ratio | EDP ratio | f (MHz) | d (mm) |\n");
        out.push_str("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        let root = |x: Option<f64>| x.map_or_else(|| "—".into(), |v| format!("{v:.6}"));
        for batch in &self.batches {
            for row in &batch.rows {
                let p = row.roots.point;
                let a = p.adiabatic;
                let r = p.cmos;
                writeln!(out, "| {} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.6} | {:.6} | {} | {} |",
                    cell(&batch.trace.name), row.fabric.key(), r.compute_pj, r.link_pj, r.total_pj,
                    a.compute_pj, a.link_pj, a.total_pj, p.energy_ratio, p.edp_ratio,
                    root(row.roots.f_breakeven_mhz), root(row.roots.d_breakeven_mm)).unwrap();
            }
        }
        out.push_str("\n## Trace and calibration\n\n| Workload | Core [S] | Kernel [S] | pJ/instr [S] | CPI [S] | Steps [M] | Commits [I] | Payload bits [M] | Cycles [I] |\n");
        out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|\n");
        for batch in &self.batches {
            let w = &batch.trace;
            let a = w.anchor;
            writeln!(
                out,
                "| {} | {} | {} | {:.5} | {:.5} | {} | {} | {} | {} |",
                cell(&w.name),
                a.core.name(),
                cell(a.kernel),
                a.pj_per_instruction,
                a.cpi,
                w.islands.iter().map(|i| i.steps).sum::<usize>(),
                w.islands.iter().map(|i| i.commits).sum::<usize>(),
                w.payload_bits(),
                w.makespan_cycles
            )
            .unwrap();
        }
        out
    }
}
