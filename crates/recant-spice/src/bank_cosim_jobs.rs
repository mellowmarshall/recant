//! The ngspice runs of the bank co-simulation (issue #295): what every run
//! at a pick shares ([`Ctx`]), the block on the target wave, the
//! co-simulation decks run with their banked rails (open loop or with the
//! controller in the loop, [`crate::bank_loop`]), all through the run store
//! ([`crate::bank_cosim_wire`]) by the scheduler
//! ([`crate::bank_cosim_sched`]): each run stored as it ends, the analysis
//! run on what the store holds.

use crate::bank::{Cx, Design};
use crate::bank_cosim::{self as bc, BlockCycle, Drive, Pattern, Split};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_cosim_run::{BLOCK_WAVES, design};
use crate::bank_cosim_sched as sched;
pub(crate) use crate::bank_cosim_sched::{Job, through};
use crate::bank_cosim_wire as wire;
use crate::bank_loop::{self, Gains};
use crate::bank_trace::Stage;
use crate::clocks::{TICKS, Timing};
use crate::deck::Tools;
use crate::lal2_chain::Wiring;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run::{self as cr, Outcome};
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::{Run, steered};
use crate::vdd_flavor::{self as vf, Cond};
use std::path::Path;

/// The block on the target wave.
#[derive(Debug, Clone)]
pub struct Block {
    /// The pattern.
    pub pattern: Pattern,
    /// The chain checks.
    pub outcome: Outcome,
    /// Per cycle from cycle 1, on [`bc::PHASE`]'s rail.
    pub cycles: Vec<BlockCycle>,
    /// Per cycle from cycle 1, on every phase's rail (phase order).
    pub rails: Vec<Vec<BlockCycle>>,
}

/// The store-key text of `deck` at `cond`: the deck itself at
/// [`Cond::TYPICAL`] with a kept card (so the runs stored before #494 still
/// replay), else the deck with the temperature and the model card appended
/// (a corner, or a refit `TT` card or another BSIM-CMG binary:
/// [`crate::bank_card_key::at`]).
pub fn cond_deck(tools: &Tools, cond: Cond, deck: &str) -> Result<String, String> {
    Ok(match crate::bank_card_key::at(tools, cond)? {
        None => deck.to_string(),
        // the corner is in the card's text; the format is the stored runs' key
        Some(card) => format!("{deck}\n* temp {}\n{card}", cond.temp),
    })
}

/// The block job of pattern `p` at `cond` (`balanced`: the data-balanced
/// cells, [`crate::lal2_chain::Chain::balanced`]).
pub(crate) fn block_job<'a>(
    b: &'a Bench,
    cond: Cond,
    t: &'a Timing,
    w: &'a Wiring,
    (p, balanced): (Pattern, bool),
) -> Result<Job<'a>, String> {
    let mut chain = px::chain(&p.waves(BLOCK_WAVES));
    chain.balanced = balanced;
    let body = cr::deck(&chain, &b.setup.pair, t, Some(w));
    let key_deck = cond_deck(b.tools(), cond, &body)?;
    Ok(Job {
        key: wire::key("block", p.name(), &key_deck),
        names: cr::unit_names(&chain),
        bytes: sched::block_peak(chain.waves()),
        cols: std::iter::once("time".to_string())
            .chain((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]))
            .collect(),
        run: Box::new(move || {
            chain.check()?;
            let pair = &b.setup.pair;
            let built = chain.build(pair, Some(w));
            let n = chain.waves();
            let v = cr::vectors(&chain, t, &built.taps);
            let r = Run {
                title: &format!("bank co-sim block, {}", p.name()),
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: n as f64 * t.cycle(),
                tmax: cr::tmax(t),
                saved: Some(&[]),
            };
            let tab = steered(b.tools(), &r, &body, ("", ""), &v)?.0;
            s2lal_checks::rails(&tab, t, n)?;
            Ok((cr::check(&tab, t, &chain, &built)?, tab))
        }),
    })
}

/// A banked rail of a co-simulation: the phase, its split and its
/// steady-state drive.
#[derive(Debug, Clone)]
pub struct Banked {
    /// The phase.
    pub ph: usize,
    /// The split.
    pub split: Split,
    /// The drive (with a controller: its start).
    pub drive: Drive,
    /// The controller in the loop, if any ([`crate::bank_loop`]).
    pub control: Option<Gains>,
    /// The node's even start ([`crate::bank_cosim_deck::Rail::even`]).
    pub even: Option<[Cx; 3]>,
}

/// An undriven resonator's share (a trap, [`crate::bank_even::trap`]) of
/// a co-simulation run's peak per simulated cycle, bytes (measured: 24
/// traps on eight rails added 104 MiB over 7 cycles, 0.62 MiB each).
pub const TRAP_CYCLE: u64 = 3 << 18;

/// [`sched::cosim_peak`] with `traps` undriven resonators on each rail.
pub fn trapped_peak(rails: usize, cycles: usize, traps: usize) -> u64 {
    sched::cosim_peak(rails, cycles) + (cycles * rails * traps) as u64 * TRAP_CYCLE
}

/// The co-simulation job of pattern `p` over `waves` waves with the rails
/// `rails` banked (store label `tag`).
pub(crate) fn cosim_job<'a>(
    cx: &'a Ctx,
    rails: &'a [Banked],
    (p, waves): (Pattern, usize),
    tag: &str,
) -> Result<Job<'a>, String> {
    let (b, t, w, d) = (&cx.bench, &cx.timing, &cx.wiring, &cx.design);
    let mut chain = px::chain(&p.waves(waves));
    chain.balanced = cx.balanced;
    let pair = &b.setup.pair;
    let decked: Vec<Rail> = rails
        .iter()
        .map(|r| Rail {
            ph: r.ph,
            split: &r.split,
            drive: match r.control {
                Some(_) => bank_loop::lines(d, t, r.ph, &r.drive),
                None => deck::sines(d, t, r.ph, &r.drive),
            },
            even: r.even,
        })
        .collect();
    let body = deck::deck(&cr::deck(&chain, pair, t, Some(w)), d, t, &decked)?;
    let looped: Vec<(usize, &Drive)> = rails
        .iter()
        .filter(|r| r.control.is_some())
        .map(|r| (r.ph, &r.drive))
        .collect();
    let gains = rails.iter().find_map(|r| r.control);
    if rails
        .iter()
        .any(|r| r.control.is_some_and(|g| Some(g) != gains))
    {
        return Err("one set of gains per run".into());
    }
    let n = chain.waves();
    let steer = gains.map_or((String::new(), String::new()), |g| {
        bank_loop::script(d, t, &looped, n, g)
    });
    let mut cols = vec!["time".to_string()];
    for r in rails {
        cols.extend(deck::vectors(d, r.ph, &r.split));
    }
    let phs: Vec<usize> = looped.iter().map(|x| x.0).collect();
    let read = bank_loop::reads(d, &phs);
    let est: Vec<String> = phs
        .iter()
        .flat_map(|&ph| bank_loop::columns(d, ph))
        .collect();
    let all = cond_deck(b.tools(), cx.cond, &format!("{body}{}{}", steer.0, steer.1))?;
    Ok(Job {
        key: wire::key("cosim", &format!("{} {tag} {waves}", p.name()), &all),
        names: cr::unit_names(&chain),
        cols: cols.iter().chain(&est).cloned().collect(),
        bytes: trapped_peak(rails.len(), n, d.res.len() - d.bank.harmonics().count()),
        run: Box::new(move || {
            let built = chain.build(pair, Some(w));
            let mut v = cr::vectors(&chain, t, &built.taps);
            extend_new(&mut v, cols);
            let r = Run {
                title: &format!("bank co-sim, {}", p.name()),
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: n as f64 * t.cycle(),
                tmax: cr::tmax(t).min(t.cycle() / bc::STEPS as f64),
                saved: Some(&read),
            };
            let (mut tab, out) = steered(b.tools(), &r, &body, (&steer.0, &steer.1), &v)?;
            for ph in phs {
                bank_loop::record(&out, d, ph, &mut tab)?;
            }
            Ok((cr::check(&tab, t, &chain, &built)?, tab))
        }),
    })
}

/// `v` with the vectors of `more` it does not hold yet.
pub(crate) fn extend_new(v: &mut Vec<String>, more: Vec<String>) {
    for x in more {
        if !v.contains(&x) {
            v.push(x);
        }
    }
}

/// What every run at one pick shares.
pub struct Ctx {
    /// Corner and temperature condition of `bench`.
    pub cond: Cond,
    /// The cell bench.
    pub bench: Bench,
    /// The wires.
    pub wiring: Wiring,
    /// The timing on the bank's target wave.
    pub timing: Timing,
    /// #18's stage.
    pub stage: Stage,
    /// The bank.
    pub design: Design,
    /// The block's cells data-balanced (issue #370).
    pub balanced: bool,
}

impl Ctx {
    /// Pick `i` (0: 10 MHz, 1: 1 MHz) at [`Cond::TYPICAL`] with the tools at
    /// `tools`, the bench cached in the run store `dir`.
    pub fn new(tools: &Path, dir: &Path, i: usize) -> Result<Ctx, String> {
        Self::new_at(tools, dir, i, Cond::TYPICAL)
    }

    /// Pick `i` at process/temperature condition `cond`.
    pub fn new_at(tools: &Path, dir: &Path, i: usize, cond: Cond) -> Result<Ctx, String> {
        let pk = px::PICKS[i];
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut cache = Cache::open(Some(dir.join("bench.tsv")))?;
        let bench = vf::bench(tools, &mut cache, pk.flavor, cond)?;
        let stage = Stage::of_data()?;
        let design = design(i, &stage);
        if (design.pick.f - pk.hz).abs() > 1e-6 * pk.hz || (design.pick.vdd - pk.vdd).abs() > 1e-9 {
            return Err("the bank's pick is not the chain's".into());
        }
        Ok(Ctx {
            cond,
            bench,
            wiring: wiring(Quantile::Median)?,
            timing: bc::timing(&pk),
            stage,
            design,
            balanced: false,
        })
    }

    /// The same runs with the data-balanced block
    /// ([`crate::lal2_chain::Chain::balanced`]).
    pub fn balanced(self) -> Ctx {
        Ctx {
            balanced: true,
            ..self
        }
    }

    /// Selected `patterns` on the target wave, through the run store `dir`.
    pub fn blocks_for(&self, dir: &Path, patterns: &[Pattern]) -> Result<Vec<Block>, String> {
        let (b, t, w) = (&self.bench, &self.timing, &self.wiring);
        let jobs = patterns
            .iter()
            .map(|&p| block_job(b, self.cond, t, w, (p, self.balanced)))
            .collect::<Result<Vec<_>, _>>()?;
        patterns
            .iter()
            .zip(through(dir, jobs)?)
            .map(|(&pattern, (outcome, tab))| {
                let rails = (0..TICKS)
                    .map(|p| bc::block_cycles(&tab, t, p, BLOCK_WAVES + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Block {
                    pattern,
                    outcome,
                    cycles: rails[bc::PHASE].clone(),
                    rails,
                })
            })
            .collect()
    }

    /// Every pattern on the target wave, through the run store `dir`.
    pub fn blocks(&self, dir: &Path) -> Result<Vec<Block>, String> {
        self.blocks_for(dir, &Pattern::ALL)
    }

    /// Pattern `p` measured across custom `timings` (e.g. [`crate::clocks::Shape::Evens`]),
    /// through the run store `dir`.
    pub fn blocks_at(
        &self,
        dir: &Path,
        p: Pattern,
        timings: &[Timing],
    ) -> Result<Vec<Block>, String> {
        let (b, w) = (&self.bench, &self.wiring);
        let jobs = timings
            .iter()
            .map(|t| block_job(b, self.cond, t, w, (p, self.balanced)))
            .collect::<Result<Vec<_>, _>>()?;
        timings
            .iter()
            .zip(through(dir, jobs)?)
            .map(|(t, (outcome, tab))| {
                let rails = (0..TICKS)
                    .map(|ph| bc::block_cycles(&tab, t, ph, BLOCK_WAVES + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Block {
                    pattern: p,
                    outcome,
                    cycles: rails[bc::PHASE].clone(),
                    rails,
                })
            })
            .collect()
    }
}

/// The block run of pattern `p` in `blocks`.
pub fn block_of(blocks: &[Block], p: Pattern) -> &Block {
    blocks
        .iter()
        .find(|x| x.pattern == p)
        .expect("every pattern")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trapped_estimate_covers_the_measured_peak() {
        // eight rails with three traps each, 7 cycles: measured 621 MiB
        // (the same deck without traps: 517 MiB)
        let mib = 1u64 << 20;
        assert_eq!(TRAP_CYCLE, 3 * mib / 4);
        let est = trapped_peak(8, 7, 3);
        assert!(est >= 621 * mib && est / 2 <= 621 * mib, "{}", est / mib);
        assert_eq!(trapped_peak(8, 7, 0), sched::cosim_peak(8, 7));
    }
}
