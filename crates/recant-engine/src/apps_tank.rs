//! The tank of one app period, continuous vs burst, shared by App 1
//! ([`crate::apps_grid`], #45) and App 3 ([`crate::apps_vib`], #48).
//!
//! An app's kernels run back to back on one tank (sequential
//! configurations; the configuration load is not priced) [I]. The burst's
//! tank load is the kernels' [`crate::tank_trace`] data loads end to end,
//! padded to their peak by `Ballast::plan(Some(BALLAST), …)` at the #18
//! bank pick's swing. Each of the [`PHASES`] rails has its own #18
//! reference bank ([`Design::new`] at the pick, [`QModel::Equal`]),
//! trimmed for the burst's mean data load and mean ballast with the
//! carrying stage's τ, as `recant_spice::bank_report` does. From its
//! steady state ([`Design::steady`]): the stored energy (time average:
//! static, load and motional branches), the motional loss per cycle
//! ([`Design::loss_per_cycle`]) and the ring-up time constant, the slowest
//! harmonic's envelope ([`Design::tau_cycles`]); all × PHASES.
//!
//! - continuous, a LOWER BOUND: the bank rings all period; its overhead
//!   is the idle cycles' bank loss;
//! - burst, an UPPER BOUND: the bank rings up from zero for
//!   [`STARTUP_TAUS`] slowest time constants [I] before the burst and
//!   drains after it; its overhead is the stored energy, none recovered,
//!   plus the ring-up cycles' bank loss at full amplitude.
//!
//! Both bounds are of the bank's own (motional) loss: the rails' resistive
//! loss in idle and ring-up cycles, the idle ballast and the array's idle
//! energy are not priced in either. Both pay the burst's ballast enables.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_spice::bank::{self, Design, Load, QModel};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::tank_schema::PHASES;

use crate::config::Config;
use crate::ledger::Mode;
use crate::prices::Prices;
use crate::tank_trace;

/// The burst's ring-up, slowest-harmonic envelope time constants [I]
/// (e^-5: within 0.7 % of full swing). Defined once in
/// `recant_spice::bank_burst` and checked against live ngspice on the
/// reference bank (#1068); the 5.0 factor itself remains an assumption [I].
pub const STARTUP_TAUS: f64 = recant_spice::bank_burst::STARTUP_TAUS;

/// The tank of one app period at one pick and mode, continuous vs burst.
#[derive(Clone, Debug, PartialEq)]
pub struct TankProfile {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η of [`TankProfile::ledger_j`] (the set's middle point).
    pub eta: f64,
    /// The app period's ledger at that η, J (low..high).
    pub ledger_j: Pair,
    /// The burst's trace cycles.
    pub busy_cycles: u64,
    /// Array cycles in one app period.
    pub period_cycles: u64,
    /// The burst's peak and mean data load, F.
    pub peak_f: f64,
    /// See [`TankProfile::peak_f`].
    pub mean_f: f64,
    /// The ballast's binary-weighted groups.
    pub ballast_bits: u32,
    /// The burst's ballast enable energy, J.
    pub enable_j: f64,
    /// The banks' stored energy, J (all rails).
    pub stored_j: f64,
    /// The banks' motional loss per cycle, J (all rails).
    pub loss_per_cycle_j: f64,
    /// The slowest harmonic's envelope time constant, cycles.
    pub tau_cycles: f64,
    /// The burst's ring-up, cycles ([`STARTUP_TAUS`] × `tau_cycles`).
    pub startup_cycles: f64,
    /// Whether ring-up and burst fit in one app period.
    pub burst_fits: bool,
    /// Continuous tank overhead per app period, J (a lower bound).
    pub continuous_j: f64,
    /// Burst tank overhead per app period, J (an upper bound).
    pub burst_j: f64,
    /// Idle cycles past which a burst costs less than ringing on.
    pub breakeven_idle_cycles: f64,
}

/// The tank of the configurations `cfgs` run back to back once per app
/// period of `app_hz` at the pick of `p` and `mode` (module docs); the
/// ledger of the period at `eta` is `ledger_j`.
pub fn profile(
    cfgs: &[&Config],
    p: &Prices,
    mode: Mode,
    app_hz: f64,
    eta: f64,
    ledger_j: Pair,
) -> Result<TankProfile, String> {
    let mut data = Vec::new();
    let mut stage = None;
    for cfg in cfgs {
        let t = tank_trace::rows(cfg, mode)?;
        data.extend(t.rows.iter().map(|r| r.data_f));
        stage = Some(t.stage);
    }
    let stage = stage.ok_or("no kernel")?;
    let pick = *bank::PICKS
        .iter()
        .find(|b| b.f == p.hz)
        .ok_or_else(|| format!("{}: no #18 bank pick", p.name))?;
    let plan = Ballast::plan(Some(BALLAST), &data, &stage, pick.vdd);
    let n = data.len() as f64;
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
    let busy = data.len() as u64;
    let period = (p.hz / app_hz).round() as u64;
    let enable_j = plan.enable.iter().fold(0.0, |a, x| a + x);
    let burst = stored + startup * per_cycle;
    Ok(TankProfile {
        set: p.name.clone(),
        label: p.label(),
        mode,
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
        burst_fits: startup + busy as f64 <= period as f64,
        continuous_j: period.saturating_sub(busy) as f64 * per_cycle + enable_j,
        burst_j: burst + enable_j,
        breakeven_idle_cycles: burst / per_cycle,
    })
}

/// `x` scaled, as `low..high`.
pub fn pair(x: Pair, scale: f64, prec: usize) -> String {
    format!("{:.prec$}..{:.prec$}", x.0 * scale, x.1 * scale)
}

/// Append the tank table of `tank` to `s`: its header, then one row per
/// profile.
pub fn table(s: &mut String, tank: &[TankProfile]) {
    let _ = writeln!(
        s,
        "| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for t in tank {
        let tot = |o: f64| pair((t.ledger_j.0 + o, t.ledger_j.1 + o), 1e9, 3);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {:.3} | {:.3} | {} | {:.3} | {:.3} | {:.0} | {:.0} | {} | {:.3} | {:.3} | {:.0} | {} | {} | {} |",
            t.set,
            t.label,
            t.mode.name(),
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
