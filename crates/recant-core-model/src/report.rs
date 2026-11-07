//! A workload's energy against Baseline A's measured run of the same
//! workload, as markdown: per workload (run), per instruction and per
//! cycle, each with its CPI and throughput named (#23's units). Every
//! figure carries its stage-2 set's label.

use crate::energy::{Baseline, Gating, Ledger, Prices};
use crate::events::Events;

/// What a workload ran on the core.
pub struct Workload<'a> {
    /// The workload's name (Baseline A's row).
    pub name: &'a str,
    /// What the run is: how many runs of the workload it holds, and how.
    pub how: &'a str,
    /// The workload runs it holds.
    pub runs: f64,
    /// The core's events.
    pub events: &'a Events,
    /// Bits the core holds every cycle.
    pub core_bits: u64,
    /// Data-bank bits held every cycle.
    pub mem_bits: u64,
}

fn pj(x: (f64, f64)) -> String {
    format!("{:.2}–{:.2}", x.0 * 1e12, x.1 * 1e12)
}

fn nj(x: (f64, f64)) -> String {
    format!("{:.3}–{:.3}", x.0 * 1e9, x.1 * 1e9)
}

/// CMOS energy `c` over the model's range `x`: M low (over the high end)
/// to high.
fn m(c: f64, x: (f64, f64)) -> String {
    format!("{:.3}–{:.3}", c / x.1, c / x.0)
}

fn per(x: (f64, f64), n: f64) -> (f64, f64) {
    (x.0 / n, x.1 / n)
}

/// The report of `w` at every price set in `prices`, against `b`.
pub fn markdown(w: &Workload, b: &Baseline, prices: &[Prices]) -> String {
    let e = w.events;
    let cpi = e.cycles as f64 / e.retired as f64;
    let mut s = format!(
        "#### {} ({})\n\nCore: {} cycles, {} instructions retired per {} run(s); aggregate CPI {:.2}; \
         held bits {} (core: N contexts and the stage latches) + {} (data banks: the words the run reaches); {} MEM accesses ({} ticks), {} IMEM fetches, {} un-fetches from carried bits.\n\
         Baseline A: {:.3} nJ, {} cycles, {} instructions per run at {} MHz (CPI {:.2}): {:.2} pJ per instruction, {:.3} pJ per cycle.\n\n",
        w.name,
        w.how,
        e.cycles,
        e.retired,
        w.runs,
        cpi,
        w.core_bits,
        w.mem_bits,
        e.mem_accesses,
        e.mem_ticks,
        e.fetches,
        e.unfetch_carried,
        b.energy * 1e9,
        b.cycles,
        b.retired,
        b.hz / 1e6,
        b.cpi(),
        b.per_instr() * 1e12,
        b.per_cycle() * 1e12,
    );
    for p in prices {
        let mhz = p.hz / 1e6;
        let per_s = e.retired as f64 / e.cycles as f64 * p.hz;
        s += &format!(
            "**{}** ({}; {mhz} MHz: {:.2} M instructions/s against Baseline A's {:.1} MIPS)\n\n\
             | η | gating | nJ per run: core | + data banks | + [I] MEM class | pJ per instruction (core) | pJ per cycle (core) | M per run (core) | M per instruction (PISA-T vs RV32) | M per cycle |\n\
             |---|---|---|---|---|---|---|---|---|---|\n",
            p.name,
            p.label(),
            per_s / 1e6,
            b.hz / b.cpi() / 1e6,
        );
        for &eta in p.etas() {
            for g in [Gating::Clocked, Gating::Ideal] {
                let l = Ledger::of(e, w.core_bits, w.mem_bits, p, eta, g);
                let run = per(l.core(), w.runs);
                let instr = per(l.core(), e.retired as f64);
                let cyc = per(l.core(), e.cycles as f64);
                s += &format!(
                    "| {eta} | {g:?} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                    nj(run),
                    nj(per(l.with_banks(), w.runs)),
                    nj(per(l.total(), w.runs)),
                    pj(instr),
                    pj(cyc),
                    m(b.energy, run),
                    m(b.per_instr(), instr),
                    m(b.per_cycle(), cyc),
                );
            }
        }
        s += "\n";
    }
    s
}
