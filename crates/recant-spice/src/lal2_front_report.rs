//! The runs of issue #419's decks ([`Deck`]) at #20's picks, conditions
//! and wires, through the cache ([`crate::lal2_front_jobs`]), and each
//! run's figures ([`Figures`]).
//!
//! - The register-file decks (1a, 1b) run as #20's row: every pick with
//!   the median wire, at TT 25 °C, SS −40 °C and SS 125 °C; #20's own row
//!   (its gated read) at TT 25 °C only, for continuity with PR #294.
//! - The logic decks (2, 3a, 3b) run as #20's prefix slice: the median
//!   wire at every pick and the p90 wire where the pick holds with it.
//!   Their inputs are split into runs of a few waves (each with its own
//!   warm-up), so a run stays well under the host's memory rule.
//! - **The scope** ([`Deck::in_scope`]): the comparison with #410 uses the
//!   stage-2 picks (10 and 1 MHz) at TT 25 °C only, as the core model does,
//!   so the batches run only those points of the decks not yet complete;
//!   every point already in the cache is still read and reported. The
//!   100 MHz pick and the SS corners of decks 2 and 3b, the 155-row
//!   column at 100 MHz, and the opcode decode are a follow-up; so is 3b
//!   itself: without a fan-out tree its select line failed tracking at the
//!   10 MHz pick, and with one ([`crate::lal2_compare::BUFFERS`]) the
//!   deck does not converge (ngspice's step falls below its floor on the
//!   OR tree's first level within the first 0.4 ns, with the gear method
//!   and with `reltol` 1e-4 too).

use std::path::Path;

use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_compare as cmp;
use crate::lal2_decoder::{self as dec, Spec};
use crate::lal2_front_jobs::{self as fj, Job, Run};
use crate::lal2_logic::{Net, measured, waves};
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_prefix_report::CONDS;
use crate::lal2_rf::{self as rf, BITS};
use crate::lal2_rf_column as col;
use crate::lal2_rf_ports as ports;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_runs::Log;

/// One deck of #419.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deck {
    /// 1a: #20's row with `P` select-read ports per bit.
    Ports(usize),
    /// #20's row as merged (one gated read per bit), for continuity.
    Gated,
    /// 1b: one port's column with the thread select, its bit line of `n`
    /// rows ([`col::ARMS`], or [`col::SHORT`] to see where a line holds).
    Column(usize),
    /// 2 and 4: a decoder.
    Decoder(Spec),
    /// 3a: the 5-bit equality.
    Equality,
    /// 3b: the 32-input OR, the sign test and one select bit.
    Resolve,
}

/// Every deck, in run order.
pub fn decks() -> Vec<Deck> {
    let mut v: Vec<Deck> = ports::PORTS.iter().map(|&p| Deck::Ports(p)).collect();
    v.extend([
        Deck::Gated,
        Deck::Column(col::ARMS),
        Deck::Column(col::SHORT),
        Deck::Decoder(dec::INDEX),
        Deck::Equality,
        Deck::Resolve,
    ]);
    v
}

/// Where a deck's run sits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// The pick.
    pub pick: Pick,
    /// The condition.
    pub cond: Cond,
    /// The wire.
    pub q: Quantile,
}

impl Deck {
    /// The deck's name in keys, the report and the selection of the
    /// command.
    pub fn name(&self) -> String {
        match self {
            Deck::Ports(p) => format!("1a-p{p}"),
            Deck::Gated => "1a-gated".into(),
            Deck::Column(n) if *n == col::ARMS => "1b".into(),
            Deck::Column(n) => format!("1b-a{n}"),
            Deck::Decoder(s) => s.unit.into(),
            Deck::Equality => "eq5".into(),
            Deck::Resolve => "or32".into(),
        }
    }

    /// Whether this is a logic deck (run as the prefix slice).
    pub fn logic(&self) -> bool {
        matches!(self, Deck::Decoder(_) | Deck::Equality | Deck::Resolve)
    }

    /// The points it runs at.
    pub fn points(&self) -> Vec<Point> {
        let mut v = Vec::new();
        for pick in PICKS {
            let wires: &[Quantile] = if self.logic() {
                pick.wires
            } else {
                &[Quantile::Median]
            };
            for &q in wires {
                for cond in CONDS {
                    let all = !matches!(self, Deck::Gated | Deck::Column(col::SHORT));
                    if all || cond == Cond::TYPICAL {
                        v.push(Point { pick, cond, q });
                    }
                }
            }
        }
        v
    }

    /// Whether a batch runs point `p` ([`decks`]' scope; see the module
    /// notes).
    pub fn in_scope(&self, p: &Point) -> bool {
        let stage2 = p.pick.hz < 50e6;
        match self {
            Deck::Column(n) if *n == col::ARMS => stage2,
            Deck::Decoder(_) => stage2 && p.cond == Cond::TYPICAL,
            // with its fan-out tree the deck does not converge (ngspice
            // stalls on the OR tree's first level at start); a follow-up
            Deck::Resolve => false,
            _ => true,
        }
    }

    /// The points in scope.
    pub fn planned(&self) -> Vec<Point> {
        self.points()
            .into_iter()
            .filter(|p| self.in_scope(p))
            .collect()
    }

    /// The net of a logic deck.
    pub fn net(&self) -> Option<Net> {
        match self {
            Deck::Decoder(s) => Some(s.net()),
            Deck::Equality => Some(cmp::equality()),
            Deck::Resolve => Some(cmp::resolve()),
            _ => None,
        }
    }

    /// A logic deck's inputs, run by run.
    pub fn parts(&self) -> Vec<Vec<Vec<bool>>> {
        match self {
            Deck::Decoder(s) => s.parts(),
            Deck::Equality => cmp::parts(&cmp::equality_inputs(), 40),
            Deck::Resolve => cmp::parts(&cmp::resolve_inputs(), 10),
            _ => Vec::new(),
        }
    }

    /// The chains of one point: one per run.
    pub fn chains(&self, t: &Timing) -> Vec<Chain> {
        match self {
            Deck::Ports(p) => vec![ports::chain(t, *p)],
            Deck::Gated => vec![rf::chain(t)],
            Deck::Column(n) => vec![col::chain(*n)],
            _ => {
                let net = self.net().expect("a logic deck");
                self.parts()
                    .iter()
                    .map(|p| net.chain(&waves(p, 3)))
                    .collect()
            }
        }
    }

    /// The estimated peak memory of one run, bytes: about 15% over the
    /// largest process measured on MSIGaming (issue #419, 2026-11-09, GNU
    /// time's maximum resident set): 1a 160 / 252 / 365 MB at 1 / 5 / 10
    /// ports, #20's row 152 MB, the 155-row column 522 MB (the 31-row one
    /// 367 MB), the decoder 968 MB a part, the equality 436 MB alone, the
    /// resolve 1.15 GB (a probe).
    pub fn bytes(&self) -> u64 {
        let mib = match self {
            Deck::Ports(p) => 200 + 40 * *p as u64,
            Deck::Gated => 204,
            Deck::Column(_) => 600,
            Deck::Decoder(_) => 1120,
            Deck::Resolve => 1330,
            Deck::Equality => 500,
        };
        mib << 20
    }

    /// Runs at once.
    pub fn workers(&self) -> usize {
        if self.bytes() > 800 << 20 { 1 } else { 2 }
    }
}

/// One point's runs of a deck.
#[derive(Debug, Clone)]
pub struct DeckRun {
    /// The deck.
    pub deck: Deck,
    /// The point.
    pub at: Point,
    /// Each run with its chain.
    pub runs: Vec<(Chain, Run)>,
}

/// Run (at most `limit` new runs of) `deck` at every point; the points
/// whose runs are all in the cache come back.
pub fn run(
    tools: &Path,
    cache: &mut Cache,
    deck: Deck,
    limit: usize,
    log: Log,
) -> Result<Vec<DeckRun>, String> {
    // a batch runs only the points in scope; a read of the cache, all
    let points = if limit > 0 {
        deck.planned()
    } else {
        deck.points()
    };
    let chains: Vec<Vec<Chain>> = points
        .iter()
        .map(|p| deck.chains(&Timing::new(p.pick.vdd, p.pick.ramp)))
        .collect();
    let mut jobs = Vec::new();
    let mut what = Vec::new();
    for (i, (p, cs)) in points.iter().zip(&chains).enumerate() {
        for (k, chain) in cs.iter().enumerate() {
            chain.check()?;
            jobs.push(Job {
                key: format!(
                    "front {} {} {} {} {} {:e} {} part{k}",
                    deck.name(),
                    p.pick.flavor.lib(),
                    p.cond.corner,
                    p.cond.temp,
                    p.pick.vdd,
                    p.pick.ramp,
                    p.q.name()
                ),
                chain,
                cond: p.cond,
                flavor: p.pick.flavor,
                t: Timing::new(p.pick.vdd, p.pick.ramp),
                wiring: wiring(p.q)?,
                bytes: deck.bytes(),
            });
            what.push((i, k));
        }
    }
    let done = fj::run_jobs(tools, cache, &jobs, deck.workers(), limit, log)?;
    let mut out = Vec::new();
    for (i, (p, cs)) in points.iter().zip(&chains).enumerate() {
        let runs: Vec<(Chain, Run)> = done
            .iter()
            .filter(|(j, _)| what[*j].0 == i)
            .map(|(j, r)| (cs[what[*j].1].clone(), r.clone()))
            .collect();
        if runs.len() == cs.len() {
            out.push(DeckRun { deck, at: *p, runs });
        }
    }
    Ok(out)
}

/// Energies, joules: own (rail taps, the supply where it applies) and
/// delivered by the clocks (per unit, [`crate::lal2_front_jobs`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct E {
    /// Own.
    pub own: f64,
    /// Delivered.
    pub dlv: f64,
}

impl std::ops::Add for E {
    type Output = E;
    fn add(self, o: E) -> E {
        E {
            own: self.own + o.own,
            dlv: self.dlv + o.dlv,
        }
    }
}

impl std::ops::Sub for E {
    type Output = E;
    fn sub(self, o: E) -> E {
        E {
            own: self.own - o.own,
            dlv: self.dlv - o.dlv,
        }
    }
}

impl E {
    /// Scaled by `k`.
    pub fn times(self, k: f64) -> E {
        E {
            own: self.own * k,
            dlv: self.dlv * k,
        }
    }
}

/// Unit `u`'s energy in cycle `c` (from 1) of `r` on `chain` (a stage's
/// own taps; a load's own energy is only in the loads' sum).
pub fn unit_at(chain: &Chain, r: &Run, u: &str, c: usize) -> E {
    E {
        own: r.o.unit(u).map_or(0.0, |x| x.by_cycle[c - 1][1]),
        dlv: r.dlv_at(chain, u, c),
    }
}

/// The mean over `cycles` of the sum over `units`.
pub fn mean(chain: &Chain, r: &Run, units: &[String], cycles: &[usize]) -> E {
    let mut e = E::default();
    for &c in cycles {
        for u in units {
            e = e + unit_at(chain, r, u, c);
        }
    }
    e.times(1.0 / cycles.len() as f64)
}

/// The loads' energy, the mean over `cycles`.
pub fn loads(chain: &Chain, r: &Run, cycles: &[usize]) -> E {
    let names: Vec<String> = chain
        .loads
        .iter()
        .map(|l| crate::lal2_chain::load_out(&l.from))
        .collect();
    let dlv = mean(chain, r, &names, cycles).dlv;
    let own = cycles
        .iter()
        .map(|&c| r.o.by_cycle[c - 1].loads)
        .sum::<f64>()
        / cycles.len() as f64;
    E { own, dlv }
}

/// A point's figures.
#[derive(Debug, Clone, PartialEq)]
pub enum Figures {
    /// 1a and #20's row: per held bit per hold cycle, by group of
    /// [`ports::GROUPS`] (the gated row's read stage in the second); the
    /// read and the write per row above hold (own).
    Ports {
        /// Per group.
        hold: [E; 3],
        /// #20's operation energies.
        ops: rf::Ops,
    },
    /// 1b, per cycle.
    Column {
        /// A selected thread-select row: its AND and its two copies.
        sel: [E; 2],
        /// An unselected row.
        unsel: [E; 2],
        /// Column 0 (its arms) in a cycle with no read.
        idle: E,
        /// Column 0's read above its idle cycle.
        read: E,
        /// A word-line column ([`col::ROWS`] arms) with no read.
        short: E,
        /// A sense stage with no read, and its read above that.
        sense: [E; 2],
    },
    /// A logic deck, per cycle: logic stages, copy stages, reader stages.
    Logic {
        /// Per group.
        e: [E; 3],
        /// Of the logic and copy stages, the resolve's select bit (`sel`
        /// and its copies; 0 elsewhere).
        sel: E,
        /// Of the logic and copy stages, the resolve's fan-out buffers
        /// (`gb…` and their copies; 0 elsewhere).
        fan: E,
    },
}

/// The figures of `d`.
pub fn figures(d: &DeckRun) -> Figures {
    let (chain, r) = &d.runs[0];
    match d.deck {
        Deck::Ports(_) | Deck::Gated => {
            let (hold, _, _) = rf::spans();
            let mut g = [E::default(); 3];
            for (k, x) in g.iter_mut().enumerate().take(2) {
                let us: Vec<String> = fj::metered(chain)
                    .into_iter()
                    .filter(|u| ports::group(u) == Some(k))
                    .collect();
                *x = mean(chain, r, &us, &hold).times(1.0 / BITS as f64);
            }
            g[2] = loads(chain, r, &hold).times(1.0 / BITS as f64);
            Figures::Ports {
                hold: g,
                ops: rf::Ops::of(&r.o),
            }
        }
        Deck::Column(_) => column(chain, r),
        _ => {
            let net = d.deck.net().expect("a logic deck");
            let logic: Vec<String> = net
                .gates
                .iter()
                .map(|g| crate::lal2_logic::name(&g.name, 0))
                .collect();
            let mut e = [E::default(); 3];
            let mut sel = E::default();
            let mut fan = E::default();
            let mut n = 0usize;
            for (chain, r) in &d.runs {
                let cs: Vec<usize> = measured(chain.waves() - 4).collect();
                let readers = net.readers();
                let all = fj::metered(chain);
                let (l, c): (Vec<String>, Vec<String>) = all
                    .into_iter()
                    .filter(|u| fj::is_stage(chain, u) && !readers.contains(u))
                    .partition(|u| logic.contains(u));
                let k = cs.len() as f64;
                let supply = E {
                    own: r.o.supply.net() / r.o.cycles as f64,
                    dlv: 0.0,
                };
                e[0] = e[0] + (mean(chain, r, &l, &cs) + supply).times(k);
                e[1] = e[1] + mean(chain, r, &c, &cs).times(k);
                e[2] = e[2] + mean(chain, r, &readers, &cs).times(k);
                let s: Vec<String> = fj::units_with(chain, &["sel"]);
                let s: Vec<String> = s
                    .into_iter()
                    .filter(|u| fj::is_stage(chain, u) && !readers.contains(u))
                    .collect();
                sel = sel + mean(chain, r, &s, &cs).times(k);
                let b: Vec<String> = fj::units_with(chain, &["gb"])
                    .into_iter()
                    .filter(|u| fj::is_stage(chain, u) && !readers.contains(u))
                    .collect();
                fan = fan + mean(chain, r, &b, &cs).times(k);
                n += cs.len();
            }
            Figures::Logic {
                e: e.map(|x| x.times(1.0 / n as f64)),
                sel: sel.times(1.0 / n as f64),
                fan: fan.times(1.0 / n as f64),
            }
        }
    }
}

fn column(chain: &Chain, r: &Run) -> Figures {
    let idle = col::idle();
    let reads: Vec<usize> = col::READS.iter().map(|x| x.0).collect();
    let parts = |k: usize| {
        let s = col::select(k);
        [vec![s[0].clone()], vec![s[1].clone(), s[2].clone()]]
    };
    let (mut sel, mut unsel) = ([E::default(); 2], [E::default(); 2]);
    let (mut ns, mut nu) = (0.0, 0.0);
    for c in 1..rf::CYCLES {
        for k in 0..col::ROWS {
            let p = parts(k);
            let e = [0, 1].map(|i| mean(chain, r, &p[i], &[c]));
            if col::read_in(c as isize) == Some(k) {
                sel = [sel[0] + e[0], sel[1] + e[1]];
                ns += 1.0;
            } else {
                unsel = [unsel[0] + e[0], unsel[1] + e[1]];
                nu += 1.0;
            }
        }
    }
    let b0 = [col::bit_line(0)];
    let shorts: Vec<String> = (1..col::WORD).map(col::bit_line).collect();
    let i0 = mean(chain, r, &b0, &idle);
    let s_idle = loads(chain, r, &idle).times(1.0 / col::WORD as f64);
    let s_read = loads(chain, r, &reads).times(1.0 / col::WORD as f64);
    Figures::Column {
        sel: sel.map(|e| e.times(1.0 / ns)),
        unsel: unsel.map(|e| e.times(1.0 / nu)),
        idle: i0,
        read: mean(chain, r, &b0, &reads) - i0,
        short: mean(chain, r, &shorts, &idle).times(1.0 / shorts.len() as f64),
        sense: [s_idle, s_read - s_idle],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_of_runs() {
        let n: Vec<(String, usize)> = decks()
            .iter()
            .map(|d| (d.name(), d.points().len()))
            .collect();
        let want = [
            ("1a-p1", 9),
            ("1a-p5", 9),
            ("1a-p10", 9),
            ("1a-gated", 3),
            ("1b", 9),
            ("1b-a31", 3),
            ("dec5_31", 15),
            ("eq5", 15),
            ("or32", 15),
        ];
        assert_eq!(n, want.map(|(a, b)| (a.to_string(), b)));
        let t = Timing::new(0.7, 10e-9);
        let runs: Vec<usize> = decks().iter().map(|d| d.chains(&t).len()).collect();
        assert_eq!(runs, [1, 1, 1, 1, 1, 1, 4, 1, 4]);
        let planned: Vec<usize> = decks().iter().map(|d| d.planned().len()).collect();
        assert_eq!(planned, [9, 9, 9, 3, 6, 3, 4, 15, 0]);
        assert!(
            decks()
                .iter()
                .all(|d| d.workers() as u64 * d.bytes() <= 1400 << 20)
        );
    }
}
