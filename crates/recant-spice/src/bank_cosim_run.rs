//! The runs and the measurements of the bank co-simulation
//! ([`crate::bank_cosim`], issue #295) at one #290 pick.
//!
//! 1. **The block on the target wave** (every pattern): the prefix slice
//!    with all eight phases ideal on the bank's target wave. Its chain
//!    checks (function, tracking on the bank's own edges, the adiabatic
//!    rule, the rail taps) and its `φ3` current per cycle: harmonics,
//!    delivered and recovered energy.
//! 2. **The split** from the random pattern's mean fundamental current.
//! 3. **The co-simulations**: the bank on `φ3` with the drive locked to
//!    each pattern's measured mean current, and (random pattern) with
//!    #18's feed-forward from the R–C trim. The chain checks again, the
//!    node's harmonics and wave error per cycle, the energy account and its
//!    balance.
//! 4. **The model**: #18's exact steps with its R–C rail of `C_REF`
//!    ([`model`]), and the lock model fed the block's per-cycle load
//!    ([`feed`]).
//!
//! **η** ([`Eta`]) takes #18's account per cycle: clock loss = motional
//! loss + the driver's loss on the energy the sustainer must replace (the
//! motional loss plus the load's net energy, at the driver's two
//! efficiencies) + the controller; on #142's basis over `C_T V²` with
//! `C_T` = the bank's `C₀` + `C_REF`, and over the energy delivered to
//! the rail load. Two bounds of the load's net energy: one phase as run
//! ([`Eta::of_cosim`]: all the block does not give back on `φ3`; a design
//! with one-way drivers whose rails do not balance can lose more) and the
//! balanced-rail estimate ([`Eta::balanced`]: the block's net over all
//! eight clocks). The final value waits on the 8-phase item.
//!
//! **Store.** Every ngspice run keeps its chain outcome and the columns the
//! analysis reads ([`crate::bank_cosim_wire`]); the analysis runs again on
//! every read.

use crate::bank::{self, C_REF, Cx, Design, Load, QModel};
use crate::bank_cosim::{self as bc, BlockCycle, CoCycle, Drive, Pattern, Split};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_cosim_wire as wire;
use crate::bank_lock::{self as bl, BALLAST, Ballast, SUSTAINER};
use crate::bank_sim::{self, Plan};
use crate::bank_trace::{self, End, Stage};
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
use crate::s2lal_tran::transient;
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::WORKERS;
use std::path::Path;

/// Pattern waves of a block run.
pub const BLOCK_WAVES: usize = 16;

/// Pattern waves of a co-simulation.
pub const COSIM_WAVES: usize = 6;

/// Time steps per cycle of the model runs (#18's report).
pub const MODEL_STEPS: usize = 320;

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

/// One co-simulation.
#[derive(Debug, Clone)]
pub struct Cosim {
    /// The pattern.
    pub pattern: Pattern,
    /// Driven by #18's feed-forward (not the locked drive).
    pub model_drive: bool,
    /// The drive.
    pub drive: Drive,
    /// The chain checks.
    pub outcome: Outcome,
    /// Per cycle from cycle 1.
    pub cycles: Vec<CoCycle>,
}

/// Everything at one pick.
#[derive(Debug, Clone)]
pub struct PickRun {
    /// The bank (#18's design for its R–C rail).
    pub design: Design,
    /// #18's stage.
    pub stage: Stage,
    /// The split.
    pub split: Split,
    /// The block runs, [`Pattern::ALL`] order.
    pub blocks: Vec<Block>,
    /// The co-simulations.
    pub cosims: Vec<Cosim>,
}

/// #18's bank at pick `i` for its R–C rail of `C_REF`.
pub fn design(i: usize, stage: &Stage) -> Design {
    let data = Load {
        c: C_REF,
        tau: stage.tau,
    };
    let none = Load {
        c: 0.0,
        tau: stage.tau,
    };
    Design::new(bank::PICKS[i], (data, none), QModel::Equal)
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
        let hit = wire::load(&path, &j.names);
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
    /// The drive.
    pub drive: Drive,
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
            drive: deck::sines(d, t, r.ph, &r.drive),
        })
        .collect();
    let body = deck::deck(&cr::deck(&chain, pair, t, Some(w)), d, t, &decked)?;
    let mut cols = vec!["time".to_string()];
    for r in rails {
        cols.extend(deck::vectors(d, r.ph, &r.split));
    }
    Ok(Job {
        key: wire::key("cosim", &format!("{} {tag} {waves}", p.name()), &body),
        names: cr::unit_names(&chain),
        cols: cols.clone(),
        run: Box::new(move || {
            let built = chain.build(pair, Some(w));
            let n = chain.waves();
            let mut v = cr::vectors(&chain, t, &built.taps);
            extend_new(&mut v, cols);
            let tmax = cr::tmax(t).min(t.cycle() / bc::STEPS as f64);
            let title = format!("bank co-sim, {}", p.name());
            let stop = n as f64 * t.cycle();
            let tab = transient(
                b.tools(),
                &title,
                b.setup.temp,
                t.vdd,
                &body,
                stop,
                tmax,
                &v,
            )?;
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

/// Measure pick `i` (0: 10 MHz, 1: 1 MHz) with the tools at `tools`,
/// through the run store `dir`: every pattern on the target wave, then the
/// co-simulations `cosims` (pattern, #18's feed-forward drive) over
/// `waves` pattern waves.
pub fn measure(
    tools: &Path,
    dir: &Path,
    i: usize,
    cosims: &[(Pattern, bool)],
    waves: usize,
) -> Result<PickRun, String> {
    let cx = Ctx::new(tools, dir, i)?;
    let blocks = cx.blocks(dir)?;
    let (t, d) = (&cx.timing, &cx.design);
    let mean = |p: Pattern| bc::mean_current(&block_of(&blocks, p).cycles);
    let split = Split::new(d, mean(Pattern::Random)[1], cx.stage.tau);
    let drives: Vec<Drive> = cosims
        .iter()
        .map(|&(p, model)| {
            let locked = Drive::locked(d, &split, &mean(p));
            if model {
                Drive::model(d, &locked)
            } else {
                locked
            }
        })
        .collect();
    let rails: Vec<[Banked; 1]> = drives
        .iter()
        .map(|dr| {
            [Banked {
                ph: bc::PHASE,
                split,
                drive: dr.clone(),
            }]
        })
        .collect();
    let jobs = cosims
        .iter()
        .zip(&rails)
        .map(|(&(p, model), r)| {
            let tag = if model { "feed-forward" } else { "locked" };
            cosim_job(&cx, r, (p, waves), tag)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cosims = cosims
        .iter()
        .zip(drives)
        .zip(through(dir, jobs)?)
        .map(|((&(pattern, model_drive), drive), (outcome, tab))| {
            let cycles = bc::cosim_cycles(&tab, t, d, (bc::PHASE, &split), waves + 1)?;
            Ok(Cosim {
                pattern,
                model_drive,
                drive,
                outcome,
                cycles,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(PickRun {
        design: cx.design.clone(),
        stage: cx.stage,
        split,
        blocks,
        cosims,
    })
}

/// η per cycle on both bases, at the driver's low and high efficiency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eta {
    /// Motional loss per cycle, J.
    pub res: f64,
    /// Energy delivered to the rail load per cycle, J.
    pub delivered: f64,
    /// Energy recovered from it per cycle, J.
    pub recovered: f64,
    /// η on #142's basis.
    pub eta: [f64; 2],
    /// Clock loss over delivered energy.
    pub per_delivered: [f64; 2],
}

impl Eta {
    /// The account of `d` for the per-cycle motional loss `res`, delivered
    /// and recovered energy.
    pub fn of(d: &Design, res: f64, delivered: f64, recovered: f64) -> Eta {
        let replaced = (res + delivered - recovered).abs();
        let ctl = SUSTAINER.controller_per_cycle(d.res.len());
        let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
        let effs = [SUSTAINER.drive_eff.0, SUSTAINER.drive_eff.1];
        let loss = effs.map(|e| res + (1.0 / e - 1.0) * replaced + ctl);
        Eta {
            res,
            delivered,
            recovered,
            eta: loss.map(|l| 1.0 - l / ct_v2),
            per_delivered: loss.map(|l| l / delivered),
        }
    }

    /// The account of co-simulated cycles (per-cycle means): the one-phase
    /// bound, every joule the block does not give back on the bank's rail
    /// counted as the sustainer's to replace.
    pub fn of_cosim(d: &Design, c: &[CoCycle]) -> Eta {
        let n = c.len() as f64;
        let m = |f: &dyn Fn(&CoCycle) -> f64| c.iter().map(f).sum::<f64>() / n;
        Eta::of(d, m(&|x| x.res), m(&|x| x.delivered), m(&|x| x.recovered))
    }

    /// The balanced-rail estimate: the block's net energy on the bank's
    /// rail replaced by its delivered energy times `ratio`, its net over
    /// delivered energy on all eight clocks ([`clock_ratio`]): what a rail
    /// keeps when every phase is banked alike and the energy one rail
    /// passes on comes back on the others. The R–C part is kept as run.
    pub fn balanced(d: &Design, c: &[CoCycle], ratio: f64) -> Eta {
        let n = c.len() as f64;
        let m = |f: &dyn Fn(&CoCycle) -> f64| c.iter().map(f).sum::<f64>() / n;
        let (del, rec, bd) = (m(&|x| x.delivered), m(&|x| x.recovered), m(&|x| x.block.0));
        let net = (del - rec) - (bd - m(&|x| x.block.1)) + bd * ratio;
        Eta::of(d, m(&|x| x.res), del, del - net)
    }
}

/// Net over delivered energy of a chain run's clocks: all eight
/// (`clocks`), the energy one rail passes to another cancelling.
pub fn clock_ratio(o: &Outcome) -> f64 {
    o.clocks.net() / o.clocks.delivered
}

/// Net over delivered energy of the block on the bank's rail alone.
pub fn rail_ratio(c: &[CoCycle]) -> f64 {
    let (d, r) = c
        .iter()
        .fold((0.0, 0.0), |a, x| (a.0 + x.block.0, a.1 + x.block.1));
    (d - r) / d
}

/// #18's model at its own R–C rail: its account and its largest wave and
/// harmonic errors over `cycles` cycles of a constant load.
pub fn model(d: &Design, stage: &Stage, cycles: usize) -> (Eta, f64, Vec<(usize, f64, f64)>) {
    let loads = vec![(C_REF, 0.0); cycles];
    let r = bank_sim::run(&Plan {
        design: d,
        tau: stage.tau,
        cycles: &loads,
        sustainer: &SUSTAINER,
        steps: MODEL_STEPS,
        drift_ppm: 0.0,
    });
    let n = r.len() as f64;
    let m = |f: &dyn Fn(&bank_sim::Cycle) -> f64| r.iter().map(f).sum::<f64>() / n;
    let eta = Eta::of(d, m(&|c| c.res), m(&|c| c.delivered), m(&|c| c.recovered));
    let wave = r
        .iter()
        .map(|c| c.wave_err / d.pick.vdd)
        .fold(0.0, f64::max);
    let worst = r.iter().fold(Vec::new(), |acc: Vec<(usize, f64, f64)>, c| {
        let e = bl::errors(d, c).1;
        let ks = d.bank.harmonics();
        ks.zip(e)
            .enumerate()
            .map(|(n, (k, (a, p)))| {
                let (a0, p0) = acc.get(n).map_or((0.0, 0.0), |x| (x.1, x.2));
                (k, a0.max(a.abs()), p0.max(p.abs()))
            })
            .collect()
    });
    (eta, wave, worst)
}

/// The block's equivalent capacitance per cycle (its fundamental current
/// over the target), F.
pub fn per_cycle_c(d: &Design, c: &[BlockCycle]) -> Vec<f64> {
    c.iter()
        .map(|x| (x.i[1] / d.target(1)).im / d.w(1))
        .collect()
}

/// The lock model fed a per-cycle load.
#[derive(Debug, Clone, PartialEq)]
pub struct Feed {
    /// Cycles run.
    pub cycles: usize,
    /// Locked cycles.
    pub locked: usize,
    /// The first cycle out of lock.
    pub first_unlock: Option<usize>,
    /// The largest wave error (fraction of Vdd).
    pub wave: f64,
    /// The largest wave error over the last estimator window.
    pub last: f64,
    /// Whether every cycle of the last estimator window is locked.
    pub settled: bool,
}

/// #18's lock model over four controller updates, its rail load each cycle
/// the base load `base[c]` (stages' capacitance, repeated) scaled by the
/// block's measured per-cycle capacitance `c` over the trim point `c_ref`
/// (every stage carrying the block's data: the worst case; the change from
/// `c_ref` times `scale`, `1/√B` for `B` blocks with independent data), with #18's
/// ballast on the base load (none: a constant base); the bank trimmed for
/// the base loads.
pub fn feed(i: usize, stage: &Stage, base: &[f64], c: &[f64], c_ref: f64, scale: f64) -> Feed {
    let n = crate::bank_report::CYCLES;
    let base: Vec<f64> = base.iter().cycle().take(n).copied().collect();
    let ballast = (base.iter().any(|x| *x != base[0])).then_some(BALLAST);
    let plan = Ballast::plan(ballast, &base, stage, bank::PICKS[i].vdd);
    let loads: Vec<(f64, f64)> = plan
        .loads
        .iter()
        .enumerate()
        .map(|(k, l)| (l.0 * (1.0 + scale * (c[k % c.len()] / c_ref - 1.0)), l.1))
        .collect();
    // trimmed for the base loads (the data at the trim point): a pattern's
    // offset from it is the controller's to correct
    let mean = |f: &dyn Fn(&(f64, f64)) -> f64| plan.loads.iter().map(f).sum::<f64>() / n as f64;
    let load = |x: f64| Load {
        c: x,
        tau: stage.tau,
    };
    let d = Design::new(
        bank::PICKS[i],
        (load(mean(&|l| l.0)), load(mean(&|l| l.1))),
        QModel::Equal,
    );
    let r = bank_sim::run(&Plan {
        design: &d,
        tau: stage.tau,
        cycles: &loads,
        sustainer: &SUSTAINER,
        steps: MODEL_STEPS,
        drift_ppm: 0.0,
    });
    let waves: Vec<f64> = r.iter().map(|x| bl::errors(&d, x).0).collect();
    let w = SUSTAINER.controller.samples;
    Feed {
        cycles: r.len(),
        locked: r.iter().filter(|x| bl::locked(&d, x)).count(),
        first_unlock: r.iter().position(|x| !bl::locked(&d, x)),
        wave: waves.iter().copied().fold(0.0, f64::max),
        last: waves[waves.len() - w..].iter().copied().fold(0.0, f64::max),
        settled: r[r.len() - w..].iter().all(|x| bl::locked(&d, x)),
    }
}

/// #18's worst-case class trace at the high end (cheapest and dearest
/// class in turn), as stage capacitances per cycle.
pub fn alternating_base(stage: &Stage) -> Result<Vec<f64>, String> {
    let names = bank_trace::alternating(End::Hi);
    let steps: Vec<&str> = names.iter().map(String::as_str).collect();
    bank_trace::loads(&steps, steps.len(), End::Hi, stage)
}

/// Per harmonic: the steady state without the controller (#18's
/// feed-forward from the R–C trim on the measured load): amplitude error,
/// phase error (degrees), and the locked drive's change from it
/// (`|ΔJ|/|J|`).
pub fn open_loop(d: &Design, s: &Split, mean: &[Cx]) -> Vec<(usize, f64, f64, f64)> {
    let none = Load { c: 0.0, tau: 0.0 };
    let locked = Drive::locked(d, s, mean);
    let model = Drive::model(d, &locked);
    d.bank
        .harmonics()
        .enumerate()
        .map(|(n, k)| {
            let t = d.target(k);
            let y = d.node_y(d.w(k), (s.rest, none)) + (mean[k] / t).scale(s.replicas as f64);
            let r = model.j[n] / y / t;
            let dj = (locked.j[n] - model.j[n]).abs() / model.j[n].abs();
            (k, r.abs() - 1.0, r.arg().to_degrees(), dj)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eta_by_hand() {
        // one bank, literal energies: clock loss = motional + driver loss on
        // (motional + net load) + controller
        let stage = Stage::of_data().unwrap();
        let d = design(1, &stage);
        let (res, del, rec) = (6.0e-14, 4.4e-12, 4.1e-12);
        let e = Eta::of(&d, res, del, rec);
        let ctl = SUSTAINER.controller.per_update(5) / 4096.0;
        let ct_v2 = (d.c0() + 20e-12) * 0.36;
        for (k, eff) in [0.5, 0.8].into_iter().enumerate() {
            let loss = res + (1.0 / eff - 1.0) * (res + 3.0e-13) + ctl;
            assert!((e.eta[k] - (1.0 - loss / ct_v2)).abs() < 1e-12, "{e:?}");
            assert!((e.per_delivered[k] - loss / del).abs() < 1e-12, "{e:?}");
        }
        // a load that gives everything back costs only the motional part
        let lossless = Eta::of(&d, res, del, del);
        assert!(lossless.eta[0] > e.eta[0] && lossless.eta[1] > e.eta[1]);
    }
}
