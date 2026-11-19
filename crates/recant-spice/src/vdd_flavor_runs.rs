//! Running and caching the cells and DC figures of the Vdd × flavor sweep
//! (issue #16, [`crate::vdd_flavor`]).
//!
//! **Two tracking values per run.** The bench's tracking check covers the
//! whole run: the warm-up pass and its DC operating point at `t = 0`,
//! where the clocks are parked at their start levels. Every run here also
//! gets the check over the measurement window only, the bench's second
//! pass ([`window_of`], from [`window_from`]): the clocked behaviour the
//! energy is measured on. The pick rule judges the window; the report
//! shows both. A run whose whole-run worst point lies in the window has
//! the same value in the window (the maximum over a subset that holds it),
//! so only the others are run again. A wrong value that lasts to a sample
//! time in the warm-up still fails the swing check, which covers every
//! cycle.
//!
//! **Errors.** A run that cannot finish (ngspice error, a failed rail or
//! static check, an aborted process) is recorded with its reason
//! ([`Cache::put_error`]) and is not a functional result: the point is
//! unproven, not failed.
//!
//! Cell runs go through [`run_jobs`], [`WORKERS`] at a time. With a frozen
//! cache ([`Cache::freeze`]) nothing is simulated: missing runs are left
//! out.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::energy::Table;
use crate::lal2::Family;
use crate::lal2_wire::StageLoad;
use crate::lal2_wire_deck;
use crate::s2lal::{Cell, Inputs};
use crate::s2lal_bench::{self, Outcome};
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_results::Run;

/// Cell runs simulated at once (each simulator process is admitted by
/// the process's budget, [`crate::ngspice_budget`]).
pub const WORKERS: usize = 2;

/// A log sink (called from the thread that owns the cache).
pub type Log<'a> = &'a dyn Fn(&str);

/// The cache key of a cell run on the #16 bench (no wires).
pub fn key(cell: Cell, f: Flavor, c: Cond, t: &Timing) -> String {
    key_with(cell, f, c, t, None)
}

/// The cache key of a cell run, with the tag of its stage wires (issue
/// #20) if any, at [`s2lal_bench::tmax`].
pub fn key_with(cell: Cell, f: Flavor, c: Cond, t: &Timing, wire: Option<&str>) -> String {
    key_with_step(cell, f, c, t, s2lal_bench::tmax(t), wire)
}

/// [`key_with`] at largest simulator step `tmax` (s): keeps key version 1 on
/// [`s2lal_bench::stored_tmax`] and default `flat`, while separating non-default
/// steps, flat times, and errored/even harmonic waves (#586).
pub fn key_with_step(
    cell: Cell,
    f: Flavor,
    c: Cond,
    t: &Timing,
    tmax: f64,
    wire: Option<&str>,
) -> String {
    let wire = wire.map(|w| format!(" {w}")).unwrap_or_default();
    let flat = s2lal_bench::flat_suffix(t);
    let shape = match &t.shape {
        Shape::Trapezoid => String::new(),
        Shape::FlatTopSine => " sine".into(),
        Shape::Harmonic(b) if b.is_ideal() || b.is_lanczos() => format!(" {}", t.shape.label()),
        s => format!(" {s:?}"),
    };
    let step = s2lal_bench::tmax_suffix(s2lal_bench::stored_tmax(t), tmax);
    format!(
        "vf {} {} {} {} {} {:e}{flat}{shape}{step}{wire}",
        cell.name(),
        f.lib(),
        c.corner,
        c.temp,
        t.vdd,
        t.ramp
    )
}

/// The start of the measurement window of a run of `ops` operations per
/// pass, seconds (the bench's second pass).
pub fn window_from(ops: usize, t: &Timing) -> f64 {
    ops as f64 * t.cycle()
}

/// The tracking deviation (fraction of `Vdd`) of the waveform `tab` of
/// `cell` over the measurement window, for the input pattern `pat`.
pub fn window_of(
    tab: &Table,
    fam: Family,
    cell: Cell,
    t: &Timing,
    pat: &[Inputs],
) -> Result<f64, String> {
    let ops = pat.len();
    let from = window_from(ops, t);
    let tr = s2lal_checks::track_from(tab, fam, cell, t, pat, 2 * ops, from)?;
    tr.map(|x| x.0)
        .ok_or("no tracking check for these clocks".into())
}

/// Simulate `cell` at `t` on bench `b`, with the stage wires `load` if
/// any ([`lal2_wire_deck::wired`]: every check reads the far end): the
/// outcome, its window value and the adiabatic rule over the window
/// ([`s2lal_checks::adiabatic_rule`]).
pub fn simulate(
    b: &Bench,
    cell: Cell,
    t: &Timing,
    load: Option<&StageLoad>,
) -> Result<(Outcome, f64, f64), String> {
    simulate_at(b, cell, t, load, s2lal_bench::tmax(t))
}

/// [`simulate`] at largest simulator step `step` (s).
pub fn simulate_at(
    b: &Bench,
    cell: Cell,
    t: &Timing,
    load: Option<&StageLoad>,
    step: f64,
) -> Result<(Outcome, f64, f64), String> {
    let s = b.setup.with_fanout(Fanout::Buffer);
    let d = s2lal_bench::deck(&s, cell, t, false, false);
    let d = match load {
        Some(l) => lal2_wire_deck::wired(&d, l)?,
        None => d,
    };
    let (o, tab) = s2lal_bench::run_deck_at(b.tools(), &s, cell, t, &d, &[], step)?;
    let w = window_of(&tab, s.family, cell, t, &d.pattern)?;
    let ops = d.pattern.len();
    let from = window_from(ops, t);
    let rule = s2lal_checks::adiabatic_rule(&tab, s.family, cell, t, 2 * ops, from)?;
    Ok((o, w, rule))
}

/// The window value of a cached outcome when its whole-run worst point
/// lies in the window (then they are equal).
fn window_known(o: &Outcome, t: &Timing) -> Option<f64> {
    let (v, at) = o.track.as_ref()?;
    let x = s2lal_checks::track_time(at)?;
    (x >= window_from(o.ops, t)).then_some(*v)
}

/// A run's stage wire: its cache tag and load.
pub type JobWire<'a> = (&'a str, &'a StageLoad);

/// One cell run to do.
#[derive(Debug, Clone, Copy)]
pub struct Job<'a> {
    /// The bench (flavor, corner and temperature).
    pub bench: &'a Bench,
    /// The cell.
    pub cell: Cell,
    /// The flavor of the bench.
    pub flavor: Flavor,
    /// The corner and temperature of the bench.
    pub cond: Cond,
    /// The clocks.
    pub timing: Timing,
    /// The stage wires (issue #20): their cache tag and load; `None` on
    /// the #16 bench.
    pub wire: Option<JobWire<'a>>,
}

impl Job<'_> {
    /// The checked cache key at the default simulator step (`job_key_at` with
    /// [`s2lal_bench::tmax`], including bench and card suffixes; #612).
    pub fn key(&self) -> Result<String, String> {
        job_key_at(self, s2lal_bench::tmax(&self.timing))
    }
}

fn run_of(
    j: &Job,
    outcome: Option<Outcome>,
    (window, rule): (Option<f64>, Option<f64>),
    error: Option<String>,
) -> Run {
    Run {
        cell: j.cell,
        flavor: j.flavor,
        cond: j.cond,
        timing: j.timing,
        outcome,
        window,
        rule,
        error,
    }
}

fn absent<T>() -> Result<T, String> {
    Err(String::new())
}

/// Validate that `j.bench` matches `j.flavor` and finite `j.cond` on a 2LAL bench (#606).
pub fn check_job(j: &Job) -> Result<(), String> {
    crate::bank_card_key::check_lal2_bench(j.bench, j.flavor)?;
    let (bt, jt) = (j.bench.setup.temp, j.cond.temp);
    if j.bench.tg.corner != j.cond.corner
        || !bt.is_finite()
        || !jt.is_finite()
        || (bt - jt).abs() > 1e-9
    {
        return Err(format!(
            "bench cond {} {} C does not match job cond {} {} C",
            j.bench.tg.corner, bt, j.cond.corner, jt
        ));
    }
    Ok(())
}

/// Checked store key of `j` at largest step `tmax` (s), including [`crate::bank_card_key::vf_suffix`] (#606).
pub fn job_key_at(j: &Job, tmax: f64) -> Result<String, String> {
    check_job(j)?;
    if !(tmax.is_finite() && tmax > 0.0) {
        return Err(format!("invalid simulator step {tmax}"));
    }
    let card = crate::bank_card_key::model_text(j.bench.tools())?;
    let vsfx = crate::bank_card_key::vf_suffix(j.bench, j.flavor, j.cond.corner, &card);
    Ok(key_with_step(
        j.cell,
        j.flavor,
        j.cond,
        &j.timing,
        tmax,
        j.wire.map(|w| w.0),
    ) + &vsfx)
}

/// Run `jobs` through the cache, [`WORKERS`] simulations at a time.
pub fn run_jobs(cache: &mut Cache, jobs: &[Job], log: Log) -> Result<Vec<Run>, String> {
    run_jobs_at(cache, jobs, s2lal_bench::tmax, log)
}

/// [`run_jobs`] with step rule `tmax_of` evaluated once per job and shared between key and transient (#586, #606).
pub fn run_jobs_at(
    cache: &mut Cache,
    jobs: &[Job],
    mut tmax_of: impl FnMut(&Timing) -> f64,
    log: Log,
) -> Result<Vec<Run>, String> {
    for j in jobs {
        check_job(j)?;
    }
    let keys: Vec<(f64, String)> = jobs
        .iter()
        .map(|j| {
            let step = tmax_of(&j.timing);
            let k = job_key_at(j, step)?;
            Ok((step, k))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut out: Vec<Option<Run>> = vec![None; jobs.len()];
    let mut todo = Vec::new();
    for ((i, j), (_, k)) in jobs.iter().enumerate().zip(&keys) {
        let wk = format!("window {k}");
        if let Some(e) = cache.error(k) {
            out[i] = Some(run_of(j, None, (None, None), Some(e)));
            continue;
        }
        let o = cache.outcome(k, absent).ok();
        let w = cache.numbers(&wk, absent).ok().map(|v| v[0]);
        let w = match (&o, w) {
            (Some(o), None) => window_known(o, &j.timing),
            (_, w) => w,
        };
        match (o, w) {
            (Some(o), Some(w)) => {
                if !cache.frozen() {
                    cache.numbers(&wk, || Ok(vec![w]))?;
                }
                let rule = cache
                    .numbers(&format!("rule {k}"), absent)
                    .ok()
                    .map(|v| v[0]);
                out[i] = Some(run_of(j, Some(o), (Some(w), rule), None));
            }
            _ => todo.push(i),
        }
    }
    if cache.frozen() {
        todo.clear();
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    // each result is stored as it arrives, so a stopped run resumes
    std::thread::scope(|s| -> Result<(), String> {
        for _ in 0..WORKERS {
            let tx = tx.clone();
            let (next, todo, keys) = (&next, &todo, &keys);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = todo.get(n) else { break };
                    let j = &jobs[i];
                    let r = simulate_at(j.bench, j.cell, &j.timing, j.wire.map(|w| w.1), keys[i].0);
                    if tx.send((i, r)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(tx);
        for (i, r) in rx {
            let k = &keys[i].1;
            let j = &jobs[i];
            out[i] = Some(match r {
                Ok((o, w, rule)) => {
                    log(&format!(
                        "{k}: {:.4} aJ, swing {:.4}, track {:?}, window {w:.4}, rule {rule:.4}",
                        o.per_op() * 1e18,
                        o.swing_error,
                        o.track.as_ref().map(|x| x.0)
                    ));
                    let o = cache.outcome(k, || Ok(o))?;
                    cache.numbers(&format!("window {k}"), || Ok(vec![w]))?;
                    cache.numbers(&format!("rule {k}"), || Ok(vec![rule]))?;
                    run_of(j, Some(o), (Some(w), Some(rule)), None)
                }
                Err(e) => {
                    log(&format!("{k}: ERROR {}", e.lines().next().unwrap_or("")));
                    cache.put_error(k, &e)?;
                    run_of(j, None, (None, None), cache.error(k))
                }
            });
        }
        Ok(())
    })?;
    Ok(out.into_iter().flatten().collect())
}

/// The numbers `key` through the cache: `None` (with the reason recorded
/// and logged) if `run` fails.
pub fn numbers(
    cache: &mut Cache,
    key: &str,
    log: Log,
    run: impl FnOnce() -> Result<Vec<f64>, String>,
) -> Result<Option<Vec<f64>>, String> {
    if cache.error(key).is_some() {
        return Ok(None);
    }
    if let Ok(v) = cache.numbers(key, absent) {
        return Ok(Some(v));
    }
    if cache.frozen() {
        return Ok(None);
    }
    match run() {
        Ok(v) => cache.numbers(key, || Ok(v)).map(Some),
        Err(e) => {
            log(&format!("{key}: ERROR {}", e.lines().next().unwrap_or("")));
            cache.put_error(key, &e)?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::energy::Flow;

    #[test]
    fn keys_and_window_start() {
        let t = Timing::new(0.45, 1e-8);
        assert_eq!(
            key(Cell::And, Flavor::Rvt, Cond::TYPICAL, &t),
            "vf and RVT TT 25 0.45 1e-8"
        );
        let h = t.with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
        assert!(key(Cell::And, Flavor::Rvt, Cond::TYPICAL, &h).ends_with(" 1e-8 N=9"));
        // the stage wire is part of the key; without one it is the #16 key
        let w = |tag| key_with(Cell::And, Flavor::Rvt, Cond::TYPICAL, &t, tag);
        assert_eq!(w(None), key(Cell::And, Flavor::Rvt, Cond::TYPICAL, &t));
        assert_eq!(w(Some("w=p90")), "vf and RVT TT 25 0.45 1e-8 w=p90");
        assert_ne!(w(Some("w=p90")), w(Some("w=median")));
        assert_ne!(w(Some("w=p90")), w(Some("w=p90 L=2")));
        assert_eq!(window_from(2, &t), 2.0 * t.cycle());
        let o = |at: &str| Outcome {
            ops: 2,
            phases: vec![Flow::default(); 8],
            data: Flow::default(),
            supply: Flow::default(),
            clamps: Flow::default(),
            swing_error: 0.0,
            worst: String::new(),
            track: Some((0.07, at.into())),
            devices: None,
            loads: 0.0,
            transistors: 0,
            points: 0,
        };
        // in the window: the whole-run value; at t = 0 or just before the
        // window: unknown, so the run is simulated again
        let c = t.cycle();
        assert_eq!(
            window_known(&o(&format!("q0h at {:e} s", 2.0 * c)), &t),
            Some(0.07)
        );
        assert_eq!(window_known(&o("q0h at 0e0 s"), &t), None);
        assert_eq!(
            window_known(&o(&format!("q0h at {:e} s", 1.99 * c)), &t),
            None
        );
    }
}
