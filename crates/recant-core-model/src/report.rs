//! A workload's energy against Baseline A's measured run of the same
//! workload, as markdown. Every figure is computed here from the run's
//! counts, the prices and Baseline A's row; every figure carries its
//! stage-2 set's label.
//!
//! The per-run ratio M is the product of two separate figures, both
//! stated: **instructions per workload** (PISA-T against RV32: the
//! compiler's code, not the core) and **core energy per instruction**
//! (the core). The **break-even code ratio** is Baseline A's energy per
//! instruction over the core's: Recant wins a workload when its code is
//! fewer than that many times Baseline A's instructions.
//!
//! A run with a read-only region (#392, [`crate::mem::Rom`]) has a **ROM
//! break-even** too: the largest ROM word-read energy at which the core
//! figure with its ROM reads added still has M ≥ 1. It is computed, never
//! assumed: no simulation of a ROM read exists, and the set's `memory`
//! class [I] is an upper bound.

use recant_energy::calibrate::Pair;

use crate::energy::{Baseline, Gating, Hold, Ledger, Prices};
use crate::events::{Bits, Events, IF_LATCH_BITS, STAGE_LATCH_BITS};
use crate::stop::Stopped;
use crate::uop::Class;

/// What a workload ran on the core.
pub struct Workload<'a> {
    /// The workload's name (Baseline A's row).
    pub name: &'a str,
    /// How the run is laid out.
    pub how: &'a str,
    /// The workload runs it holds.
    pub runs: f64,
    /// The workload's units per run (e.g. 52 bytes) and their name.
    pub units: (f64, &'a str),
    /// The core's events.
    pub events: &'a Events,
    /// The bits it holds.
    pub bits: Bits,
}

/// The core's figures at one price set, η, gating and hold, against
/// Baseline A (joules; ratios low to high).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// Core energy per workload run.
    pub run: Pair,
    /// Core energy per PISA-T instruction.
    pub per_instr: Pair,
    /// Core energy per cycle.
    pub per_cycle: Pair,
    /// M per run: Baseline A's energy per run over the core's.
    pub m_run: Pair,
    /// Baseline A's energy per instruction over the core's.
    pub break_even: Pair,
}

fn per(x: Pair, n: f64) -> Pair {
    (x.0 / n, x.1 / n)
}

/// `c` over the range `x`, low (over the high end) to high.
fn over(c: f64, x: Pair) -> Pair {
    (c / x.1, c / x.0)
}

impl Workload<'_> {
    /// PISA-T instructions per workload run.
    pub fn instrs_per_run(&self) -> f64 {
        self.events.retired as f64 / self.runs
    }

    /// The barrel's use: issue slots used, in threads of N.
    pub fn use_threads(&self) -> f64 {
        let e = self.events;
        e.retired as f64 * self.bits.contexts as f64 / e.cycles as f64
    }

    /// ROM word reads (MXORs from the read-only region) per workload run.
    pub fn rom_reads_per_run(&self) -> f64 {
        self.events.rom_reads as f64 / self.runs
    }

    /// The largest ROM word-read energy (J) at which `row`'s core energy
    /// per run with its ROM reads added still has M ≥ 1 against `b`:
    /// Baseline A's energy per run less the core's, per ROM read, low (from
    /// the core's high end) to high. Negative where the core alone loses;
    /// `None` when the run reads no ROM.
    pub fn rom_break_even(&self, b: &Baseline, row: &Row) -> Option<Pair> {
        let n = self.rom_reads_per_run();
        (n > 0.0).then(|| ((b.energy - row.run.1) / n, (b.energy - row.run.0) / n))
    }

    /// M per run of `row` against `b` with its ROM reads added at `read`
    /// joules each (each end of the core with the same end of `read`).
    pub fn m_with_rom(&self, b: &Baseline, row: &Row, read: Pair) -> Pair {
        let n = self.rom_reads_per_run();
        over(b.energy, (row.run.0 + n * read.0, row.run.1 + n * read.1))
    }

    /// The figures at `p`, `eta`, `g` and `h`.
    pub fn row(&self, b: &Baseline, p: &Prices, eta: f64, g: Gating, h: Hold) -> Row {
        let e = self.events;
        let core = Ledger::of(e, &self.bits, p, eta, g, h).core();
        let per_instr = per(core, e.retired as f64);
        Row {
            run: per(core, self.runs),
            per_instr,
            per_cycle: per(core, e.cycles as f64),
            m_run: over(b.energy, per(core, self.runs)),
            break_even: over(b.per_instr(), per_instr),
        }
    }

    /// The same code on a full barrel (every slot issues, every context
    /// held): CPI 1, or with dual issue the run's instructions per slot.
    pub fn full_barrel(&self, b: &Baseline, p: &Prices, eta: f64) -> Row {
        let k = self.events.per_slot();
        let per_instr = Ledger::full_barrel_per_slot(&self.bits, p, eta, k);
        let n = self.instrs_per_run();
        let run = (per_instr.0 * n, per_instr.1 * n);
        Row {
            run,
            per_instr,
            per_cycle: (per_instr.0 * k, per_instr.1 * k),
            m_run: over(b.energy, run),
            break_even: over(b.per_instr(), per_instr),
        }
    }
}

fn r(x: Pair, scale: f64, places: usize) -> String {
    format!("{:.p$}–{:.p$}", x.0 * scale, x.1 * scale, p = places)
}

/// The run's code and counts, and Baseline A's run.
fn head(w: &Workload, b: &Baseline) -> String {
    let e = w.events;
    let units = w.runs * w.units.0;
    let mix: Vec<String> = Class::ALL
        .iter()
        .filter(|c| e.passes[c.index()] > 0)
        .map(|c| format!("{c:?} {:.0}", e.passes[c.index()] as f64 / units))
        .collect();
    format!(
        "#### {} ({})\n\n\
         - **Instructions per workload:** {:.0} PISA-T against Baseline A's {:.0} RV32 ({:.2}×). \
         Per {}: {:.0} PISA-T, by class {}; {:.0} EXCH/MXOR per {}.\n\
         - **Core run:** {} cycles, {} instructions retired for {} run(s); barrel use {:.2} of {} threads \
         (issue slots used); live contexts {:.2} on average; aggregate CPI {:.2}.\n\
         - **Bits:** core {} held every cycle ({} contexts × {} + {} stage-latch bits); data banks {} (the words \
         the run reaches); IMEM {} (one copy; taken as an unclocked ROM, not held).\n{}{}\
         - **Baseline A** (the PicoRV32 netlist: decoder and control included, no memory): {:.3} nJ, {} cycles, \
         {} instructions per run at {} MHz (CPI {:.2}): {:.2} pJ per instruction.\n\n",
        w.name,
        w.how,
        w.instrs_per_run(),
        b.retired,
        w.instrs_per_run() / b.retired,
        w.units.1,
        e.retired as f64 / units,
        mix.join(", "),
        e.mem_accesses as f64 / units,
        w.units.1,
        e.cycles,
        e.retired,
        w.runs,
        w.use_threads(),
        w.bits.contexts,
        e.live_contexts as f64 / e.cycles as f64,
        e.cycles as f64 / e.retired as f64,
        w.bits.core(),
        w.bits.contexts,
        w.bits.context,
        w.bits.latches,
        w.bits.mem,
        w.bits.imem,
        dual_line(w),
        rom_line(w),
        b.energy * 1e9,
        b.cycles,
        b.retired,
        b.hz / 1e6,
        b.cpi(),
        b.per_instr() * 1e12,
    )
}

/// The figures at one price set.
fn pick(w: &Workload, b: &Baseline, p: &Prices) -> String {
    let e = w.events;
    let t = e.cycles as f64 / p.hz;
    let ta = b.cycles / b.hz;
    let mut s = format!(
        "**{}** ({}). Run time: {:.1} ms for the run(s) at {} MHz against Baseline A's {:.1} µs per run \
         ({:.0}× slower per run).\n\n\
         | η | datapath | contexts held | core nJ per run | M per run | core pJ per PISA-T instruction | \
         break-even code ratio | core pJ per cycle |\n|---|---|---|---|---|---|---|---|\n",
        p.name,
        p.label(),
        t * 1e3,
        p.hz / 1e6,
        ta * 1e6,
        t / w.runs / ta,
    );
    let cases = [
        (Gating::Clocked, Hold::All, "clocked", "all N"),
        (Gating::Ideal, Hold::All, "ideal", "all N"),
        (Gating::Ideal, Hold::Live, "ideal", "live only"),
        (
            Gating::Clocked,
            Hold::Stopped,
            "clocked",
            "idle stopped (#301)",
        ),
    ];
    for &eta in p.etas() {
        for (g, h, gn, hn) in cases {
            let x = w.row(b, p, eta, g, h);
            s += &format!(
                "| {eta} | {gn} | {hn} | {} | {} | {} | {}× | {} |\n",
                r(x.run, 1e9, 1),
                r(x.m_run, 1.0, 3),
                r(x.per_instr, 1e12, 2),
                r(x.break_even, 1.0, 1),
                r(x.per_cycle, 1e12, 2),
            );
        }
        let f = w.full_barrel(b, p, eta);
        s += &format!(
            "| {eta} | clocked | all N, full barrel (CPI {}) | {} | {} | {} | {}× | {} |\n",
            match e.bundles {
                0 => "1".to_string(),
                _ => format!("{:.3}", 1.0 / e.per_slot()),
            },
            r(f.run, 1e9, 1),
            r(f.m_run, 1.0, 3),
            r(f.per_instr, 1e12, 2),
            r(f.break_even, 1.0, 1),
            r(f.per_cycle, 1e12, 2),
        );
    }
    s += &stopped(w, p);
    s += "\nNot in the core figure and not compared with Baseline A (clocked, all contexts held), nJ per run:\n\n\
          | η | data banks held | [I] MEM accesses | [I] IMEM reads (IF) | IMEM if held | ID PC add (share of core) |\n\
          |---|---|---|---|---|---|\n";
    for &eta in p.etas() {
        let l = Ledger::of(e, &w.bits, p, eta, Gating::Clocked, Hold::All);
        let core = l.core();
        s += &format!(
            "| {eta} | {} | {} | {} | {} | {} ({}%) |\n",
            r(per(l.hold_mem, w.runs), 1e9, 1),
            r(per(l.memory, w.runs), 1e9, 1),
            r(per(l.imem_reads, w.runs), 1e9, 1),
            r(per(l.imem_hold, w.runs), 1e9, 1),
            r(per(l.pc_add, w.runs), 1e9, 1),
            r((l.pc_add.0 / core.0, l.pc_add.1 / core.1), 100.0, 1),
        );
    }
    if w.rom_reads_per_run() > 0.0 {
        s += "\nROM word reads (the read-only region, its place in the data memory [I]; its words not held, its \
              leakage left out: no figure exists) at the [I] memory class (an upper bound), nJ per run:";
        for &eta in p.etas() {
            let l = Ledger::of(e, &w.bits, p, eta, Gating::Clocked, Hold::All);
            s += &format!(" η {eta}: {};", r(per(l.rom_reads, w.runs), 1e9, 2));
        }
        s += "\n";
    }
    s + "\n"
}

/// The head's line on dual issue, if the core has a second lane.
fn dual_line(w: &Workload) -> String {
    let e = w.events;
    match w.bits.lane2 > 0 {
        true => format!(
            "- **Dual issue** (#404): {} bundles, pairing rate {:.3} (the share of instructions issued in a \
             bundle), {:.3} instructions per issue slot; {} second words fetched and not issued. The core's bits \
             include the second lane's {} [I] (its latches, the register file's extra ports, the bundle check), and \
             the clocked datapath both lanes' EX every cycle [I].\n",
            e.bundles,
            e.pairing_rate(),
            e.per_slot(),
            e.unpaired,
            w.bits.lane2,
        ),
        false => String::new(),
    }
}

/// The head's line on the read-only region, if the run reads one.
fn rom_line(w: &Workload) -> String {
    let n = w.rom_reads_per_run();
    match n > 0.0 {
        true => format!(
            "- **Read-only region** (#392; its place in the data memory [I]): {n:.0} ROM word reads per run, \
             not in the EXCH/MXOR count; its words are not held bits; each read at the [I] memory class, apart; \
             its leakage left out (no figure exists).\n"
        ),
        false => String::new(),
    }
}

/// The released intervals the `idle stopped` row stops for at `p`, as the
/// ledger used them.
fn stopped(w: &Workload, p: &Prices) -> String {
    let e = w.events;
    let d = &p.restart;
    let all = e.released_intervals().count();
    let released: u64 = e.released_intervals().sum();
    let idle = e.cycles * w.bits.contexts - e.live_contexts;
    let mut s = format!(
        "\nIdle contexts stopped (#301 at TT 25 °C, one held bit's ring as one {}-stage domain [I]): of {idle} idle \
         context-cycles, {released} in {all} intervals have their state released (no thread loaded, or the result \
         taken); only those can stop. #301's own break-even (no bank loss) is {:.1} cycles; the row's, with the held \
         bit's clock loss saved too:\n\n\
         | η | break-even, cycles | intervals stopped | context-cycles stopped | stop charge nJ per run \
         (switches [I]) |\n|---|---|---|---|---|\n",
        d.stages,
        d.breakeven_own(),
    );
    for &eta in p.etas() {
        let l = Ledger::of(e, &w.bits, p, eta, Gating::Clocked, Hold::Stopped);
        let Some((lo, hi)) = l.stopped else { continue };
        let charge = |x: Stopped| (x.stops.stops * w.bits.context) as f64 * d.charge() / w.runs;
        s += &format!(
            "| {eta} | {:.1}–{:.1} | {}–{} | {}–{} | {} |\n",
            hi.breakeven,
            lo.breakeven,
            lo.stops.stops,
            hi.stops.stops,
            lo.stops.cycles,
            hi.stops.cycles,
            r((charge(lo), charge(hi)), 1e9, 3),
        );
    }
    s
}

/// The report of `w` at every price set in `prices`, against `b`.
pub fn markdown(w: &Workload, b: &Baseline, prices: &[Prices]) -> String {
    let mut s = head(w, b);
    for p in prices {
        s += &pick(w, b, p);
    }
    s
}

/// What a dual-issue run's figures assume beyond [`assumptions`]: each
/// second-lane figure is [I].
pub fn dual_assumptions() -> String {
    String::from(
        "**[I] assumptions of dual issue (#404):**\n\
         - the second lane's held bits (`events::second_lane_bits`): its stage latches as wide as the first lane's; \
         the register file's 3 extra read and 2 extra write ports, each a 32-bit data latch and a word-line decode \
         of the stored registers; the bundle check, 12 register-index compares and 12 class flags; no simulation \
         of any of them exists, and the first lane's ports and ID logic are not priced, so the second lane is \
         priced more fully than the first;\n\
         - the second EX datapath, a copy of the first, clocked every cycle as 2LAL clocks every stage \
         (`clocked`), its pass at the first lane's [SIM on I] price;\n\
         - structural limits: one data-memory access per bundle (one bank port), BR writers, horizons, HALT and \
         illegal words alone;\n\
         - IF reads two IMEM words per slot; a second word that does not issue is never decoded and its latch is \
         cleared by the read's own un-read; its IMEM read is counted with the [I] IMEM reads, apart.\n",
    )
}

/// What every figure of the report leaves out or assumes.
pub fn assumptions(prices: &[Prices]) -> String {
    let mut s = String::from(
        "**Left out of the core figure (each favours Recant):** IF (the IMEM read), ID decode and its PC add, \
         the WB un-fetch logic and the control logic; Baseline A's figure includes its decoder and control.\n\n\
         **[I] assumptions of the model:**\n",
    );
    s += &format!(
        "- latch widths: IF/ID {IF_LATCH_BITS} bits (word, PC), each later stage {STAGE_LATCH_BITS} bits \
         (word, PC, three operand copies, two results);\n\
         - IMEM is an unclocked ROM (its words are not held bits);\n\
         - each barrel thread has a private data bank (a modelling choice, not a #2 decision);\n\
         - a MEM access and an IMEM read cost the stage-2 `memory` class (K·E_CMOS, an upper bound);\n\
         - a read-only data region, in a run that has one (#392): its place in the data memory; its words are \
         not held bits (an unclocked ROM, as IMEM); each read costs the `memory` class (K·E_CMOS, an upper \
         bound); its leakage is left out (no figure exists);\n\
         - `idle stopped`: only an idle context whose state is released (no thread loaded, or its result taken \
         by the host) stops; with its state kept its bits are rings that keep running, as in the clocked row; one \
         held bit's ring is one #301 domain (8 stages), its switches' gate energy per stop [I] (their resistance, \
         leakage and control left out), the stored energy returned at the stop and taken back at the restart not \
         charged; the ring's rewrite at the restart is the host's load, not priced.\n"
    );
    if let Some(p) = prices.first() {
        s += &format!("\n**[I] assumptions of the stage-2 set ({}):**\n", p.name);
        for (name, text) in &p.params.assumptions {
            s += &format!("- `{name}`: {text}\n");
        }
    }
    s
}
