//! The comparisons the gate report (#23) quotes, computed from the same
//! tables and composition as the stage-2 sets ([`crate::calibrate`]):
//! `recant-calibrate CRATE_DIR --headline` prints them. Each one states its
//! unit, because the units differ:
//!
//! 1. per clock cycle, whole core: one Recant-Core step (E_cell plus the
//!    clock loss (1 − η)·D) against Baseline A's energy per cycle;
//! 2. per instruction: the same step against Baseline A's energy per
//!    retired instruction, a ratio driven by PicoRV32's cycles per
//!    instruction;
//! 3. throughput and corner: steps per second against Baseline A's
//!    instructions per second, and the SS 125 °C factor;
//! 4. datapath only: the step's adder part (with its share of the clock
//!    loss) against Baseline A's Combinational power group, per cycle and
//!    per instruction.
//!
//! The step's ends: low with every input low, high with every input high
//! (the stage-2 sets' rule); a multiplier M is a CMOS energy over a step's,
//! low with the low CMOS end over the high step end.

use crate::calibrate::{Inputs, PICKS, Pair, TYPICAL, pick};

/// One step at η: (low, high), joules.
fn step(e: Pair, d: Pair, eta: f64) -> Pair {
    (e.0 + (1.0 - eta) * d.0, e.1 + (1.0 - eta) * d.1)
}

/// CMOS energy `c` over step `s`: M (low, high).
fn m(c: Pair, s: Pair) -> Pair {
    (c.0 / s.1, c.1 / s.0)
}

fn span(xs: &[f64]) -> Pair {
    let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
    (lo, xs.iter().copied().fold(f64::NEG_INFINITY, f64::max))
}

fn median(xs: &[f64]) -> f64 {
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    match v.len() % 2 {
        1 => v[v.len() / 2],
        _ => (v[v.len() / 2 - 1] + v[v.len() / 2]) / 2.0,
    }
}

fn r2(x: Pair, scale: f64) -> String {
    format!("{:.2}–{:.2}", x.0 * scale, x.1 * scale)
}

fn r1(x: Pair) -> String {
    format!("{:.1}–{:.1}", x.0, x.1)
}

/// The comparisons at every pick, as markdown.
pub fn headline(i: &Inputs) -> Result<String, String> {
    let rows = i.baseline.select(&[])?;
    let mut per_cycle = Vec::new();
    let mut per_instr = Vec::new();
    let mut cpi = Vec::new();
    let mut comb = Vec::new();
    let mut top = ("", 0.0);
    for r in &rows {
        let (e, cyc, ret) = (
            r.num("energy_nj")? * 1e-9,
            r.num("cycles")?,
            r.num("retired")?,
        );
        per_cycle.push(e / cyc);
        per_instr.push(e / ret);
        cpi.push(cyc / ret);
        if let Ok(c) = r.num("combinational_nj") {
            comb.push((c * 1e-9 / cyc, c * 1e-9 / ret, r.cell("workload")?));
        }
        if r.num("pj_per_instr")? > top.1 {
            top = (r.cell("workload")?, r.num("pj_per_instr")?);
        }
    }
    let clock = i.baseline.named_num("clock_hz")?;
    let (cyc, ins, cpi) = (span(&per_cycle), span(&per_instr), span(&cpi));
    let mid = median(&per_instr);
    let comb_cyc = span(&comb.iter().map(|c| c.0).collect::<Vec<_>>());
    let comb_ins = span(&comb.iter().map(|c| c.1).collect::<Vec<_>>());
    let mut s = format!(
        "Baseline A ({} workloads, gated PicoRV32 at {:.0} MHz): {} pJ per cycle, {} pJ per instruction \
         (median {:.2} pJ; the highest is {}), {:.1}–{:.1} cycles per instruction, so {:.0}–{:.0} MIPS. \
         Combinational group ({} timed workloads): {} pJ per cycle, {} pJ per instruction.\n",
        rows.len(),
        clock / 1e6,
        r2(cyc, 1e12),
        r2(ins, 1e12),
        mid * 1e12,
        top.0,
        cpi.0,
        cpi.1,
        clock / cpi.1 / 1e6,
        clock / cpi.0 / 1e6,
        comb.len(),
        r2(comb_cyc, 1e12),
        r2(comb_ins, 1e12),
    );
    for (hz, name, _) in PICKS {
        let p = pick(i, hz, TYPICAL)?;
        s += &format!(
            "\n**{name}** ({:.0} M steps/s against {:.0}–{:.0} MIPS; TT 25 °C only, SS 125 °C: E_cell {:.1}–{:.1}×)\n\n\
             | η | step (pJ) | 1. per cycle M | 2. per instruction M (median workload) | 4. datapath part (pJ) | 4. datapath M per cycle / per instruction |\n\
             |---|---|---|---|---|---|\n",
            hz / 1e6,
            clock / cpi.1 / 1e6,
            clock / cpi.0 / 1e6,
            p.hot.0,
            p.hot.1,
        );
        for eta in [p.eta[0], p.eta[2]] {
            let st = step(p.e_cell, p.d, eta);
            let dp = step(p.e_dp, (p.r.0 * p.dlv_dp.0, p.r.1 * p.dlv_dp.1), eta);
            s += &format!(
                "| {eta} | {} | {} | {} ({}) | {} | {} / {} |\n",
                r2(st, 1e12),
                r1(m(cyc, st)),
                r1(m(ins, st)),
                r1(m((mid, mid), st)),
                r2(dp, 1e12),
                r1(m(comb_cyc, dp)),
                r1(m(comb_ins, dp)),
            );
        }
    }
    Ok(s)
}
