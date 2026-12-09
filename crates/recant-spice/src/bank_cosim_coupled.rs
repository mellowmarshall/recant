//! The coupled ngspice runs of the bank co-simulation (issue #295): the
//! co-simulation decks run with their banked rails ([`Banked`], open loop
//! or with the controller in the loop, [`crate::bank_loop`]), their store
//! keys and memory estimates, and their jobs for the scheduler
//! ([`crate::bank_cosim_sched`]) on what every run at a pick shares
//! ([`crate::bank_cosim_jobs::Ctx`]).

use crate::bank::{Cx, Design};
use crate::bank_cosim::{self as bc, Drive, Pattern, Split};
use crate::bank_cosim_deck::{self as deck, CapActDeck, Rail};
use crate::bank_cosim_jobs::{Ctx, cond_deck};
use crate::bank_cosim_sched::{self as sched, Job};
use crate::bank_cosim_wire as wire;
use crate::bank_loop::{self, Gains};
use crate::clocks::Timing;
use crate::lal2_chain_run as cr;
use crate::lal2_prefix as px;
use crate::s2lal_tran::{Run, steered_threads};
use crate::vdd_flavor::Cond;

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

/// Extra peak memory per simulated cycle per rail per real BSIM-CMG
/// switched-`C_L` trap actuator (3 switches + capacitor nodes + saved vectors),
/// bytes (calibrated against live `ngspice 45.2` `VmHWM`).
pub const CAP_TRAP_CYCLE: u64 = 12 << 18;

/// [`sched::cosim_peak`] with `traps` undriven resonators on each rail.
pub fn trapped_peak(rails: usize, cycles: usize, traps: usize) -> u64 {
    sched::cosim_peak(rails, cycles) + (cycles * rails * traps) as u64 * TRAP_CYCLE
}

/// [`trapped_peak`] with real BSIM-CMG switched-`C_L` actuators on `traps` per rail.
pub fn cap_trapped_peak(rails: usize, cycles: usize, traps: usize) -> u64 {
    sched::cosim_peak(rails, cycles) + (cycles * rails * traps) as u64 * CAP_TRAP_CYCLE
}

/// Co-simulation maximum timestep at `cycle` with optional `cosim_steps`.
pub fn cosim_tmax(cycle: f64, ctx_tmax: f64, cosim_steps: Option<usize>) -> f64 {
    let steps = cosim_steps.filter(|&n| n != bc::STEPS).unwrap_or(bc::STEPS);
    ctx_tmax.min(cycle / steps as f64)
}

/// Store key and memory estimate for a co-simulation run.
pub fn cosim_meta(
    (tools, cond, cosim_steps): (&crate::deck::Tools, Cond, Option<usize>),
    (body, s0, s1): (&str, &str, &str),
    (label, rails, cycles, traps): (&str, usize, usize, usize),
) -> Result<(String, u64), String> {
    let ns = cosim_steps.filter(|&n| n != bc::STEPS);
    let note = ns.map_or(String::new(), |n| format!("* cosim_steps {n}\n"));
    let all = cond_deck(tools, cond, &format!("{body}{s0}{s1}{note}"))?;
    let scale = ns.map_or(1, |s| (s as u64).div_ceil(bc::STEPS as u64).max(1));
    Ok((
        wire::key("cosim", label, &all),
        trapped_peak(rails, cycles, traps) * scale,
    ))
}

/// The co-simulation job of pattern `p` over `waves` waves with the rails
/// `rails` banked (store label `tag`).
pub(crate) fn cosim_job<'a>(
    cx: &'a Ctx,
    rails: &'a [Banked],
    (p, waves): (Pattern, usize),
    tag: &str,
) -> Result<Job<'a>, String> {
    cosim_job_with_cap(cx, rails, (p, waves), tag, None)
}

/// [`cosim_job`] with an optional real BSIM-CMG switched-`C_L` trap actuator
/// hook (`cap_act`). When `cap_act` is `None`, the deck, vectors, store key,
/// and memory estimate are identical to [`cosim_job`].
pub(crate) fn cosim_job_with_cap<'a>(
    cx: &'a Ctx,
    rails: &'a [Banked],
    (p, waves): (Pattern, usize),
    tag: &str,
    cap_act: Option<CapActDeck<'a>>,
) -> Result<Job<'a>, String> {
    let (b, t, w, d) = (&cx.bench, &cx.timing, &cx.wiring, &cx.design);
    let mut chain = px::chain(&p.waves(waves));
    cx.apply_cells(&mut chain);
    let pair = &b.setup.pair;
    let body = coupled_deck_with_cap(&cx.body(&chain, t), d, t, rails, cap_act)?;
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
        if let Some(ca) = cap_act {
            cols.extend(deck::cap_vectors(d, r.ph, ca));
        }
    }
    let phs: Vec<usize> = looped.iter().map(|x| x.0).collect();
    let read = bank_loop::reads(d, &phs);
    let est: Vec<String> = phs
        .iter()
        .flat_map(|&ph| bank_loop::columns(d, ph))
        .collect();
    let traps = d.res.len() - d.bank.harmonics().count();
    let label = format!("{} {tag} {waves}", p.name());
    let (key, base_bytes) = cosim_meta(
        (b.tools(), cx.cond, cx.cosim_steps),
        (&body, &steer.0, &steer.1),
        (&label, rails.len(), n, traps),
    )?;
    let ns = cx.cosim_steps.filter(|&s| s != bc::STEPS);
    let scale = ns.map_or(1, |s| (s as u64).div_ceil(bc::STEPS as u64).max(1));
    let bytes = if cap_act.is_some() {
        cap_trapped_peak(rails.len(), n, traps) * scale
    } else {
        base_bytes
    };
    let tmax_step = cosim_tmax(t.cycle(), cx.tmax(t), cx.cosim_steps);
    let threads = cx.threads.max(1);
    Ok(Job {
        key,
        names: cr::unit_names(&chain),
        cols: cols.iter().chain(&est).cloned().collect(),
        bytes,
        threads,
        run: Box::new(move || {
            let built = chain.build(pair, Some(w));
            let mut v = cr::vectors(&chain, t, &built.taps);
            extend_new(&mut v, cols);
            let r = Run {
                title: &format!("bank co-sim, {}", p.name()),
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: n as f64 * t.cycle(),
                tmax: tmax_step,
                saved: Some(&read),
            };
            let (mut tab, out) =
                steered_threads(b.tools(), &r, threads, &body, (&steer.0, &steer.1), &v)?;
            for ph in phs {
                bank_loop::record(&out, d, ph, &mut tab)?;
            }
            Ok((cr::check(&tab, t, &chain, &built)?, tab))
        }),
    })
}

/// The coupled deck's text: the block deck `block` (its chain's clocks on
/// `t`) with every rail of `rails` banked, each driven by its sustainer's
/// lines (the controller's, or the steady sines).
pub fn coupled_deck(
    block: &str,
    d: &Design,
    t: &Timing,
    rails: &[Banked],
) -> Result<String, String> {
    coupled_deck_with_cap(block, d, t, rails, None)
}

/// [`coupled_deck`] with an optional real BSIM-CMG switched-`C_L` trap
/// actuator (`cap_act`). Byte-identical to [`coupled_deck`] when `None`.
pub fn coupled_deck_with_cap(
    block: &str,
    d: &Design,
    t: &Timing,
    rails: &[Banked],
    cap_act: Option<CapActDeck<'_>>,
) -> Result<String, String> {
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
    deck::deck_with_cap(block, d, t, &decked, cap_act)
}

/// `v` with the vectors of `more` it does not hold yet.
fn extend_new(v: &mut Vec<String>, more: Vec<String>) {
    for x in more {
        if !v.contains(&x) {
            v.push(x);
        }
    }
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
