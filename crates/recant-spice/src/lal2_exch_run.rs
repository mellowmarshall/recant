//! The runs of the EXCH-RAM column ([`crate::lal2_exch`], issue #730)
//! through a cache, and each run's figures.
//!
//! **Keys (#606, #438).** A run's key names the column, the pick, the
//! wire, the corner and the temperature, and carries the FNV-1a
//! fingerprint of the whole edited deck text ([`fingerprint`]) and of the
//! model text that ngspice reads with it, the card and the BSIM-CMG
//! binary ([`crate::bank_card_key::model_text`]): a changed deck, card or
//! binary never replays an old run.
//!
//! **Checks.** #20's ([`crate::lal2_chain_run::check`]): every ring stage
//! and port of every real row, the three bit lines (at their far ends) and
//! every ideal row's ports track their expected waveforms within the
//! tolerances, and every stage input rests at a rail while its clock
//! ramps; the run is functional only if all of them hold.
//!
//! **Energy.** Each unit's own energy (its rail taps, the supply where it
//! applies) and its clocks' delivered energy
//! ([`crate::lal2_front_jobs::delivered`]) per cycle. An access's energy
//! is the column's energy over its cycles less the hold reference's
//! (the mean of the cycles no access touches) per cycle. The ideal sources
//! (selects, write selects, the periphery's data) are kept apart.

use std::path::Path;

use crate::asap7::Flavor;
use crate::bank_card_key::model_text;
use crate::clocks::Timing;
use crate::lal2_chain::{Chain, Wiring};
use crate::lal2_chain_jobs::{fingerprint, from_numbers, to_numbers, wiring};
use crate::lal2_chain_run::{self as cr, unit_names};
use crate::lal2_exch::{self as x, Column};
use crate::lal2_front_jobs::{Run, delivered, metered};
use crate::lal2_front_report::E;
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_wire::Quantile;
use crate::ngspice;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_tran::transient_on;
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::Log;

/// One point of the plan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// The pick (10 MHz SRAM 0.70 V or 1 MHz SRAM 0.60 V).
    pub pick: Pick,
    /// The wire.
    pub q: Quantile,
    /// The column.
    pub col: Column,
}

impl Point {
    /// The clocks.
    pub fn timing(&self) -> Timing {
        Timing::new(self.pick.vdd, self.pick.ramp)
    }

    /// A short label: `N<rows>/<MHz>MHz/<wire>`.
    pub fn label(&self) -> String {
        let (n, mhz) = (self.col.rows, self.pick.hz / 1e6);
        let x = if self.col.drive > 1 {
            format!("/x{}", self.col.drive)
        } else {
            String::new()
        };
        format!("N{n}/{mhz}MHz/{}{x}", self.q.name())
    }
}

/// The plan: every column height of `sizes` ([`x::SIZES`] in the report)
/// at the two stage-2 picks with both wires, at TT 25 °C, each with
/// `real(rows)` real rings.
pub fn plan(sizes: &[usize], real: &dyn Fn(usize) -> usize) -> Result<Vec<Point>, String> {
    let mut v = Vec::new();
    for &rows in sizes {
        for pick in [PICKS[0], PICKS[1]] {
            for q in Quantile::ALL {
                let col = Column::new(rows, real(rows))?;
                v.push(Point { pick, q, col });
            }
        }
    }
    Ok(v)
}

/// The deck body of `p` on `pair`: the column's chain deck with the bit
/// lines' wires ([`x::edit`]).
pub fn body(
    p: &Point,
    chain: &Chain,
    w: &Wiring,
    pair: &crate::devices::Pair,
) -> Result<String, String> {
    x::edit(&cr::deck(chain, pair, &p.timing(), Some(w)), &p.col, p.q)
}

/// The cache key of `p` at `cond` with deck `body` and model text `model`.
pub fn key(p: &Point, cond: Cond, body: &str, model: &str) -> String {
    format!(
        "exch N{} real{} {} {:e} {:e} {} {} {} deck {:016x} model {:016x}",
        p.col.rows,
        p.col.real,
        p.pick.flavor.lib(),
        p.pick.vdd,
        p.pick.ramp,
        p.q.name(),
        cond.corner,
        cond.temp,
        fingerprint(body),
        fingerprint(model)
    )
}

/// What a run needs besides its point.
pub struct Setup<'a> {
    /// The tools directory.
    pub tools: &'a Path,
    /// OpenMP threads per run.
    pub threads: usize,
    /// The estimated peak memory per run, bytes.
    pub bytes: u64,
    /// The log.
    pub log: Log<'a>,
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
    if p.pick.flavor != Flavor::Sram {
        return Err(format!("{}: not an SRAM pick", p.label()));
    }
    let (t, w) = (p.timing(), wiring(p.q)?);
    let chain = x::chain(&p.col, &t);
    x::view(&chain).check()?;
    let pair = &b.setup.pair;
    let body = body(p, &chain, &w, pair)?;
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
    let title = format!("EXCH column {} at {} V", p.label(), t.vdd);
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
            (s.log)(&format!(
                "{}: ERROR after {secs} s: {}",
                p.label(),
                e.lines().next().unwrap_or("")
            ));
            cache.put_error(&k, &e)?;
            Ok(Err(e))
        }
    }
}

/// The unit groups of the margins: the accessed rows' rings and ports,
/// the real victims' rings and ports, the ideal rows' ports, and each bit
/// line.
pub const GROUPS: [&str; 6] = [
    "accessed rings",
    "victim rings",
    "ideal-row ports",
    "read line",
    "write line new",
    "write line old",
];

/// The group of unit `u` in `col`.
pub fn group(col: &Column, u: &str) -> Option<usize> {
    if u == x::READ_LINE {
        return Some(3);
    }
    if let Some(i) = x::WRITE_LINES.iter().position(|l| *l == u) {
        return Some(4 + i);
    }
    let k: usize = u
        .strip_prefix('r')?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()?;
    Some(if k < x::ACTIVE {
        0
    } else if k < col.real {
        1
    } else {
        2
    })
}

/// One group's worst checks, volts (`used`: the fraction of the
/// tolerances).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Margin {
    /// Worst tracking deviation.
    pub track: f64,
    /// Worst plateau/rest deviation.
    pub swing: f64,
    /// Worst gate input off its rail while its clock ramps.
    pub rule: f64,
    /// The fraction of the tolerances used.
    pub used: f64,
}

/// A run's figures, joules (per bit: the column is one bit wide).
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    /// Each EXCH above hold, [`x::EXCHS`] order.
    pub exch: Vec<E>,
    /// Each MXOR above hold, [`x::MXORS`] order.
    pub mxor: Vec<E>,
    /// The column (bit lines with their arms, line drivers and sense stage;
    /// switch gates are driven by ideal sources counted in `ideal`) per hold
    /// cycle.
    pub idle: E,
    /// Per real ring per hold cycle.
    pub ring: E,
    /// The ideal sources above hold: the mean EXCH's and MXOR's.
    pub ideal: [f64; 2],
    /// Per group of [`GROUPS`].
    pub margins: [Margin; 6],
    /// The read line's worst tracking in the read cycles, volts.
    pub read_track: f64,
    /// Whether every check held.
    pub functional: bool,
    /// The units past their tolerances, worst first (at most [`WORST`]):
    /// `(unit, used, the cycle of its worst tracking, that tracking in
    /// volts)`.
    pub worst: Vec<(String, f64, usize, f64)>,
}

/// Units listed in [`Figures::worst`].
pub const WORST: usize = 8;

fn mean_e(v: &[E]) -> E {
    v.iter()
        .fold(E::default(), |a, b| a + *b)
        .times(1.0 / v.len() as f64)
}

impl Figures {
    /// The mean EXCH.
    pub fn exch_mean(&self) -> E {
        mean_e(&self.exch)
    }

    /// The mean MXOR.
    pub fn mxor_mean(&self) -> E {
        mean_e(&self.mxor)
    }

    /// Per held bit per hold cycle with the column's share (its idle
    /// energy over its rows).
    pub fn hold_bit(&self, rows: usize) -> E {
        self.ring + self.idle.times(1.0 / rows as f64)
    }
}

/// The figures of `r` on `chain` at `p`.
pub fn figures(p: &Point, chain: &Chain, r: &Run) -> Figures {
    let names = metered(chain);
    let at = |u: &str, c: usize| E {
        own: r.o.unit(u).map_or(0.0, |x| x.by_cycle[c - 1][1]),
        dlv: r.dlv_at(chain, u, c),
    };
    let load = crate::lal2_chain::load_out(x::READ_LINE);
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
    let column = |u: &str| u.starts_with(x::READ_LINE) || x::WRITE_LINES.contains(&u);
    let ring = |u: &str| group(&p.col, u).is_some_and(|g| g < 2);
    let all = |c: usize| {
        let mut e = total(c, &|_| true);
        e.own += r.o.by_cycle[c - 1].supply;
        e
    };
    let s = x::spans();
    let mean = |f: &dyn Fn(usize) -> E| mean_e(&s.hold.iter().map(|&c| f(c)).collect::<Vec<_>>());
    let hold = mean(&all);
    let above = |cs: &[usize]| cs.iter().fold(E::default(), |a, &c| a + all(c) - hold);
    let extra = |c: usize| r.o.by_cycle[c - 1].extra;
    let xh = s.hold.iter().map(|&c| extra(c)).sum::<f64>() / s.hold.len() as f64;
    let ideal_of = |ops: &[Vec<usize>]| {
        let t: f64 = ops.iter().flatten().map(|&c| extra(c) - xh).sum();
        t / ops.len() as f64
    };
    let exch_c: Vec<Vec<usize>> = s.exch.iter().map(|x| x.to_vec()).collect();
    let mxor_c: Vec<Vec<usize>> = s.mxor.iter().map(|&c| vec![c]).collect();
    let vdd = p.pick.vdd;
    let mut margins = [Margin::default(); 6];
    for (u, unit) in &r.o.units {
        if let Some(g) = group(&p.col, u) {
            let m = &mut margins[g];
            m.track = m.track.max(unit.track * vdd);
            m.swing = m.swing.max(unit.swing * vdd);
            m.rule = m.rule.max(unit.rule * vdd);
            m.used = m.used.max(unit.used());
        }
    }
    let rl = r.o.unit(x::READ_LINE);
    let reads = s.exch.iter().map(|x| x[0]).chain(s.mxor.iter().copied());
    let read_track = reads
        .map(|c| rl.map_or(f64::NAN, |u| u.by_cycle[c - 1][0]))
        .fold(0.0, f64::max)
        * vdd;
    Figures {
        exch: exch_c.iter().map(|c| above(c)).collect(),
        mxor: mxor_c.iter().map(|c| above(c)).collect(),
        idle: mean(&|c| total(c, &column)),
        ring: mean(&|c| total(c, &ring)).times(1.0 / p.col.real as f64),
        ideal: [ideal_of(&exch_c), ideal_of(&mxor_c)],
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
                let (c, t) = u.by_cycle.iter().enumerate().fold((0, 0.0), |a, (i, x)| {
                    if x[0] > a.1 { (i + 1, x[0]) } else { a }
                });
                (n.clone(), u.used(), c, t * vdd)
            })
            .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(WORST);
    v
}
