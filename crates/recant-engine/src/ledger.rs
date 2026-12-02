//! The engine's energy ledger: a run's [`Counters`] times the per-event
//! energies of [`Prices`], by line. It reads the counters only for what
//! ran (never the static schedule) and the configuration's shape
//! ([`Shape`]: PEs, link latches, park states) for what is held.
//!
//! **Two figures per operating point** (pick and η):
//!
//! - [`Mode::Clocked`], the headline, 2LAL as simulated (no idle state):
//!   every PE clocks one unit per class every cycle
//!   ([`crate::stages::unit_se`], one multiplier of `MULHX`'s size) [I],
//!   priced at the measured SE [SIM on I]; every PE's 31 writable
//!   registers and every link latch are held bits every cycle (`rf` hold
//!   [SIM]).
//! - [`Mode::Gated`], not a bound: only the issued operations [I]; Live
//!   and Peak registers and every link latch held every cycle; NullZero
//!   registers stopped for the whole run, one #301 stop and restart per
//!   bit (`lal2_restart.tsv`; `switches_j` [I]), only when the run is
//!   longer than the break-even (the charge over the held bit's price
//!   less the stopped energy, at η; infinite when that is 0 or less);
//!   else held.
//!
//! **Clock supply loss** of each line is (1 − η)·r·delivered, at each
//! η point of the set ([`Line::loss`]); a stopped domain loads no clock.
//! Every figure carries the set's label ([`Prices::label`]) and the
//! [`assumptions`].

use recant_energy::calibrate::Pair;
use recant_energy::{Breakeven, WORD_BITS, eta_breakeven_point};
use recant_spice::tank_schema::ADDER_SE;

use crate::config::{Config, Park};
use crate::counters::{Activity, Counters, Crossing};
use crate::op::{Class, Dir, NREGS};
use crate::prices::{Cost, Prices};
use crate::stages::{LINK_SE, PORT_SE, pe_cycle_se, se};

/// The engine's [I] inputs on top of the stage-2 set's: name and text.
pub fn assumptions() -> [(&'static str, String); 3] {
    [
        (
            "bank-engine-transfer",
            "r and eta are the #18 bank's on the PISA-T traces of the suite kernels (bank_eta.tsv), transferred to the engine array's loads and schedule"
                .to_string(),
        ),
        (
            "unit-levels",
            "a class's latency is the level count of its unit in stages.rs (one level one tick of the 8-phase 2LAL clock, timing.rs); the multipliers, the hop and the port are not simulated"
                .to_string(),
        ),
        (
            "pe-units",
            format!(
                "each PE has one unit per class with the SE counts of stages.rs (adder one measured pass, {ADDER_SE} SE; one multiplier of MULHX's size for MAC, MSUB and MULHX; a move unit of {} SE), not designed",
                LINK_SE.max(PORT_SE),
            ),
        ),
    ]
}

/// How a run's idle units and registers are priced (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every unit, register and link latch clocked every cycle.
    Clocked,
    /// Issued operations only; NullZero registers stopped past break-even.
    Gated,
}

impl Mode {
    /// Both, headline first.
    pub const ALL: [Mode; 2] = [Mode::Clocked, Mode::Gated];

    /// Its name in the report.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Clocked => "Clocked",
            Mode::Gated => "Gated",
        }
    }
}

/// What a configuration holds: its shape and park states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// PEs.
    pub pes: u64,
    /// Link latches (one per PE per direction toward a neighbour).
    pub link_latches: u64,
    /// Live and Peak registers, all PEs.
    pub held_regs: u64,
    /// NullZero writable registers, all PEs.
    pub null_regs: u64,
}

impl Shape {
    /// The shape of `cfg`.
    pub fn of(cfg: &Config) -> Shape {
        let n = cfg.topo.pes();
        let links = (0..n)
            .flat_map(|pe| Dir::ALL.map(|d| cfg.topo.neighbour(pe, d)))
            .flatten()
            .count();
        let flags: Vec<Park> = (0..n)
            .flat_map(|pe| cfg.park_flags(pe)[1..].to_vec())
            .collect();
        let null = flags.iter().filter(|&&p| p == Park::NullZero).count() as u64;
        Shape {
            pes: n as u64,
            link_latches: links as u64,
            held_regs: flags.len() as u64 - null,
            null_regs: null,
        }
    }

    /// Writable registers, all PEs.
    pub fn regs(&self) -> u64 {
        self.pes * (NREGS as u64 - 1)
    }
}

/// One line of the ledger (joules, low and high end).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// What it prices.
    pub name: &'static str,
    /// Its source tag.
    pub tag: &'static str,
    /// Own energy.
    pub own: Pair,
    /// r·delivered: the clock loss at η = 0.
    pub recoverable: Pair,
    /// The clock loss at the ledger's η, (1 − η)·r·delivered.
    pub loss: Pair,
}

impl Line {
    /// Own energy and clock loss.
    pub fn total(&self) -> Pair {
        (self.own.0 + self.loss.0, self.own.1 + self.loss.1)
    }
}

/// A run's ledger at one pick, η and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Ledger {
    /// The mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// Its lines.
    pub lines: Vec<Line>,
    /// [`Mode::Gated`]: the NullZero break-even, cycles, low and high end.
    pub breakeven: Option<Pair>,
}

/// The SE of the issued operations of `a`.
pub fn issued_se(a: &Activity) -> u64 {
    let moves = [
        (a.link_words, Crossing::Link),
        (a.port_in, Crossing::PortIn),
        (a.port_out, Crossing::PortOut),
    ];
    let rest: u64 = Class::ALL
        .iter()
        .filter(|&&c| c != Class::Move)
        .map(|&c| a.of(c) * se(c, None))
        .sum();
    rest + moves
        .iter()
        .map(|&(n, x)| n * se(Class::Move, Some(x)))
        .sum::<u64>()
}

/// The NullZero break-even, cycles: the stop's `charge` over the `saving`
/// per cycle (the held bit's price less the stopped energy). A saving of
/// 0 or less never pays back the charge: infinite, never stopped.
pub fn breakeven(charge: f64, saving: f64) -> f64 {
    if saving > 0.0 {
        charge / saving
    } else {
        f64::INFINITY
    }
}

fn line(p: &Prices, eta: f64, name: &'static str, tag: &'static str, c: Cost, n: f64) -> Line {
    let rc = (p.r.0 * c.dlv.0 * n, p.r.1 * c.dlv.1 * n);
    Line {
        name,
        tag,
        own: (c.own.0 * n, c.own.1 * n),
        recoverable: rc,
        loss: ((1.0 - eta) * rc.0, (1.0 - eta) * rc.1),
    }
}

/// Two ends, built from one function of the end (0 low, 1 high).
fn ends(f: impl Fn(usize) -> f64) -> Pair {
    (f(0), f(1))
}

fn end(x: Pair, i: usize) -> f64 {
    if i == 0 { x.0 } else { x.1 }
}

/// Whether [`Mode::Gated`] stops `NullZero` registers for a run of `cycles`
/// total cycles at `p` and `eta` (low and high end), and the break-even pair.
pub fn null_stop_decision(cycles: f64, p: &Prices, eta: f64) -> ([bool; 2], Pair) {
    let rs = p.restart;
    let price = p.at_eta(p.hold, eta);
    let be = ends(|i| breakeven(rs.restart + rs.switches, end(price, i) - rs.stopped));
    ([cycles > be.0, cycles > be.1], be)
}

impl Ledger {
    /// The ledger of the run `k` of a configuration of shape `s` at `p`,
    /// `eta` and `mode`. Forward and backward cycles are both priced.
    pub fn of(k: &Counters, s: &Shape, p: &Prices, eta: f64, mode: Mode) -> Ledger {
        let cycles = (k.cycles + k.backward_cycles) as f64;
        let (stop_flags, _) = null_stop_decision(cycles, p, eta);
        Self::of_with_null_stop(k, s, p, eta, mode, stop_flags)
    }

    /// Like [`Ledger::of`], using explicit `NullZero` stop flags `[low, high]`
    /// in [`Mode::Gated`] so coupled load/energy models stay consistent.
    pub fn of_with_null_stop(
        k: &Counters,
        s: &Shape,
        p: &Prices,
        eta: f64,
        mode: Mode,
        stop_flags: [bool; 2],
    ) -> Ledger {
        let cycles = (k.cycles + k.backward_cycles) as f64;
        let bits = |regs: u64| (regs * WORD_BITS) as f64 * cycles;
        let latches = line(
            p,
            eta,
            "link latches",
            "[SIM]",
            p.hold,
            bits(s.link_latches),
        );
        if mode == Mode::Clocked {
            let units = (s.pes * pe_cycle_se()) as f64 * cycles;
            return Ledger {
                mode,
                eta,
                lines: vec![
                    line(p, eta, "PE units", "[SIM on I]", p.se, units),
                    line(p, eta, "registers", "[SIM]", p.hold, bits(s.regs())),
                    latches,
                ],
                breakeven: None,
            };
        }
        let issued = (issued_se(&k.forward) + issued_se(&k.backward)) as f64;
        let rs = p.restart;
        let (_, be) = null_stop_decision(cycles, p, eta);
        let stop = (
            f64::from(u8::from(stop_flags[0])),
            f64::from(u8::from(stop_flags[1])),
        );
        let null = (s.null_regs * WORD_BITS) as f64;
        let keep = |x: Pair| (x.0 * (1.0 - stop.0), x.1 * (1.0 - stop.1));
        let c = line(
            p,
            eta,
            "NullZero registers held",
            "[SIM]",
            p.hold,
            bits(s.null_regs),
        );
        let clocked = Line {
            own: keep(c.own),
            recoverable: keep(c.recoverable),
            loss: keep(c.loss),
            ..c
        };
        let stopped = |e: f64| ends(|i| end(stop, i) * null * e);
        let zero = (0.0, 0.0);
        Ledger {
            mode,
            eta,
            lines: vec![
                line(p, eta, "issued operations", "[SIM on I]", p.se, issued),
                line(
                    p,
                    eta,
                    "Live and Peak registers",
                    "[SIM]",
                    p.hold,
                    bits(s.held_regs),
                ),
                clocked,
                Line {
                    name: "NullZero registers stopped (stopped + restart)",
                    tag: "[SIM]",
                    own: stopped(cycles * rs.stopped + rs.restart),
                    recoverable: zero,
                    loss: zero,
                },
                Line {
                    name: "NullZero stop switches",
                    tag: "[I]",
                    own: stopped(rs.switches),
                    recoverable: zero,
                    loss: zero,
                },
                latches,
            ],
            breakeven: Some(be),
        }
    }

    /// The total: every line's own energy and clock loss.
    pub fn total(&self) -> Pair {
        self.lines.iter().fold((0.0, 0.0), |a, l| {
            let t = l.total();
            (a.0 + t.0, a.1 + t.1)
        })
    }

    /// The fixed part (own energy) and the dynamic part (r·delivered,
    /// scaled by 1 − η) of the total.
    pub fn split(&self) -> (Pair, Pair) {
        self.lines
            .iter()
            .fold(((0.0, 0.0), (0.0, 0.0)), |(f, d), l| {
                (
                    (f.0 + l.own.0, f.1 + l.own.1),
                    (d.0 + l.recoverable.0, d.1 + l.recoverable.1),
                )
            })
    }
}

/// The breakeven η* of the run against `energy` (Baseline A's), low and
/// high end: `eta_breakeven_point(fixed / E_A, dynamic / E_A)`. In
/// [`Mode::Gated`] the stop rule depends on η: the split is taken at the
/// stop decision of η = 1, then again at the η* that gives.
pub fn eta_star(k: &Counters, s: &Shape, p: &Prices, mode: Mode, energy: f64) -> [Breakeven; 2] {
    let solve = |eta: f64, i: usize| {
        let (f, d) = Ledger::of(k, s, p, eta, mode).split();
        eta_breakeven_point(end(f, i) / energy, end(d, i) / energy)
    };
    [0, 1].map(|i| {
        let first = solve(1.0, i);
        match mode {
            Mode::Clocked => first,
            Mode::Gated => solve(first.eta().unwrap_or(1.0), i),
        }
    })
}
