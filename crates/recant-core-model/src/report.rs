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

use recant_energy::WORD_BITS;
use recant_energy::calibrate::Pair;

use crate::energy::{Baseline, Gating, Hold, Ledger, Prices};
use crate::events::{
    BUNDLE_COMPARES, BUNDLE_FLAGS, Bits, Events, IF_LATCH_BITS, SECOND_LANE_PORTS, STAGE_LATCH_BITS,
};
use crate::front::{ASSUMPTIONS as FRONT, Isa, READ_SE};
use crate::stop::Stopped;
use crate::uop::Class;

/// The columns of [`Workload::restated`].
pub const RESTATED: [&str; 10] = [
    "as run",
    "idle stopped",
    "full barrel",
    "no thread select: as run",
    "no thread select: idle stopped",
    "no thread select: full barrel",
    "context share stopped: idle stopped",
    "read gates: as run",
    "read gates: idle stopped",
    "read gates: full barrel",
];

/// The head of the restated table: η, then [`restated_cells`]' columns.
pub const RESTATED_HEAD: &str = "| η | as run (clocked, all N) | idle stopped (#301) | full barrel | no thread \
     select [I]: as run / idle stopped / full barrel | context share stopped [I]: idle stopped | read gates, upper \
     side [I]: as run / idle stopped / full barrel |\n|---|---|---|---|---|---|---|\n";

/// The restated table's cells of `w` at `p` and `eta` after the η: M current →
/// restated, then the sensitivities, each low to high to 3 places.
pub fn restated_cells(w: &Workload, b: &Baseline, p: &Prices, eta: f64) -> String {
    let (c, x) = (w.current(b, p, eta), w.restated(b, p, eta));
    let m = |i: usize| format!("{} → {}", r(c[i], 1.0, 3), r(x[i], 1.0, 3));
    let v = |i: usize| r(x[i], 1.0, 3);
    format!(
        "{} | {} | {} | {} / {} / {} | {} | {} / {} / {} |",
        m(0),
        m(1),
        m(2),
        v(3),
        v(4),
        v(5),
        v(6),
        v(7),
        v(8),
        v(9),
    )
}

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
        if e.cycles == 0 {
            return 0.0;
        }
        e.retired.saturating_sub(e.bundles) as f64 * self.bits.contexts as f64 / e.cycles as f64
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
        self.figures(b, Ledger::of(self.events, &self.bits, p, eta, g, h).core())
    }

    /// The restated figures (#410): the core with the front end priced [I].
    pub fn row_restated(&self, b: &Baseline, p: &Prices, eta: f64, g: Gating, h: Hold) -> Row {
        let l = Ledger::of(self.events, &self.bits, p, eta, g, h);
        self.figures(b, l.core_restated())
    }

    /// Operand reads and uncomputes per instruction retired.
    pub fn reads_per_instr(&self) -> f64 {
        let e = self.events;
        (e.id_reads + e.wb_uncomputes) as f64 / e.retired as f64
    }

    /// The restated full barrel (#410): its slot's clocked cycle with the
    /// front end, and the run's reads per instruction.
    pub fn full_barrel_restated(&self, b: &Baseline, p: &Prices, eta: f64) -> Row {
        let k = self.events.per_slot();
        let r = self.reads_per_instr();
        let per_instr = Ledger::full_barrel_restated(&self.bits, p, eta, k, r);
        self.barrel(b, per_instr, k)
    }

    /// #413's rows at `p` and `eta`: the core figure with the second lane
    /// priced the first lane's way ([`Ledger::core_lane2`]), as run
    /// (clocked, all N), idle stopped and with a full barrel. Single issue:
    /// the core figure's.
    pub fn rows_lane2(&self, b: &Baseline, p: &Prices, eta: f64) -> [Row; 3] {
        let row = |h| {
            let l = Ledger::of(self.events, &self.bits, p, eta, Gating::Clocked, h);
            self.figures(b, l.core_lane2())
        };
        let k = self.events.per_slot();
        let barrel = Ledger::full_barrel_lane2(&self.bits, p, eta, k);
        [
            row(Hold::All),
            row(Hold::Stopped),
            self.barrel(b, barrel, k),
        ]
    }

    /// M per run at `p` and `eta`: as run (clocked, all N), idle stopped
    /// and with a full barrel, the core figure.
    pub fn current(&self, b: &Baseline, p: &Prices, eta: f64) -> [Pair; 3] {
        [
            self.row(b, p, eta, Gating::Clocked, Hold::All).m_run,
            self.row(b, p, eta, Gating::Clocked, Hold::Stopped).m_run,
            self.full_barrel(b, p, eta).m_run,
        ]
    }

    /// M per run at `p` and `eta` restated (#410), by [`RESTATED`]: as run,
    /// idle stopped and with a full barrel; then the sensitivities [I]:
    /// the same without the thread select (each port its decoder only, the
    /// largest count); idle stopped with the front end's per-context share
    /// stopped too; and the further read stages' gate load, the upper side,
    /// as run, idle stopped and with a full barrel.
    pub fn restated(&self, b: &Baseline, p: &Prices, eta: f64) -> [Pair; 10] {
        let bare = Workload {
            bits: Bits {
                front: self.bits.front.without_thread_select(),
                ..self.bits
            },
            ..*self
        };
        let m = |w: &Workload| {
            [
                w.row_restated(b, p, eta, Gating::Clocked, Hold::All).m_run,
                w.row_restated(b, p, eta, Gating::Clocked, Hold::Stopped)
                    .m_run,
                w.full_barrel_restated(b, p, eta).m_run,
            ]
        };
        let (x, y) = (m(self), m(&bare));
        let l = |h| Ledger::of(self.events, &self.bits, p, eta, Gating::Clocked, h);
        let (all, stopped) = (l(Hold::All), l(Hold::Stopped));
        let m = |core: Pair| self.figures(b, core).m_run;
        let (k, r) = (self.events.per_slot(), self.reads_per_instr());
        let gates = Ledger::full_barrel_read_gates(&self.bits, p, eta, k, r);
        [
            x[0],
            x[1],
            x[2],
            y[0],
            y[1],
            y[2],
            m(stopped.core_context_share_stopped()),
            m(all.core_read_gates()),
            m(stopped.core_read_gates()),
            self.barrel(b, gates, k).m_run,
        ]
    }

    /// The figures of a run whose core energy is `core`.
    fn figures(&self, b: &Baseline, core: Pair) -> Row {
        let e = self.events;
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
        self.barrel(b, Ledger::full_barrel_per_slot(&self.bits, p, eta, k), k)
    }

    /// A full barrel's figures at `per_instr` and `k` instructions per slot.
    fn barrel(&self, b: &Baseline, per_instr: Pair, k: f64) -> Row {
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
         - **Baseline A** (the PicoRV32 netlist: decoder, register-file access and control included, no memory): {:.3} nJ, {} cycles, \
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
         ({:.0}× slower per run).{merged}\n\n\
         | η | datapath | contexts held | core nJ per run | M per run | core pJ per PISA-T instruction | \
         break-even code ratio | core pJ per cycle |\n|---|---|---|---|---|---|---|---|\n",
        p.name,
        p.label(),
        t * 1e3,
        p.hz / 1e6,
        ta * 1e6,
        t / w.runs / ta,
        merged = match w.bits.lane2 {
            0 => String::new(),
            n => format!(
                " With dual issue these rows are #404's core figure as merged (the second lane's {n} held bits \
                 [I]); #413's, the second lane priced the first lane's way, is `Workload::rows_lane2`."
            ),
        },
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
    s += &restated(w, b, p);
    s += &stopped(w, p);
    s += &format!(
        "\nNot in the core figure (clocked, all contexts held), nJ per run; none compared with Baseline A but the PC \
         add, which the restated M prices per cycle and compares:\n\n\
         | η | data banks held | [{}] MEM accesses | [I] IMEM reads (IF) | IMEM if held | ID PC add per decode (share of core) |\n\
         |---|---|---|---|---|---|\n",
        p.memory_tag.name()
    );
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
        s += &format!(
            "\nROM word reads (the read-only region, its place in the data memory [I]; its words not held, its \
             leakage left out: no figure exists) at the [{}] memory class (standing in [I] for a ROM read), nJ per run:",
            p.memory_tag.name()
        );
        for &eta in p.etas() {
            let l = Ledger::of(e, &w.bits, p, eta, Gating::Clocked, Hold::All);
            s += &format!(" η {eta}: {};", r(per(l.rom_reads, w.runs), 1e9, 2));
        }
        s += "\n";
    }
    s + "\n"
}

/// The restated M beside the current (#410), and the front end's lines.
fn restated(w: &Workload, b: &Baseline, p: &Prices) -> String {
    let f = w.bits.front;
    let mut s = format!(
        "\n**Restated (#410): core only, with MEM, IMEM and the banks apart as before, and the front end now \
         priced [I]**: ID ({} logic stages (SE) per cycle and one PC-add pass), the register file's ports ({} SE \
         per cycle, of them {} the barrel's thread select, and {} SE per operand read or uncompute) and the \
         control logic ({} SE of re-decodes and {} held bits){}. Counts derived from the ISA and the shape, gate \
         structures [I]; an SE priced as the #20 prefix slice per stage, a held bit as the #20 rf row (PR #294). \
         With idle contexts stopped the front end stays clocked: its shared parts serve the whole barrel, and its \
         per-context share (the thread-select rows, the stop codes) is kept clocked too, against Recant. \
         M per run, core figure{merged} → restated; then the sensitivities [I]: without the thread select (ports at \
         their decoders only); idle stopped with the per-context share stopped with its contexts; and the 4 \
         further read stages per stored bit (9 with dual issue) as gate load on the ring nodes, the upper side \
         (the hold's one sense stage per stored bit, an overcount the other way, is not taken off):\n\n{}",
        f.id,
        f.ports,
        f.rows,
        READ_SE,
        f.redecode,
        f.bits,
        match f.lane2 {
            0 => String::new(),
            n => format!(
                "; the second lane's front end {n} SE and {} bits, in place of #404's {}-bit proxy",
                f.lane2_bits, w.bits.lane2_proxy
            ),
        },
        RESTATED_HEAD,
        merged = match f.lane2 {
            0 => "",
            _ => " (#404's as merged)",
        },
    );
    for &eta in p.etas() {
        s += &format!("| {eta} | {}\n", restated_cells(w, b, p, eta));
    }
    s += "\nThe front end's lines [I], clocked, all contexts held, nJ per run:\n\n\
          | η | ID logic | PC add | ports and reads | control | second lane | #404 proxy off | added (share of core) |\n\
          |---|---|---|---|---|---|---|---|\n";
    for &eta in p.etas() {
        let l = Ledger::of(w.events, &w.bits, p, eta, Gating::Clocked, Hold::All);
        let (x, core) = (l.front, l.core());
        let n = |v: Pair| r(per(v, w.runs), 1e9, 2);
        let a = x.added();
        s += &format!(
            "| {eta} | {} | {} | {} | {} | {} | {} | {} ({}%) |\n",
            n(x.id),
            n(x.pc_add),
            n(x.rf_ports),
            n(x.control),
            n(x.lane2),
            n(x.lane2_proxy),
            n(a),
            r((a.0 / core.0, a.1 / core.1), 100.0, 1),
        );
    }
    s
}

/// The head's line on dual issue, if the core has a second lane.
fn dual_line(w: &Workload) -> String {
    let e = w.events;
    match w.bits.lane2 > 0 {
        true => format!(
            "- **Dual issue** (#404): {} bundles, pairing rate {:.3} (the share of instructions issued in a \
             bundle), {:.3} instructions per issue slot; {} second words fetched and not issued. The core's bits \
             include the second lane's {} [I] (its latches, the register file's extra ports, the bundle check: \
             #404 as merged), and the clocked datapath both lanes' EX every cycle [I]. #413 prices that lane the \
             first lane's way [I]: its {} latch bits, and its front end's {} SE and {} bits in place of the {}-bit \
             proxy.\n",
            e.bundles,
            e.pairing_rate(),
            e.per_slot(),
            e.unpaired,
            w.bits.lane2,
            w.bits.lane2 - w.bits.lane2_proxy,
            w.bits.front.lane2,
            w.bits.front.lane2_bits,
            w.bits.lane2_proxy,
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
             not in the EXCH/MXOR count; its words are not held bits; each read at the memory class (standing in [I] for a ROM read), apart; \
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

/// The pairing rate ρ* at which dual issue pays (#404) [I]: a lone
/// thread's cycles fall to 1 − ρ/2 of single issue's at pairing rate ρ, so
/// it pays above ρ* = 2·(1 − e₁/e₂), e₁ and e₂ the core energy per cycle
/// single and dual, each end with the same end. Above 1 dual issue never
/// pays, even with every instruction paired.
pub fn pays_at(e1: Pair, e2: Pair) -> Pair {
    let rho = |a: f64, b: f64| 2.0 * (1.0 - a / b);
    (rho(e1.0, e2.0), rho(e1.1, e2.1))
}

/// #404's verdict on a run from its core energy dual over single at every
/// pick, η and configuration (each a range): `costs energy` when every
/// range is above 1, `saves energy` when every range is below 1, else
/// `breaks even` (some range reaches 1).
pub fn dual_verdict(ratios: &[Pair]) -> &'static str {
    let lo = |x: &Pair| x.0.min(x.1);
    let hi = |x: &Pair| x.0.max(x.1);
    match () {
        _ if ratios.iter().all(|x| lo(x) > 1.0) => "costs energy",
        _ if ratios.iter().all(|x| hi(x) < 1.0) => "saves energy",
        _ => "breaks even",
    }
}

/// What a dual-issue run's figures assume beyond [`assumptions`]: each
/// second-lane figure is [I].
pub fn dual_assumptions() -> String {
    let isa = Isa::get();
    let (reads, writes, uncomputes, ports) = (isa.reads, isa.writes, isa.uncomputes, isa.ports());
    format!(
        "**[I] assumptions of dual issue (#404):**\n\
         - the second lane's held bits (`events::second_lane_bits`): its stage latches as wide as the first lane's; \
         the register file's {SECOND_LANE_PORTS} extra ports ({reads} read and {writes} write), each a {WORD_BITS}-bit \
         data latch and a word-line decode of the stored registers; the bundle check, {BUNDLE_COMPARES} \
         register-index compares and {BUNDLE_FLAGS} class flags; no simulation of any of them exists. In the core \
         figure the first lane's ports and ID logic are not priced, so there the second lane is priced more fully \
         than the first. The restated core (#410) prices both lanes' front ends with the same functions and takes \
         off the proxy of the ports and the bundle check (`events::second_lane_proxy_bits`): its \
         {SECOND_LANE_PORTS} × {WORD_BITS} data-latch bits are the second lane's stage latches' operand copies and \
         results again, and it has neither the barrel's thread select nor the {uncomputes} WB uncomputes; #413 \
         prices #404's own figure the same way (`Ledger::core_lane2`): the core figure with the second lane's \
         latches, its front end by the first lane's functions (its ID without the resolve and the BR checks, \
         {ports} ports each a decoder and the thread select, the re-decodes, the bundle check as logic, a valid \
         and a direction bit per latch) and its EX, the first lane's front end and both lanes' operand read \
         pulses still left out, as in the core; #404's figure as merged is kept beside it;\n\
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
        "**Left out of the core figure (each favours Recant):** IF (the IMEM read), ID (the decode, the trap \
         checks, the resolve and the PC add), the register file's ports and the control logic; Baseline A's \
         figure includes its decoder, register-file access and control. **The restated core (#410)** prices ID, \
         the ports and the control logic [I] (below) and still leaves out IF, EX's result select and its \
         non-adder units (the shifter and the MAC multiply, every pass priced as an adder pass), MEM's \
         sequencer (inside the memory class), the WB un-fetch beyond the word the latches carry, the word and bit \
         lines beyond the slice's stage wire, the write port's switches and gated-clock cells (ideal in the \
         decks), and the further read stages at rest of the 5 read-type ports per lane beyond the rf row's one \
         (against Baseline A's favour; bounded by the `read gates` sensitivity), while its sense stage per \
         stored bit overcounts the other way.\n\n\
         **[I] assumptions of the model:**\n",
    );
    s += &format!(
        "- latch widths: IF/ID {IF_LATCH_BITS} bits (word, PC), each later stage {STAGE_LATCH_BITS} bits \
         (word, PC, three operand copies, two results);\n\
         - IMEM is an unclocked ROM (its words are not held bits);\n\
         - each barrel thread has a private data bank (a modelling choice, not a #2 decision);\n\
         - a MEM access and an IMEM read cost the stage-2 `memory` class: at a pick with a measured EXCH-RAM bank \
         slice one 32-bit word EXCH (#996; an MXOR priced as one, an upper bound), else K·E_CMOS (an upper bound); \
         an EXCH-RAM word EXCH stands for an IMEM read;\n\
         - a read-only data region, in a run that has one (#392): its place in the data memory; its words are \
         not held bits (an unclocked ROM, as IMEM); each read costs the `memory` class, which stands for a ROM \
         read; its leakage is left out (no figure exists);\n\
         - `idle stopped`: only an idle context whose state is released (no thread loaded, or its result taken \
         by the host) stops; with its state kept its bits are rings that keep running, as in the clocked row; one \
         held bit's ring is one #301 domain (8 stages), its switches' gate energy per stop [I] (their resistance, \
         leakage and control left out), the stored energy returned at the stop and taken back at the restart not \
         charged; the ring's rewrite at the restart is the host's load, not priced.\n"
    );
    s += "\n**[I] assumptions of the front end (#410, `front::ASSUMPTIONS`):**\n";
    for (name, text) in FRONT {
        s += &format!("- `{name}`: {text}\n");
    }
    if let Some(p) = prices.first() {
        s += &format!("\n**[I] assumptions of the stage-2 set ({}):**\n", p.name);
        for (name, text) in &p.params.assumptions {
            s += &format!("- `{name}`: {text}\n");
        }
    }
    s
}
