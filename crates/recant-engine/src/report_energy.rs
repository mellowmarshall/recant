//! MODEL.md's energy and tank sections: the characterized 2LAL ledger
//! ([`crate::ledger`]) of every report kernel at every stage-2 pick and η,
//! against Baseline A ([`crate::baseline`]); the items stated apart and
//! never compared; and the tank-load trace's summary
//! ([`crate::tank_trace`]). Every figure carries its set's label.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_energy::{Breakeven, WORD_BITS};
use recant_spice::bank::C_REF;
use recant_spice::tank_schema::PHASES;

use crate::baseline;
use crate::cases::Case;
use crate::counters::Counters;
use crate::ledger::{self, Ledger, Mode, Shape, assumptions};
use crate::prices::Prices;
use crate::stages::PORT_SE;
use crate::tank_trace;

/// What no figure prices (no model of it exists).
pub const UNPRICED: [&str; 3] = [
    "the slot sequencer (the controller-side slot index and its broadcast)",
    "the configuration store (the slot and constant words while parked)",
    "the result select (the PE's choice of which unit's result it writes)",
];

fn nj(x: Pair) -> String {
    format!("{:.3}..{:.3}", x.0 * 1e9, x.1 * 1e9)
}

fn m(e_a: f64, x: Pair) -> String {
    format!("{:.3}..{:.3}", e_a / x.1, e_a / x.0)
}

fn star(b: [Breakeven; 2]) -> String {
    match b[0] == b[1] {
        true => b[0].to_string(),
        false => format!("{}..{}", b[0], b[1]),
    }
}

/// A break-even, low..high end, in cycles; `never` where it is infinite
/// (a stop that never pays back).
pub fn breakeven_text(be: Pair) -> String {
    let one = |x: f64| match x.is_finite() {
        true => format!("{x:.1}"),
        false => "never".into(),
    };
    format!("{}..{}", one(be.0), one(be.1))
}

/// The η of the headline tables: the set's middle point.
fn mid(p: &Prices) -> f64 {
    let e = p.etas();
    e[e.len() / 2]
}

fn intro(s: &mut String, prices: &[Prices]) {
    let _ = writeln!(
        s,
        "\n## Energy (characterized 2LAL ledger)\n\nA run's counters times per-event energies made in memory from the committed measured tables by `recant_energy::calibrate` (`pick`, `stage2`) at each stage-2 pick, TT 25 °C, low end median wire, high end p90 wire (`crates/recant-engine/src/prices.rs`). **Clocked** (the headline, 2LAL as simulated): every PE clocks one unit per class every cycle [I] and holds its 31 writable registers, and every link latch is held (`rf` hold [SIM]). **Gated** (not a bound): only the issued operations [I]; Live and Peak registers and the link latches held; NullZero registers stopped for the run with one #301 stop and restart per bit when the run is longer than the break-even (`switches_j` [I]). The clock supply loss of each line is (1 − η)·r·delivered at the set's η points (`bank_eta.tsv`). Figures [SIM on I].\n"
    );
    let _ = writeln!(
        s,
        "| Set | Label | SE own (aJ) | SE delivered (fJ) | Held bit own (aJ) | Held bit delivered (fJ) | r | η points | #301 stopped / restart / switches [I] (aJ) |\n|---|---|---|---|---|---|---|---|---|"
    );
    for p in prices {
        let etas: Vec<String> = p.etas().iter().map(|e| e.to_string()).collect();
        let _ = writeln!(
            s,
            "| {} | {} | {:.2}..{:.2} | {:.3}..{:.3} | {:.2} | {:.3} | {:.3}..{:.3} | {} | {:.3} / {:.3} / {:.0} |",
            p.name,
            p.label(),
            p.se.own.0 * 1e18,
            p.se.own.1 * 1e18,
            p.se.dlv.0 * 1e15,
            p.se.dlv.1 * 1e15,
            p.hold.own.0 * 1e18,
            p.hold.dlv.0 * 1e15,
            p.r.0,
            p.r.1,
            etas.join(", "),
            p.restart.stopped * 1e18,
            p.restart.restart * 1e18,
            p.restart.switches * 1e18
        );
    }
    let _ = writeln!(s, "\nAssumptions [I] (the sets' and the engine's):\n");
    for (a, t) in prices[0].params.assumptions.iter() {
        let _ = writeln!(s, "- `assume {a}`: {t}");
    }
    for (a, t) in assumptions() {
        let _ = writeln!(s, "- `assume {a}`: {t}");
    }
}

fn comparison(s: &mut String, cases: &[Case], p: &Prices) -> Result<(), String> {
    let _ = writeln!(
        s,
        "\n### Against Baseline A at {} ({})\n\nM = E_A / E_engine (low..high); η* = `eta_breakeven_point(fixed / E_A, dynamic / E_A)`, low..high end; run time = cycles / {} MHz beside Baseline A's cycles / 500 MHz.\n",
        p.name,
        p.label(),
        p.hz / 1e6
    );
    let _ = writeln!(
        s,
        "| Kernel | Baseline A row (nJ) | η | Clocked (nJ) | Gated (nJ) | M Clocked | M Gated | η* Clocked | η* Gated | Run time (µs) | Baseline A (µs) | Time ratio |\n|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for c in cases {
        let (k, sh) = run_of(c);
        let rows = baseline::rows_for(c.name)?;
        let t = k.cycles as f64 / p.hz;
        for &eta in p.etas() {
            let e = Mode::ALL.map(|md| Ledger::of(k, &sh, p, eta, md).total());
            if rows.is_empty() {
                let _ = writeln!(
                    s,
                    "| {} | no Baseline A row | {eta} | {} | {} | – | – | – | – | {:.1} | – | – |",
                    c.name,
                    nj(e[0]),
                    nj(e[1]),
                    t * 1e6
                );
            }
            for b in &rows {
                let st = Mode::ALL.map(|md| star(ledger::eta_star(k, &sh, p, md, b.energy)));
                let _ = writeln!(
                    s,
                    "| {} | `{}` {:.3} | {eta} | {} | {} | {} | {} | {} | {} | {:.1} | {:.3} | {:.2} |",
                    c.name,
                    b.workload,
                    b.energy * 1e9,
                    nj(e[0]),
                    nj(e[1]),
                    m(b.energy, e[0]),
                    m(b.energy, e[1]),
                    st[0],
                    st[1],
                    t * 1e6,
                    b.seconds() * 1e6,
                    t / b.seconds()
                );
            }
        }
    }
    Ok(())
}

fn run_of(c: &Case) -> (&Counters, Shape) {
    let e = &c.run.engine;
    (e.counters(), Shape::of(e.array().config()))
}

fn lines(s: &mut String, cases: &[Case], p: &Prices) {
    let eta = mid(p);
    let _ = writeln!(
        s,
        "\n### Ledger lines at {}, η = {eta} ({})\n\nThe lines sum to the totals above.\n\n| Kernel | Mode | Line | Tag | Own (nJ) | Clock loss (nJ) |\n|---|---|---|---|---|---|",
        p.name,
        p.label()
    );
    for c in cases {
        let (k, sh) = run_of(c);
        for md in Mode::ALL {
            let l = Ledger::of(k, &sh, p, eta, md);
            for x in &l.lines {
                let _ = writeln!(
                    s,
                    "| {} | {} | {} | {} | {} | {} |",
                    c.name,
                    md.name(),
                    x.name,
                    x.tag,
                    nj(x.own),
                    nj(x.loss)
                );
            }
            if let Some(be) = l.breakeven {
                let _ = writeln!(
                    s,
                    "| {} | Gated | NullZero break-even: {} cycles against {} | | | |",
                    c.name,
                    breakeven_text(be),
                    k.cycles
                );
            }
        }
    }
}

fn apart(s: &mut String, cases: &[Case], p: &Prices) -> Result<(), String> {
    let eta = mid(p);
    let bit = baseline::cmos_bit_j()?;
    let _ = writeln!(
        s,
        "\n### Stated apart, never compared with Baseline A ({}, η = {eta}; {})\n\n- CMOS side of a boundary word [I], a LOWER BOUND: {WORD_BITS} Baseline A flop-cycles ({:.3} fJ per bit, its lowest measured sequential energy per flop-cycle); no FIFO depth, control or converter. The adiabatic side is in the ledger (a port word's {PORT_SE} SE).\n- Configuration load: every image word across a port, the CMOS side [I] and a port word's SE [SIM on I]; once per configuration.\n- Ballast enable [SIM on I]: the Gated trace's `Ballast::plan` enables at the 10 MHz pick's swing (`tank_trace.rs`).\n- Front sensitivity [SIM on I]: the Clocked figure with 3 × `dec5_31` per PE-cycle and `rf_hold_p5_*` (ring + arms + sense) in place of `rf` for every register bit (`lal2_front.tsv`).\n- Not priced: {}.\n",
        p.name,
        p.label(),
        bit * 1e15,
        UNPRICED.join("; ")
    );
    let _ = writeln!(
        s,
        "| Kernel | Boundary words, CMOS side (nJ) | Configuration load (nJ) | Ballast enable (pJ) | Front sensitivity, Clocked (nJ) |\n|---|---|---|---|---|"
    );
    for c in cases {
        let (k, sh) = run_of(c);
        let a = &k.forward;
        let word = WORD_BITS as f64 * bit;
        let boundary = (a.port_in + a.port_out) as f64 * word;
        let port = p.at_eta(p.se, eta);
        let n = k.config_words as f64;
        let config = (
            n * (word + PORT_SE as f64 * port.0),
            n * (word + PORT_SE as f64 * port.1),
        );
        let trace = tank_trace::rows(c.run.engine.array().config(), Mode::Gated)?;
        let clocked = Ledger::of(k, &sh, p, eta, Mode::Clocked).total();
        let (dec, ring, hold) = (
            p.at_eta(p.dec, eta),
            p.at_eta(p.ring_p5, eta),
            p.at_eta(p.hold, eta),
        );
        let pe_cycles = (sh.pes * (k.cycles + k.backward_cycles)) as f64;
        let bits = (sh.regs() * WORD_BITS) as f64 / sh.pes as f64;
        let d = |i: fn(Pair) -> f64| pe_cycles * (3.0 * i(dec) + bits * (i(ring) - i(hold)));
        let front = (clocked.0 + d(|x| x.0), clocked.1 + d(|x| x.1));
        let _ = writeln!(
            s,
            "| {} | {:.4} | {} | {:.3} | {} |",
            c.name,
            boundary * 1e9,
            nj(config),
            trace.enable_j() * 1e12,
            nj(front)
        );
    }
    Ok(())
}

fn tank(s: &mut String, cases: &[Case], p: &Prices) -> Result<(), String> {
    let _ = writeln!(
        s,
        "\n## Tank-load trace\n\nPer cycle, each operation's SE spread over its latency ticks on phases 0–7 (a move over its words, one word per tick), the held bits one stage per phase, whole stages × the #18 bank model's carrying stage; a cycle's data load is its highest phase, the ballast `Ballast::plan(Some(BALLAST), …)` (`tank_trace.rs`; `recant-engine-report --tank-trace KERNEL OUT.tsv` writes the per-cycle TSV). C_REF = {:.0} pF (`recant_spice::bank::C_REF`).\n\n| Kernel | Mode | Cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Peak / C_REF |\n|---|---|---|---|---|---|---|",
        C_REF * 1e12
    );
    let mut stage = None;
    for c in cases {
        for md in Mode::ALL {
            let t = tank_trace::rows(c.run.engine.array().config(), md)?;
            let _ = writeln!(
                s,
                "| {} | {} | {} | {:.2} | {:.2} | {} | {:.3} |",
                c.name,
                md.name(),
                t.rows.len(),
                t.peak_f() * 1e12,
                t.mean_f() * 1e12,
                t.bits,
                t.peak_f() / C_REF
            );
            stage = Some(t.stage);
        }
    }
    let st = stage.ok_or("no kernel")?;
    let v2 = p.vdd * p.vdd;
    let _ = writeln!(
        s,
        "\nThe carrying stage `Stage::of_data().c` = {:.3} fF (the bank model's wire and gate load). The C_eq the #20 decks' delivered energy implies at {} ({} V), 2·delivered/V², not reconciled with it: {:.2}..{:.2} fF per SE (prefix slice), {:.2} fF per held-bit stage (`rf` row over its {PHASES} stages).",
        st.c * 1e15,
        p.name,
        p.vdd,
        2.0 * p.se.dlv.0 / v2 * 1e15,
        2.0 * p.se.dlv.1 / v2 * 1e15,
        2.0 * p.hold.dlv.0 / PHASES as f64 / v2 * 1e15
    );
    Ok(())
}

/// The energy and tank sections of MODEL.md for `cases`.
pub fn sections(s: &mut String, cases: &[Case], prices: &[Prices]) -> Result<(), String> {
    let head = prices.first().ok_or("no stage-2 pick")?;
    intro(s, prices);
    for p in prices {
        comparison(s, cases, p)?;
    }
    lines(s, cases, head);
    apart(s, cases, head)?;
    tank(s, cases, head)
}
