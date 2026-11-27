//! Renders spec/engine/MODEL.md: every number of the engine spec that the
//! model computes or holds (one source: this crate), so the spec cites
//! them instead of copying them. The energy and tank sections are
//! [`crate::report_energy`]'s.

use std::fmt::Write;

use crate::cases::{self, Case};
use crate::controller::MAP;
use crate::counters::Activity;
use crate::op::Class;
use crate::prices::{Prices, Tables};
use crate::stages::{LINK_SE, PORT_SE, se, unit_se};
use crate::timing::{HOP_TICKS, PORT_TICKS, TICKS_PER_CYCLE, latency};
use recant_sim::park::{feedthrough_drop_v, leakage_droop_v};
use recant_sim::presets::ASAP7;
use recant_spice::tank_schema::ADDER_SE;

const HEADER: &str =
    "<!-- GENERATED from crates/recant-engine by recant-engine-report; do not edit -->\n";

fn class_name(c: Class) -> &'static str {
    match c {
        Class::Nop => "NOP",
        Class::Xor => "XOR, SLLX, SRLX",
        Class::Logic => "ANDX, ORX",
        Class::Wire => "ROTL, ROTR, SWAP",
        Class::Cswap => "CSWAP",
        Class::Adder => "ADD, SUB, NEG, SLTUX",
        Class::Mul => "MAC, MSUB",
        Class::MulHigh => "MULHX",
        Class::Move => "SEND, RECV, UNSEND, UNRECV",
    }
}

/// The provenance of `c`'s latency (`timing.rs`).
fn latency_source(c: Class) -> &'static str {
    match c {
        Class::Nop => "–",
        Class::Xor | Class::Logic | Class::Wire | Class::Cswap | Class::Adder => "[SIM on I]",
        Class::Mul | Class::MulHigh | Class::Move => "[I]",
    }
}

fn timing_section(s: &mut String) {
    let _ = writeln!(s, "## Timing and stages\n");
    let _ = writeln!(
        s,
        "A cycle is {TICKS_PER_CYCLE} ticks (the 8-phase 2LAL clock of the #20 decks); one level is one tick, and a class's latency is the level count of its unit (`assume unit-levels`). One mesh hop adds {HOP_TICKS} tick and an edge port {PORT_TICKS} ticks after a move's own tick [I]. SE: 2LAL logic stages per operation and per clocked unit [I] (`stages.rs`, `assume pe-units`), priced at the measured #20 stage [SIM on I]; an adder pass is the measured pass, {ADDER_SE} SE.\n"
    );
    let _ = writeln!(
        s,
        "| Class | Operations | Latency (ticks) | Source | Cycles before a dependent issue | SE per issued operation | SE of the PE's clocked unit |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|");
    for c in Class::ALL {
        let lat = latency(c);
        let issued = match c {
            Class::Move => format!("{LINK_SE} into a link, {PORT_SE} across a port, 0 from a link"),
            _ => se(c, None).to_string(),
        };
        let unit = match (c, unit_se(c)) {
            (_, Some(n)) => n.to_string(),
            (Class::Mul, None) => "in MULHX's".into(),
            (_, None) => "–".into(),
        };
        let _ = writeln!(
            s,
            "| {c:?} | {} | {lat} | {} | {} | {issued} | {unit} |",
            class_name(c),
            latency_source(c),
            lat.div_ceil(TICKS_PER_CYCLE).max(1),
        );
    }
    let _ = writeln!(s);
}

fn kernel_section(s: &mut String, cases: &[Case]) {
    let _ = writeln!(s, "## Kernels\n");
    let _ = writeln!(
        s,
        "Every result below equals the golden function of `recant-workloads` on the same input (the report refuses to render otherwise; the tests check more inputs). Utilisation = non-NOP PE-cycles over all PE-cycles, of the whole array and of the PEs the mapping uses.\n"
    );
    let _ = writeln!(
        s,
        "| Kernel | Instance | PEs used | Cycles | Ticks | Utilisation (array) | Utilisation (used PEs) | Port words in / out | Link words | Link latch word-cycles | Configuration words |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|");
    for c in cases {
        let all = c.run.engine.counters();
        let k = &all.forward;
        let used = k.busy.iter().filter(|&&b| b > 0).count();
        let busy: u64 = k.busy.iter().sum();
        let pe_cycles = all.cycles as f64 * k.busy.len() as f64;
        let _ = writeln!(
            s,
            "| {} | {} | {used} | {} | {} | {:.1}% | {:.1}% | {} / {} | {} | {} | {} |",
            c.name,
            c.instance,
            all.cycles,
            all.cycles * TICKS_PER_CYCLE,
            100.0 * busy as f64 / pe_cycles,
            100.0 * busy as f64 / (all.cycles as f64 * used as f64),
            k.port_in,
            k.port_out,
            k.link_words,
            k.latch_word_cycles,
            all.config_words
        );
    }
    let _ = writeln!(s, "\n### Op mix (share of executed operations by class)\n");
    let classes = &Class::ALL[1..];
    let _ = writeln!(
        s,
        "| Kernel | {} |",
        classes
            .iter()
            .map(|c| class_name(*c))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let _ = writeln!(s, "|---|{}", "---|".repeat(classes.len()));
    for c in cases {
        let ops = &c.run.engine.counters().forward.classes;
        let total: u64 = ops.values().sum();
        let row: Vec<String> = classes
            .iter()
            .map(|cl| {
                let n = ops.get(cl).copied().unwrap_or(0);
                if n == 0 {
                    "–".into()
                } else {
                    format!("{:.1}% ({n})", 100.0 * n as f64 / total as f64)
                }
            })
            .collect();
        let _ = writeln!(s, "| {} | {} |", c.name, row.join(" | "));
    }
}

fn retention_section(s: &mut String, prices: &[Prices]) {
    let _ = writeln!(
        s,
        "\n## Parked configuration storage (ESTIMATES: recant-sim's park model, ASAP7 preset)\n"
    );
    let (Some(node), Some(ov), Some(leak)) = (
        ASAP7.park_node_f,
        ASAP7.switch_overlap_f,
        ASAP7.inverter_off_a,
    ) else {
        return;
    };
    let v = ASAP7.vdd_nominal_v;
    let ft = feedthrough_drop_v(v, ov, node, 0.0);
    let margin = 0.1 * v;
    let t = margin * node / leak;
    let _ = writeln!(
        s,
        "Node {:.2} fF, switch overlap {:.2} fF (pre-SPICE estimates of #2 §4.2), leakage {:.3} nA (the LVT INVx1's off current, Liberty), {v} V.\n",
        node * 1e15,
        ov * 1e15,
        leak * 1e9
    );
    let _ = writeln!(s, "| Quantity | Value |\n|---|---|");
    let _ = writeln!(
        s,
        "| Feedthrough drop without cancellation | {:.1} mV ({:.0}% of Vdd) |",
        ft * 1e3,
        100.0 * ft / v
    );
    let _ = writeln!(
        s,
        "| Time to a 10% droop from leakage | {:.1} ns |",
        t * 1e9
    );
    for p in prices {
        let cycle_ns = 1e9 / p.hz;
        let _ = writeln!(
            s,
            "| … in `{}` cycles ({cycle_ns:.0} ns cycle) | {:.3} cycles |",
            p.name,
            t * p.hz
        );
    }
    let _ = writeln!(
        s,
        "| Droop after that time (check) | {:.1} mV |",
        leakage_droop_v(leak, t, node) * 1e3
    );
}

fn map_section(s: &mut String) {
    let _ = writeln!(
        s,
        "\n## Controller memory map\n\nOffsets from the engine's base address on the controller's bus (`crates/recant-engine/src/controller.rs`).\n\n| Register | Offset | Access | Meaning |\n|---|---|---|---|"
    );
    for (name, off, acc, what) in MAP {
        let _ = writeln!(s, "| `{name}` | 0x{off:03X} | {acc} | {what} |");
    }
}

/// Refused unless `c`'s counters are those of one complete forward run of
/// its static schedule (the ledger reads the counters only).
fn check_counters(c: &Case) -> Result<(), String> {
    let cfg = c.run.engine.array().config();
    let k = c.run.engine.counters();
    let ran = Activity {
        latch_word_cycles: 0,
        ..k.forward.clone()
    };
    if k.cycles != cfg.cycles() || k.backward_cycles != 0 || ran != Activity::of_schedule(cfg) {
        return Err(format!(
            "{}: the counters differ from the static schedule's operations",
            c.name
        ));
    }
    Ok(())
}

/// MODEL.md, or why it cannot be rendered: a kernel whose result is not
/// the golden one, counters that differ from the schedule, or a missing
/// measured row.
pub fn render() -> Result<String, String> {
    let cases = cases::all().map_err(|e| format!("{e:?}"))?;
    if let Some(c) = cases.iter().find(|c| !c.matches_golden) {
        return Err(format!("{} differs from its golden output", c.name));
    }
    for c in &cases {
        check_counters(c)?;
    }
    let mut s = String::from(HEADER);
    let _ = writeln!(
        s,
        "# Engine array model: generated numbers\n\nThe numbers of `spec/engine/README.md` that `crates/recant-engine` computes or holds. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale.\n"
    );
    let t = crate::config::Topology::DEFAULT;
    let _ = writeln!(
        s,
        "## Array\n\n{} × {} PEs ({}), {} edge ports, {} registers per PE (`Topology::DEFAULT`, `op::NREGS`).\n",
        t.rows,
        t.cols,
        t.pes(),
        t.ports(),
        crate::op::NREGS
    );
    let prices = Prices::all(&Tables::committed()?)?;
    timing_section(&mut s);
    kernel_section(&mut s, &cases);
    crate::report_energy::sections(&mut s, &cases, &prices)?;
    retention_section(&mut s, &prices);
    map_section(&mut s);
    Ok(s)
}
