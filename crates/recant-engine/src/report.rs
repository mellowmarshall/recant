//! Renders spec/engine/MODEL.md: every number of the engine spec that the
//! model computes or holds (one source: this crate), so the spec cites
//! them instead of copying them.

use std::fmt::Write;

use crate::cases::{self, Case};
use crate::cells::{self, BUFFER, CSWAP, GATE, LATCH};
use crate::config::Park;
use crate::controller::MAP;
use crate::op::Class;
use crate::tank::{self, INJECTION_RATIO, Q_TANK};
use crate::timing::{HOP_TICKS, PORT_TICKS, TICKS_PER_CYCLE, latency};
use recant_sim::park::{feedthrough_drop_v, leakage_droop_v};
use recant_sim::presets::ASAP7;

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

fn timing_section(s: &mut String) {
    let _ = writeln!(s, "## Timing and cells (ESTIMATES except where marked)\n");
    let _ = writeln!(
        s,
        "A cycle is {TICKS_PER_CYCLE} ticks (measured cells, #88). One mesh hop adds {HOP_TICKS} tick and an edge port {PORT_TICKS} ticks after a move's own tick (estimates).\n"
    );
    let _ = writeln!(
        s,
        "| Class | Operations | Latency (ticks) | Cycles before a dependent issue | Buffers | Gates | Fredkin cells | Clock load (fF) |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|");
    for c in Class::ALL {
        let (b, g, f) = cells::class_cells(c);
        let load = f64::from(b) * cells::clock_load_f(BUFFER)
            + f64::from(g) * cells::clock_load_f(GATE)
            + f64::from(f) * cells::clock_load_f(CSWAP);
        let lat = latency(c);
        let _ = writeln!(
            s,
            "| {c:?} | {} | {lat} | {} | {b} | {g} | {f} | {:.1} |",
            class_name(c),
            lat.div_ceil(TICKS_PER_CYCLE).max(1),
            load * 1e15
        );
    }
    let _ = writeln!(
        s,
        "\nMeasured cells (#88: LVT, {} V, {:.0} ps ramps, buffer load; report on #15, PR #121) and the clock load derived from them (C = 2·D/V², estimate):\n",
        cells::VDD_V,
        cells::RAMP_S * 1e12
    );
    let _ = writeln!(
        s,
        "| Cell | D, delivered by the clocks (aJ/op) | E, dissipated (aJ/op) | Clock load (fF) |\n|---|---|---|---|"
    );
    for c in [BUFFER, GATE, LATCH, CSWAP] {
        let _ = writeln!(
            s,
            "| {} | {:.2} | {:.2} | {:.3} |",
            c.name,
            c.delivered_aj,
            c.dissipated_aj,
            cells::clock_load_f(c) * 1e15
        );
    }
    let cycle = recant_spice::clocks::Timing::new(cells::VDD_V, cells::RAMP_S).cycle();
    let _ = writeln!(
        s,
        "\nAt that ramp a cycle lasts {:.1} ns ({:.0} MHz).\n",
        cycle * 1e9,
        1e-6 / cycle
    );
}

fn kernel_section(s: &mut String, cases: &[Case]) {
    let _ = writeln!(s, "## Kernels\n");
    let _ = writeln!(
        s,
        "Every result below equals the golden function of `recant-workloads` on the same input (the report refuses to render otherwise; the tests check more inputs). Utilisation = non-NOP PE-cycles over all PE-cycles, of the whole array and of the PEs the mapping uses.\n"
    );
    let _ = writeln!(
        s,
        "| Kernel | Instance | PEs used | Cycles | Ticks | Utilisation (array) | Utilisation (used PEs) | Port words in / out | Link words |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
    for c in cases {
        let k = c.run.engine.counters();
        let used = k.busy.iter().filter(|&&b| b > 0).count();
        let busy: u64 = k.busy.iter().sum();
        let all = k.cycles as f64 * k.busy.len() as f64;
        let _ = writeln!(
            s,
            "| {} | {} | {used} | {} | {} | {:.1}% | {:.1}% | {} / {} | {} |",
            c.name,
            c.instance,
            k.cycles,
            k.cycles * TICKS_PER_CYCLE,
            100.0 * busy as f64 / all,
            100.0 * busy as f64 / (k.cycles as f64 * used as f64),
            k.port_in,
            k.port_out,
            k.link_words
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
        let ops = &c.run.engine.counters().classes;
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

fn tank_section(s: &mut String, cases: &[Case]) {
    let _ = writeln!(
        s,
        "\n## Tank and ballast (ESTIMATES: recant-sim's tank model on the estimated loads)\n"
    );
    let _ = writeln!(
        s,
        "Lock window: Q = {Q_TANK}, I_inj/I_osc = {INJECTION_RATIO} (#2 §4.1 example). Shared: one tank for the array, sized to the peak load. Per PE: each PE its own tank sized to its own peak. A ballast switched to the nearest step stays locked with steps up to twice the lock window; the last column applies that test with steps of one XOR's load.\n"
    );
    let _ = writeln!(
        s,
        "| Kernel | Shared tank (pF) | Mean load (pF) | Mean ballast (pF) | Load / tank | Per-PE tanks, total (pF) | Register refresh share of the load | Most multiplies in one cycle | Lock window ± (fF) | XOR-sized steps lock |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    for c in cases {
        let Some(b) = tank::budget(c.run.engine.array().config()) else {
            continue;
        };
        let _ = writeln!(
            s,
            "| {} | {:.2} | {:.2} | {:.2} | {:.1}% | {:.2} | {:.1}% | {} | {:.1} | {} |",
            c.name,
            b.shared_tank_f * 1e12,
            b.mean_active_f * 1e12,
            b.mean_ballast_f * 1e12,
            100.0 * b.mean_active_f / b.shared_tank_f,
            b.per_pe_tank_f * 1e12,
            100.0 * b.register_share,
            b.peak_multiplies,
            b.lock_window_f * 1e15,
            if b.locks_with_xor_steps { "yes" } else { "no" }
        );
    }
}

fn energy_section(s: &mut String, cases: &[Case]) {
    let _ = writeln!(
        s,
        "\n## Energy split per run (ESTIMATES: estimated cell counts × measured per-cell E, ideal clock supply)\n"
    );
    let _ = writeln!(
        s,
        "| Kernel | Datapath (pJ) | Register refresh (pJ) | Boundary crossings (pJ) | Boundary share |\n|---|---|---|---|---|"
    );
    for c in cases {
        let cfg = c.run.engine.array().config();
        let mut datapath = 0.0;
        for seg in &cfg.segments {
            let per: f64 = seg
                .slots
                .iter()
                .flatten()
                .map(|&op| cells::op_energy_j(op))
                .sum();
            datapath += per * f64::from(seg.repeat);
        }
        let live: usize = (0..cfg.topo.pes())
            .map(|pe| {
                cfg.park_flags(pe)
                    .iter()
                    .filter(|&&p| p == Park::Live)
                    .count()
            })
            .sum();
        let k = c.run.engine.counters();
        let regs = live as f64 * 32.0 * LATCH.dissipated_aj * 1e-18 * k.cycles as f64;
        let boundary = k.port_in as f64 * cells::boundary_word_j(true)
            + k.port_out as f64 * cells::boundary_word_j(false);
        let _ = writeln!(
            s,
            "| {} | {:.3} | {:.3} | {:.3} | {:.0}% |",
            c.name,
            datapath * 1e12,
            regs * 1e12,
            boundary * 1e12,
            100.0 * boundary / (datapath + regs + boundary)
        );
    }
    let _ = writeln!(
        s,
        "\nA boundary word costs (a lower bound: no FIFO storage, clocking or control) {:.2} fJ inward and {:.2} fJ outward (estimate: 4 CMOS inverter operations per bit, #88's CMOS FO1 α = ¼ baseline, plus a driver buffer inward).",
        cells::boundary_word_j(true) * 1e15,
        cells::boundary_word_j(false) * 1e15
    );
}

fn retention_section(s: &mut String) {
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
    let cycle = recant_spice::clocks::Timing::new(cells::VDD_V, cells::RAMP_S).cycle();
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
        "| Time to a 10% droop from leakage | {:.1} ns ({:.1} cycles at the measured ramp) |",
        t * 1e9,
        t / cycle
    );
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

/// MODEL.md, or the name of a kernel whose result is not the golden one.
pub fn render() -> Result<String, String> {
    let cases = cases::all().map_err(|e| format!("{e:?}"))?;
    if let Some(c) = cases.iter().find(|c| !c.matches_golden) {
        return Err(format!("{} differs from its golden output", c.name));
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
    timing_section(&mut s);
    kernel_section(&mut s, &cases);
    tank_section(&mut s, &cases);
    energy_section(&mut s, &cases);
    retention_section(&mut s);
    map_section(&mut s);
    Ok(s)
}
