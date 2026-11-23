//! The runs of the hierarchical EXCH-RAM bank slice
//! ([`crate::lal2_exch_hier`], issue #740) through a cache, and each run's
//! figures. The keys, checks and energy account are #730's
//! ([`crate::lal2_exch_run`]): the key carries the fingerprints of the
//! whole edited deck and of the model text; every ring stage and port,
//! every local and global line (at its far end) and every ideal row's ports
//! must track #20's tolerances, and every stage input must rest at a rail
//! while its clock ramps.
//!
//! **Energy** ([`access`]). The whole slice counts: the global drivers and
//! lines, every sub-column's local stages (selected or not), the sense
//! stage and the rings. A 2-level access returns energy after its own
//! cycles: the global read (level 2) and its local copy (level 3) fall in
//! the cycle after the read, the old value's global copy (level 9) two
//! cycles after the swap's read. So the hold reference is the mean of the
//! cycles that no access and no uncompute reaches ([`HOLD_CYCLES`]), and
//! the mean EXCH (MXOR) is the energy of the cycles of the 4 EXCHes (4
//! MXORs) with their uncomputes, above that reference, over 4. #730's
//! accounting (each access's own cycles above every untouched cycle) would
//! charge the returned energy twice here. With this accounting, #736's
//! single sub-column gives the same word EXCH as its pins within 1.5% on
//! median and 3% on p90 ([`crate::lal2_exch_hier_report::single`]). The
//! ideal sources stay apart.

use crate::asap7::Flavor;
use crate::bank_card_key::model_text;
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::{fingerprint, from_numbers, to_numbers, wiring};
use crate::lal2_chain_run::{self as cr, unit_names};
use crate::lal2_exch::{self as x, ACTIVE};
use crate::lal2_exch_hier::{self as h, Bank};
use crate::lal2_exch_run::{Margin, Setup, WORST};
use crate::lal2_front_jobs::{Run, delivered, metered};
use crate::lal2_front_report::E;
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_wire::Quantile;
use crate::ngspice;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_tran::transient_on;
use crate::vdd_flavor::{self as vf, Cond};

/// One point: the bank and the wire, at 10 MHz SRAM 0.70 V.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// The bank slice.
    pub bank: Bank,
    /// The wire.
    pub q: Quantile,
}

impl Point {
    /// The pick: 10 MHz SRAM 0.70 V.
    pub fn pick(&self) -> Pick {
        PICKS[0]
    }

    /// The clocks.
    pub fn timing(&self) -> Timing {
        Timing::new(self.pick().vdd, self.pick().ramp)
    }

    /// The bank's label with the wire.
    pub fn label(&self) -> String {
        self.bank.label(self.q)
    }
}

/// The local sub-column of the plan: `N` = 8 rows with 4-fin local
/// drivers, #736's cheapest point that holds on both wires.
pub const LOCAL: (usize, usize) = (8, 4);

/// The points run, in order: `(sub-columns, wire, global fins, global
/// layer)`. M2 is #730's bit line rule; M6 and M8 are global layers of a
/// real bank (their setRC wires: 0.40× and 0.28× M2's resistance per µm,
/// 1.07× and 0.59× its capacitance). The search went from M2 with 4 fins
/// to wider layers and drivers until each sub-column count held or the
/// strongest global line failed.
pub const POINTS: [(usize, Quantile, usize, &str); 13] = [
    (4, Quantile::Median, 4, "M2"),
    (8, Quantile::Median, 4, "M2"),
    (16, Quantile::Median, 4, "M2"),
    (4, Quantile::Median, 8, "M6"),
    (4, Quantile::P90, 8, "M6"),
    (8, Quantile::Median, 8, "M6"),
    (8, Quantile::Median, 16, "M6"),
    (4, Quantile::Median, 8, "M8"),
    (4, Quantile::P90, 8, "M8"),
    (8, Quantile::Median, 8, "M8"),
    (8, Quantile::Median, 16, "M8"),
    (8, Quantile::P90, 16, "M8"),
    (16, Quantile::Median, 16, "M8"),
];

/// The plan: every point of [`POINTS`], [`LOCAL`] sub-columns, two of them
/// real.
pub fn plan() -> Result<Vec<Point>, String> {
    POINTS
        .iter()
        .map(|&(subs, q, global, layer)| {
            let bank = Bank::new(subs, LOCAL.0, 2, LOCAL.1, global)?.on_layer(layer);
            Ok(Point { bank, q })
        })
        .collect()
}

/// The cache key of `p` at `cond` with deck `body` and model text `model`.
pub fn key(p: &Point, cond: Cond, body: &str, model: &str) -> String {
    let (b, pk) = (p.bank, p.pick());
    format!(
        "exch-hier S{} N{} real{} l{} g{}{} {} {:e} {:e} {} {} {} deck {:016x} model {:016x}",
        b.subs,
        b.rows,
        b.real_subs,
        b.local,
        b.global,
        b.layer_tag(),
        pk.flavor.lib(),
        pk.vdd,
        pk.ramp,
        p.q.name(),
        cond.corner,
        cond.temp,
        fingerprint(body),
        fingerprint(model)
    )
}

/// The deck body of `p` on `pair`: the bank's chain deck with its bit
/// lines' wires and drive strengths ([`h::edit`]).
pub fn body(p: &Point, chain: &Chain, pair: &crate::devices::Pair) -> Result<String, String> {
    let w = wiring(p.q)?;
    h::edit(&cr::deck(chain, pair, &p.timing(), Some(&w)), &p.bank, p.q)
}

/// Run (or read from `cache`) point `p` at TT 25 °C: `Ok(Ok(run))`, or
/// `Ok(Err(reason))` for a run that could not finish (recorded).
pub fn run(
    s: &Setup,
    cache: &mut Cache,
    p: &Point,
) -> Result<Result<(Chain, Run), String>, String> {
    let cond = Cond::TYPICAL;
    let b = vf::bench(s.tools, cache, Flavor::Sram, cond)?;
    let (t, w) = (p.timing(), wiring(p.q)?);
    let chain = h::chain(&p.bank, &t);
    h::view(&chain).check()?;
    let pair = &b.setup.pair;
    let body = body(p, &chain, pair)?;
    let k = key(p, cond, &body, &model_text(b.tools())?);
    if let Some(e) = cache.error(&k) {
        return Ok(Err(e));
    }
    let (names, n, per) = (unit_names(&chain), metered(&chain).len(), x::CYCLES - 1);
    let o = cache.numbers(&k, || Err(String::new()));
    let d = cache.numbers(&format!("{k} dlv"), || Err(String::new()));
    if let (Ok(o), Ok(d)) = (o, d)
        && let (Some(o), true) = (from_numbers(&o, &names), d.len() == n * per)
    {
        let dlv = d.chunks(per).map(<[f64]>::to_vec).collect();
        return Ok(Ok((chain, Run { o, dlv })));
    }
    (s.log)(&format!("{}: running {k}", p.label()));
    let built = chain.build(pair, Some(&w));
    let v = cr::vectors(&chain, &t, &built.taps);
    let title = format!("EXCH bank {} at {} V", p.label(), t.vdd);
    let tstop = x::CYCLES as f64 * t.cycle();
    let started = std::time::Instant::now();
    let r = ngspice::sized(s.bytes, || {
        transient_on(
            b.tools(),
            (&title, cond.temp, t.vdd),
            &body,
            (tstop, cr::tmax(&t), s.threads),
            &v,
        )
    })
    .and_then(|tab| {
        s2lal_checks::rails(&tab, &t, x::CYCLES)?;
        let o = cr::check(&tab, &t, &chain, &built)?;
        let dlv = delivered(&tab, &t, &chain, &built)?;
        Ok(Run { o, dlv })
    });
    let secs = started.elapsed().as_secs();
    match r {
        Ok(r) => {
            (s.log)(&format!(
                "{}: done in {secs} s, used {:.3}, {} points",
                p.label(),
                r.o.used(),
                r.o.points
            ));
            cache.numbers(&k, || Ok(to_numbers(&r.o)))?;
            let flat: Vec<f64> = r.dlv.iter().flatten().copied().collect();
            cache.numbers(&format!("{k} dlv"), || Ok(flat))?;
            Ok(Ok((chain, r)))
        }
        Err(e) => {
            let first = e.lines().next().unwrap_or("");
            (s.log)(&format!("{}: ERROR after {secs} s: {first}", p.label()));
            cache.put_error(&k, &e)?;
            Ok(Err(e))
        }
    }
}

/// The unit groups of the margins.
pub const GROUPS: [&str; 7] = [
    "accessed rings",
    "local victim rings",
    "remote victim rings",
    "ideal-row ports",
    "selected local lines",
    "unselected local lines",
    "global lines",
];

/// The group of unit `u` in `bank`.
pub fn group(bank: &Bank, u: &str) -> Option<usize> {
    if u == h::GLOBAL_READ || h::GLOBAL_WRITE.contains(&u) {
        return Some(6);
    }
    for s in 0..bank.subs {
        if h::local_lines(s).iter().any(|l| l == u) {
            return Some(if s == 0 { 4 } else { 5 });
        }
    }
    let k: usize = u
        .strip_prefix('r')?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    Some(if k >= bank.real() {
        3
    } else if k < ACTIVE {
        0
    } else if bank.sub(k) == 0 {
        1
    } else {
        2
    })
}

/// A run's figures, joules per bit (the slice is one bit wide).
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    /// The mean EXCH above hold: [`EXCH_CYCLES`] above [`HOLD_CYCLES`],
    /// over the 4 EXCHes.
    pub exch: E,
    /// The mean MXOR above hold: [`MXOR_CYCLES`] above [`HOLD_CYCLES`],
    /// over the 4 MXORs.
    pub mxor: E,
    /// The bank's lines (every local and global line-driving stage and the
    /// sense stage) per hold cycle.
    pub idle: E,
    /// The global part of `idle`: the global lines' stages and the sense
    /// stage.
    pub global: E,
    /// Per real ring per hold cycle.
    pub ring: E,
    /// The ideal sources above hold: the mean EXCH's and MXOR's.
    pub ideal: [f64; 2],
    /// Per group of [`GROUPS`].
    pub margins: [Margin; 7],
    /// The global read line's worst tracking in the read cycles, volts.
    pub read_track: f64,
    /// Whether every check held.
    pub functional: bool,
    /// The units past their tolerances, worst first (at most [`WORST`]):
    /// `(unit, used, the cycle of its worst tracking, that tracking)`.
    pub worst: Vec<(String, f64, usize, f64)>,
}

/// The hold reference's cycles: no access touches them and no access's
/// uncompute reaches them. The global read (level 2) and its local copy
/// (level 3) fall in the cycle after their read, and the old value's
/// global copy (level 9) two cycles after its swap's read, so of the
/// other cycles in [`x::spans`]'s hold, cycles 15 and 18 carry large
/// returned energy (~−12 fJ own) while cycles 7 and 12 sit inside
/// [`EXCH_CYCLES`] (within 0.2 fJ of hold).
pub const HOLD_CYCLES: [usize; 3] = [1, 2, 19];

/// The cycles of the 4 EXCHes with their uncomputes (reads 3, 5, 8, 10;
/// the last old-value copy falls in cycle 12).
pub const EXCH_CYCLES: std::ops::RangeInclusive<usize> = 3..=12;

/// The cycles of the 4 MXORs with their uncomputes (reads 13, 14, 16, 17).
pub const MXOR_CYCLES: std::ops::RangeInclusive<usize> = 13..=18;

fn mean_e(v: &[E]) -> E {
    v.iter()
        .fold(E::default(), |a, b| a + *b)
        .times(1.0 / v.len() as f64)
}

impl Figures {
    /// The mean EXCH.
    pub fn exch_mean(&self) -> E {
        self.exch
    }

    /// The mean MXOR.
    pub fn mxor_mean(&self) -> E {
        self.mxor
    }

    /// Per held bit per hold cycle with the bank's share (its idle energy
    /// over its words).
    pub fn hold_bit(&self, bank: &Bank) -> E {
        self.ring + self.idle.times(1.0 / bank.words() as f64)
    }
}

/// The mean EXCH and MXOR above the hold reference of any run of #730's
/// schedule on `chain` (this bank's or #736's single sub-column): every
/// unit's own and delivered energy, the loads and the supply, over
/// [`EXCH_CYCLES`] and [`MXOR_CYCLES`] less [`HOLD_CYCLES`]' mean.
pub fn access(chain: &Chain, r: &Run) -> [E; 2] {
    let names = metered(chain);
    let all = |c: usize| {
        let mut e = E::default();
        for u in &names {
            e = e + E {
                own: r.o.unit(u).map_or(0.0, |y| y.by_cycle[c - 1][1]),
                dlv: r.dlv_at(chain, u, c),
            };
        }
        e.own += r.o.by_cycle[c - 1].loads + r.o.by_cycle[c - 1].supply;
        e
    };
    let hold = mean_e(&HOLD_CYCLES.map(all));
    let ops = |cs: std::ops::RangeInclusive<usize>, n: usize| {
        let e = cs.fold(E::default(), |a, c| a + all(c) - hold);
        e.times(1.0 / n as f64)
    };
    [
        ops(EXCH_CYCLES, x::EXCHS.len()),
        ops(MXOR_CYCLES, x::MXORS.len()),
    ]
}

/// The figures of `r` on `chain` at `p`.
pub fn figures(p: &Point, chain: &Chain, r: &Run) -> Figures {
    let names = metered(chain);
    let at = |u: &str, c: usize| E {
        own: r.o.unit(u).map_or(0.0, |y| y.by_cycle[c - 1][1]),
        dlv: r.dlv_at(chain, u, c),
    };
    let load = crate::lal2_chain::load_out(h::GLOBAL_READ);
    let total = |c: usize, pick: &dyn Fn(&str) -> bool| {
        let mut e = E::default();
        for u in names.iter().filter(|u| pick(u)) {
            e = e + at(u, c);
        }
        if pick(&load) {
            e.own += r.o.by_cycle[c - 1].loads;
        }
        e
    };
    let lines = |u: &str| u == load || group(&p.bank, u).is_some_and(|g| g >= 4);
    let global = |u: &str| u == load || group(&p.bank, u) == Some(6);
    let ring = |u: &str| group(&p.bank, u).is_some_and(|g| g < 3);
    let mean = |f: &dyn Fn(usize) -> E| mean_e(&HOLD_CYCLES.map(f));
    let [exch, mxor] = access(chain, r);
    let extra = |c: usize| r.o.by_cycle[c - 1].extra;
    let xh = HOLD_CYCLES.iter().map(|&c| extra(c)).sum::<f64>() / HOLD_CYCLES.len() as f64;
    let ideal_of = |cs: &std::ops::RangeInclusive<usize>, n: usize| {
        cs.clone().map(|c| extra(c) - xh).sum::<f64>() / n as f64
    };
    let (ne, nm) = (x::EXCHS.len(), x::MXORS.len());
    let vdd = p.pick().vdd;
    let mut margins = [Margin::default(); 7];
    for (u, unit) in &r.o.units {
        if let Some(g) = group(&p.bank, u) {
            let m = &mut margins[g];
            m.track = m.track.max(unit.track * vdd);
            m.swing = m.swing.max(unit.swing * vdd);
            m.rule = m.rule.max(unit.rule * vdd);
            m.used = m.used.max(unit.used());
        }
    }
    let gl = r.o.unit(h::GLOBAL_READ);
    let s = x::spans();
    let reads = s.exch.iter().map(|y| y[0]).chain(s.mxor.iter().copied());
    let read_track = reads
        .map(|c| gl.map_or(f64::NAN, |u| u.by_cycle[c - 1][0]))
        .fold(0.0, f64::max)
        * vdd;
    Figures {
        exch,
        mxor,
        idle: mean(&|c| total(c, &lines)),
        global: mean(&|c| total(c, &global)),
        ring: mean(&|c| total(c, &ring)).times(1.0 / p.bank.real() as f64),
        ideal: [ideal_of(&EXCH_CYCLES, ne), ideal_of(&MXOR_CYCLES, nm)],
        margins,
        read_track,
        functional: r.o.functional(),
        worst: worst(r, vdd),
    }
}

fn worst(r: &Run, vdd: f64) -> Vec<(String, f64, usize, f64)> {
    let mut v: Vec<(String, f64, usize, f64)> =
        r.o.units
            .iter()
            .filter(|u| u.1.used() > 1.0)
            .map(|(n, u)| {
                let (c, t) = u.by_cycle.iter().enumerate().fold((0, 0.0), |a, (i, y)| {
                    if y[0] > a.1 { (i + 1, y[0]) } else { a }
                });
                (n.clone(), u.used(), c, t * vdd)
            })
            .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(WORST);
    v
}
