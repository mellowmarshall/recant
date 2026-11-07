//! The ngspice runs of the bank co-simulation (issue #295): what every run
//! at a pick shares ([`Ctx`]), the block on the target wave, the
//! co-simulation decks run with their banked rails (open loop or with the
//! controller in the loop, [`crate::bank_loop`]), all through the run store
//! ([`crate::bank_cosim_wire`]): each batch stored as it ends, the analysis
//! run on what the store holds.

use crate::bank::Design;
use crate::bank_cosim::{self as bc, BlockCycle, Drive, Pattern, Split};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_cosim_run::{BLOCK_WAVES, design};
use crate::bank_cosim_wire as wire;
use crate::bank_loop::{self, Gains};
use crate::bank_trace::Stage;
use crate::clocks::{TICKS, Timing};
use crate::energy::Table;
use crate::lal2_chain::Wiring;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run::{self as cr, Outcome};
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::{Run, steered, transient};
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::WORKERS;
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

/// One run: its store key, its chain's checked units, the waveform
/// columns the analysis reads, the run.
pub(crate) struct Job<'a> {
    pub(crate) key: String,
    pub(crate) names: Vec<String>,
    pub(crate) cols: Vec<String>,
    pub(crate) run: Box<dyn FnOnce() -> Result<(Outcome, Table), String> + Send + 'a>,
}

/// Run `jobs` through the run store `dir`, [`WORKERS`] at a time, each
/// batch stored as it ends: a stopped test resumes from there. The
/// analysis runs on what comes back, stored or new.
pub(crate) fn through(dir: &Path, jobs: Vec<Job<'_>>) -> Result<Vec<(Outcome, Table)>, String> {
    let mut out = Vec::new();
    let mut todo = Vec::new();
    for (i, j) in jobs.into_iter().enumerate() {
        let path = dir.join(format!("{}.bin", j.key));
        // a stored run without every column this job reads is a miss
        let hit = wire::load(&path, &j.names)
            .filter(|(_, tab)| j.cols.iter().all(|c| tab.contains_key(c)));
        if hit.is_none() {
            todo.push((i, path, j.cols, j.names, j.run));
        }
        out.push(hit);
    }
    let mut todo = todo.into_iter();
    loop {
        let batch: Vec<_> = todo.by_ref().take(WORKERS).collect();
        if batch.is_empty() {
            break;
        }
        let (meta, runs): (Vec<_>, Vec<_>) = batch
            .into_iter()
            .map(|(i, p, c, n, r)| ((i, p, c, n), r))
            .unzip();
        let done: Vec<Result<(Outcome, Table), String>> = std::thread::scope(|s| {
            let hs: Vec<_> = runs
                .into_iter()
                .map(|f| s.spawn(recant_meter::carry(f)))
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("a run thread"))
                .collect()
        });
        for ((i, path, cols, names), r) in meta.into_iter().zip(done) {
            let (o, tab) = r?;
            let bytes = wire::encode(&o, &tab, &cols)?;
            wire::save(&path, &bytes)?;
            // the analysis reads what the store holds, new or stored, so a
            // drive built from it (and the deck it goes into) is the same
            out[i] = wire::decode(&bytes, &names);
        }
    }
    Ok(out.into_iter().map(|x| x.expect("every job ran")).collect())
}

/// The block job of pattern `p`.
pub(crate) fn block_job<'a>(b: &'a Bench, t: &'a Timing, w: &'a Wiring, p: Pattern) -> Job<'a> {
    let chain = px::chain(&p.waves(BLOCK_WAVES));
    let body = cr::deck(&chain, &b.setup.pair, t, Some(w));
    Job {
        key: wire::key("block", p.name(), &body),
        names: cr::unit_names(&chain),
        cols: std::iter::once("time".to_string())
            .chain((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]))
            .collect(),
        run: Box::new(move || {
            chain.check()?;
            let pair = &b.setup.pair;
            let built = chain.build(pair, Some(w));
            let n = chain.waves();
            let v = cr::vectors(&chain, t, &built.taps);
            let title = format!("bank co-sim block, {}", p.name());
            let stop = n as f64 * t.cycle();
            let tab = transient(
                b.tools(),
                &title,
                b.setup.temp,
                t.vdd,
                &body,
                stop,
                cr::tmax(t),
                &v,
            )?;
            s2lal_checks::rails(&tab, t, n)?;
            Ok((cr::check(&tab, t, &chain, &built)?, tab))
        }),
    }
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
    let chain = px::chain(&p.waves(waves));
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
    let est: Vec<String> = phs
        .iter()
        .flat_map(|&ph| bank_loop::columns(d, ph))
        .collect();
    let all = format!("{body}{}{}", steer.0, steer.1);
    Ok(Job {
        key: wire::key("cosim", &format!("{} {tag} {waves}", p.name()), &all),
        names: cr::unit_names(&chain),
        cols: cols.iter().chain(&est).cloned().collect(),
        run: Box::new(move || {
            let built = chain.build(pair, Some(w));
            let mut v = cr::vectors(&chain, t, &built.taps);
            extend_new(&mut v, cols);
            let title = format!("bank co-sim, {}", p.name());
            let once = |tmax: f64| {
                let r = Run {
                    title: &title,
                    temp: b.setup.temp,
                    vdd: t.vdd,
                    tstop: n as f64 * t.cycle(),
                    tmax,
                };
                steered(b.tools(), &r, &body, (&steer.0, &steer.1), &v)
            };
            // as `transient`: one retry at half the step after "timestep
            // too small"
            let tmax = cr::tmax(t).min(t.cycle() / bc::STEPS as f64);
            let (mut tab, out) = match once(tmax) {
                Err(e) if e.contains("Timestep too small") => {
                    once(0.5 * tmax).map_err(|e2| format!("{e2}\n(after a first failure: {e})"))?
                }
                r => r?,
            };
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
}

impl Ctx {
    /// Pick `i` (0: 10 MHz, 1: 1 MHz) with the tools at `tools`, the bench
    /// cached in the run store `dir`.
    pub fn new(tools: &Path, dir: &Path, i: usize) -> Result<Ctx, String> {
        let pk = px::PICKS[i];
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut cache = Cache::open(Some(dir.join("bench.tsv")))?;
        let bench = vf::bench(tools, &mut cache, pk.flavor, Cond::TYPICAL)?;
        let stage = Stage::of_data()?;
        let design = design(i, &stage);
        if (design.pick.f - pk.hz).abs() > 1e-6 * pk.hz || (design.pick.vdd - pk.vdd).abs() > 1e-9 {
            return Err("the bank's pick is not the chain's".into());
        }
        Ok(Ctx {
            bench,
            wiring: wiring(Quantile::Median)?,
            timing: bc::timing(&pk),
            stage,
            design,
        })
    }

    /// Every pattern on the target wave, through the run store `dir`.
    pub fn blocks(&self, dir: &Path) -> Result<Vec<Block>, String> {
        let (b, t, w) = (&self.bench, &self.timing, &self.wiring);
        let jobs = Pattern::ALL
            .iter()
            .map(|&p| block_job(b, t, w, p))
            .collect();
        Pattern::ALL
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
}

/// The block run of pattern `p` in `blocks`.
pub fn block_of(blocks: &[Block], p: Pattern) -> &Block {
    blocks
        .iter()
        .find(|x| x.pattern == p)
        .expect("every pattern")
}
