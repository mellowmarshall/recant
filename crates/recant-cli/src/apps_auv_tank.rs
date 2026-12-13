//! The tank of one App 2 control tick ([`crate::apps_auv`], #46),
//! continuous vs burst, on the core model's own tank traces
//! (`recant_core_model::tank`, all contexts held), as App 1 and App 3 do
//! on the array's (`recant-engine`'s `apps_tank`).
//!
//! The burst's tank load is the PID calls' data loads end to end, padded
//! to their peak by `Ballast::plan(Some(BALLAST), …)` at the #18 bank
//! pick's swing. Each of the [`PHASES`] rails has its own #18 reference
//! bank ([`Design::new`] at the pick, [`QModel::Equal`]), trimmed for the
//! burst's mean data load and mean ballast with the carrying stage's τ.
//! From its steady state ([`Design::steady`]): the stored energy, the
//! motional loss per cycle ([`Design::loss_per_cycle`]) and the ring-up
//! time constant, the slowest harmonic's envelope ([`Design::tau_cycles`]);
//! all × PHASES. One tick is the samples' mean: its busy cycles and
//! ballast enables are the run's over the sample count.
//!
//! - continuous, a LOWER BOUND: the bank rings all period; its overhead
//!   is the idle cycles' bank loss;
//! - burst, an UPPER BOUND: the bank rings up from zero for
//!   [`STARTUP_TAUS`] slowest time constants [I] before the burst and
//!   drains after it; its overhead is the stored energy, none recovered,
//!   plus the ring-up cycles' bank loss at full amplitude.
//!
//! Both bounds are of the bank's own (motional) loss: the rails' resistive
//! loss in idle and ring-up cycles, the idle ballast and the core's idle
//! energy are not priced in either. Both pay the burst's ballast enables.

use std::fmt::Write;

use recant_core_model::energy::{Hold, Prices};
use recant_energy::calibrate::Pair;
use recant_spice::bank::{self, Design, Load, QModel};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::tank_schema::PHASES;

use crate::apps_auv::{TICK_HZ, Tick, pair};
use crate::scorecard_entry_pid::PID_SAMPLES;

/// The burst's ring-up, slowest-harmonic envelope time constants [I]
/// (e^-5: within 0.7 % of full swing), as App 1 and App 3.
pub const STARTUP_TAUS: f64 = 5.0;

/// The tank of one control tick at one pick, continuous vs burst.
#[derive(Clone, Debug, PartialEq)]
pub struct TickTank {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The η of [`TickTank::ledger_j`].
    pub eta: f64,
    /// The tick's restated core, as run, at that η, J (low..high).
    pub ledger_j: Pair,
    /// The burst's core cycles per tick.
    pub busy_cycles: f64,
    /// Core cycles in one tick period.
    pub period_cycles: u64,
    /// The burst's peak and mean data load, F.
    pub peak_f: f64,
    /// See [`TickTank::peak_f`].
    pub mean_f: f64,
    /// The ballast's binary-weighted groups.
    pub ballast_bits: u32,
    /// The burst's ballast enable energy per tick, J.
    pub enable_j: f64,
    /// The banks' stored energy, J (all rails).
    pub stored_j: f64,
    /// The banks' motional loss per cycle, J (all rails).
    pub loss_per_cycle_j: f64,
    /// The slowest harmonic's envelope time constant, cycles.
    pub tau_cycles: f64,
    /// The burst's ring-up, cycles ([`STARTUP_TAUS`] × `tau_cycles`).
    pub startup_cycles: f64,
    /// Whether ring-up and burst fit in one tick period.
    pub burst_fits: bool,
    /// Continuous tank overhead per tick, J (a lower bound).
    pub continuous_j: f64,
    /// Burst tank overhead per tick, J (an upper bound).
    pub burst_j: f64,
    /// Idle cycles past which a burst costs less than ringing on.
    pub breakeven_idle_cycles: f64,
}

/// The tank of `tick` at the pick of `p`, its restated core as run at
/// `eta` being `ledger_j` (module docs).
pub fn profile(tick: &Tick, p: &Prices, eta: f64, ledger_j: Pair) -> Result<TickTank, String> {
    let data: Vec<f64> = tick
        .steps
        .iter()
        .flat_map(|s| s.core.trace.rows.iter().map(|r| r.data_f))
        .collect();
    let stage = tick.steps.first().ok_or("no PID call")?.core.trace.stage;
    let pick = *bank::PICKS
        .iter()
        .find(|b| b.f == p.hz)
        .ok_or_else(|| format!("{}: no #18 bank pick", p.name))?;
    let plan = Ballast::plan(Some(BALLAST), &data, &stage, pick.vdd);
    let n = data.len() as f64;
    let calls = tick.steps.len() as f64;
    let load = |c: f64| Load { c, tau: stage.tau };
    let mean = data.iter().sum::<f64>() / n;
    let ballast = plan.loads.iter().map(|l| l.1).sum::<f64>() / n;
    let d = Design::new(pick, (load(mean), load(ballast)), QModel::Equal);
    let steady = d.steady();
    let rails = PHASES as f64;
    let stored = rails * steady.iter().map(|h| h.stored).sum::<f64>();
    let per_cycle = rails * d.loss_per_cycle();
    let tau = steady.iter().map(|h| d.tau_cycles(h)).fold(0.0, f64::max);
    let startup = STARTUP_TAUS * tau;
    let busy = n / calls;
    let period = (p.hz / TICK_HZ).round() as u64;
    let enable_j = plan.enable.iter().sum::<f64>() / calls;
    let burst = stored + startup * per_cycle;
    Ok(TickTank {
        set: p.name.clone(),
        label: p.label(),
        eta,
        ledger_j,
        busy_cycles: busy,
        period_cycles: period,
        peak_f: data.iter().copied().fold(0.0, f64::max),
        mean_f: mean,
        ballast_bits: plan.bits,
        enable_j,
        stored_j: stored,
        loss_per_cycle_j: per_cycle,
        tau_cycles: tau,
        startup_cycles: startup,
        burst_fits: startup + busy <= period as f64,
        continuous_j: (period as f64 - busy).max(0.0) * per_cycle + enable_j,
        burst_j: burst + enable_j,
        breakeven_idle_cycles: burst / per_cycle,
    })
}

/// The tank profiles of `tick`: every pick of `prices`, at its set's
/// middle η.
pub fn tank(tick: &Tick, prices: &[Prices]) -> Result<Vec<TickTank>, String> {
    prices
        .iter()
        .map(|p| {
            let e = p.etas();
            let eta = e[e.len() / 2];
            profile(tick, p, eta, tick.ledger(p, eta, Hold::All).1)
        })
        .collect()
}

/// Append the tank section of `tank` to `s`: its assumptions, its header,
/// then one row per pick.
pub fn section(s: &mut String, tank: &[TickTank]) {
    let _ = writeln!(
        s,
        "\n### Continuous vs burst, one control tick at {TICK_HZ} Hz [I]\n\nAssumed: the {PID_SAMPLES} PID calls' core tank traces (`recant_core_model::tank`, all N contexts held, UNCALIBRATED [I]) end to end on one tank, one tick their mean; the EKF's tank not priced [I]. Tank: one #18 reference bank per rail, {PHASES} rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the {STARTUP_TAUS}-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the core's idle energy are not priced in either. Both add the burst's ballast enables. Ledger = the PID step's restated core as run at the set's middle η.\n"
    );
    let _ = writeln!(
        s,
        "| Set | Label | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for t in tank {
        let tot = |o: f64| pair((t.ledger_j.0 + o, t.ledger_j.1 + o), 1e9, 3);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {:.1} | {} | {:.3} | {:.3} | {} | {:.3} | {:.3} | {:.0} | {:.0} | {} | {:.3} | {:.3} | {:.0} | {} | {} | {} |",
            t.set,
            t.label,
            t.eta,
            t.busy_cycles,
            t.period_cycles,
            t.peak_f * 1e12,
            t.mean_f * 1e12,
            t.ballast_bits,
            t.stored_j * 1e12,
            t.loss_per_cycle_j * 1e15,
            t.tau_cycles,
            t.startup_cycles,
            if t.burst_fits { "yes" } else { "no" },
            t.continuous_j * 1e9,
            t.burst_j * 1e9,
            t.breakeven_idle_cycles,
            pair(t.ledger_j, 1e9, 3),
            tot(t.continuous_j),
            tot(t.burst_j)
        );
    }
}
