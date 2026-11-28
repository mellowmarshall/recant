//! App 1, `grid_phasor_monitor` (#45, slice 1): the energy of one grid
//! cycle of a grid sensor. Each grid cycle runs the report kernels
//! ([`crate::cases::all`]) [`GRID_KERNELS`] once each: the 64-point Q15
//! FFT (the phasor), the 114-byte ChaCha20 packet and its CRC-32.
//!
//! **Ledger.** The grid cycle's energy is the sum of the three kernels'
//! [`Ledger::of`] totals at every stage-2 operating point (pick and every
//! η of its set) and both modes, against the exact sum of the matching
//! Baseline A rows ([`crate::baseline::rows_for`]). CRC-32 has two
//! Baseline A rows (`crc32`, `crc32_table`), so each row carries two
//! Baseline A sums. Every row carries its set's label ([`Prices::label`]),
//! UNCALIBRATED while #23 is open.
//!
//! **Continuous vs burst.** The three kernels run back to back on one
//! tank (sequential configurations; the configuration load is not
//! priced) [I]. The burst's tank load is the three kernels'
//! [`crate::tank_trace`] data loads end to end, padded to their peak by
//! `Ballast::plan(Some(BALLAST), …)` at the #18 bank pick's swing. Each
//! of the [`recant_spice::tank_schema::PHASES`] rails has its own #18
//! reference bank ([`Design::new`] at the pick, [`QModel::Equal`]),
//! trimmed for the burst's mean data load and mean ballast with the
//! carrying stage's τ, as `recant_spice::bank_report` does. From its
//! steady state ([`Design::steady`]): the stored energy (time average:
//! static, load and motional branches), the motional loss per cycle
//! ([`Design::loss_per_cycle`]) and the ring-up time constant, the slowest
//! harmonic's envelope ([`Design::tau_cycles`]); all × PHASES.
//!
//! - continuous, a LOWER BOUND: the bank rings all grid period; its
//!   overhead is the idle cycles' bank loss;
//! - burst, an UPPER BOUND: the bank rings up from zero for
//!   [`STARTUP_TAUS`] slowest time constants [I] before the burst and
//!   drains after it; its overhead is the stored energy, none recovered,
//!   plus the ring-up cycles' bank loss at full amplitude.
//!
//! Both bounds are of the bank's own (motional) loss: the rails' resistive
//! loss in idle and ring-up cycles, the idle ballast and the array's idle
//! energy are not priced in either. Both pay the burst's ballast enables.
//! The harmonic detector of #45 is [`HARMONIC_DETECTOR`]: it has no golden
//! reference yet.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_spice::bank::{self, Design, Load, QModel};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::tank_schema::PHASES;

use crate::apps_orbital::{mid_eta, run_of};
use crate::baseline::{self, Baseline};
use crate::cases::Case;
use crate::ledger::{Ledger, Mode};
use crate::prices::Prices;
use crate::tank_trace;

/// The kernels of one grid cycle, by [`Case::name`].
pub const GRID_KERNELS: [&str; 3] = ["Q15 FFT", "ChaCha20", "CRC-32"];

/// The grid frequency, Hz [I].
pub const GRID_HZ: f64 = 50.0;

/// The burst's ring-up, slowest-harmonic envelope time constants [I]
/// (e^-5: within 0.7 % of full swing).
pub const STARTUP_TAUS: f64 = 5.0;

/// The harmonic detector's state in every table.
pub const HARMONIC_DETECTOR: &str = "not measured (no golden reference)";

/// One Baseline A sum of a grid cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct GridBaseline {
    /// The Baseline A workloads summed, in [`GRID_KERNELS`] order.
    pub workloads: Vec<&'static str>,
    /// Their energy per grid cycle, J.
    pub energy_j: f64,
    /// The array's energy over Baseline A's (low..high).
    pub ratio: Pair,
}

/// One grid cycle at one pick, η and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// Each kernel's ledger total, J (low..high), in [`GRID_KERNELS`] order.
    pub parts: Vec<(&'static str, Pair)>,
    /// Their sum, J (low..high).
    pub energy_j: Pair,
    /// The array cycles of the three runs.
    pub cycles: u64,
    /// Every Baseline A sum (one per CRC-32 row).
    pub baseline: Vec<GridBaseline>,
}

/// The tank of one grid cycle at one pick and mode, continuous vs burst.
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
    /// The grid cycle's ledger at that η, J (low..high).
    pub ledger_j: Pair,
    /// The burst's trace cycles.
    pub busy_cycles: u64,
    /// Array cycles in one grid period.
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
    /// Whether ring-up and burst fit in one grid period.
    pub burst_fits: bool,
    /// Continuous tank overhead per grid cycle, J (a lower bound).
    pub continuous_j: f64,
    /// Burst tank overhead per grid cycle, J (an upper bound).
    pub burst_j: f64,
    /// Idle cycles past which a burst costs less than ringing on.
    pub breakeven_idle_cycles: f64,
}

/// The grid kernels of `cases`, in [`GRID_KERNELS`] order.
pub fn grid_cases(cases: &[Case]) -> Result<Vec<&Case>, String> {
    GRID_KERNELS
        .iter()
        .map(|n| {
            cases
                .iter()
                .find(|c| c.name == *n)
                .ok_or_else(|| format!("no {n} case"))
        })
        .collect()
}

/// Every Baseline A sum of a grid cycle: one per combination of the
/// kernels' Baseline A rows.
pub fn baseline_sums() -> Result<Vec<(Vec<&'static str>, f64)>, String> {
    let mut sums = vec![(Vec::new(), 0.0)];
    for n in GRID_KERNELS {
        let rows: Vec<Baseline> = baseline::rows_for(n)?;
        if rows.is_empty() {
            return Err(format!("{n}: no Baseline A row"));
        }
        let mut next = Vec::new();
        for (w, e) in &sums {
            for b in &rows {
                let mut w = w.clone();
                w.push(b.workload);
                next.push((w, e + b.energy));
            }
        }
        sums = next;
    }
    Ok(sums)
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

fn ledger(cs: &[&Case], p: &Prices, eta: f64, mode: Mode) -> Vec<(&'static str, Pair)> {
    cs.iter()
        .map(|c| {
            let (k, sh) = run_of(c);
            (c.name, Ledger::of(k, &sh, p, eta, mode).total())
        })
        .collect()
}

fn sum(parts: &[(&'static str, Pair)]) -> Pair {
    parts.iter().fold((0.0, 0.0), |a, x| add(a, x.1))
}

/// The grid rows: every pick of `prices`, every η of its set, both modes.
pub fn rows(cases: &[Case], prices: &[Prices]) -> Result<Vec<GridRow>, String> {
    let cs = grid_cases(cases)?;
    let sums = baseline_sums()?;
    let cycles = cs.iter().map(|c| run_of(c).0.cycles).sum();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let parts = ledger(&cs, p, eta, mode);
                let e = sum(&parts);
                let baseline = sums
                    .iter()
                    .map(|(w, a)| GridBaseline {
                        workloads: w.clone(),
                        energy_j: *a,
                        ratio: (e.0 / a, e.1 / a),
                    })
                    .collect();
                out.push(GridRow {
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    parts,
                    energy_j: e,
                    cycles,
                    baseline,
                });
            }
        }
    }
    Ok(out)
}

/// The tank profiles: every pick of `prices`, both modes (module docs).
pub fn tank(cases: &[Case], prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
    let cs = grid_cases(cases)?;
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            let mut data = Vec::new();
            let mut stage = None;
            for c in &cs {
                let t = tank_trace::rows(c.run.engine.array().config(), mode)?;
                data.extend(t.rows.iter().map(|r| r.data_f));
                stage = Some(t.stage);
            }
            let stage = stage.ok_or("no grid kernel")?;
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
            let period = (p.hz / GRID_HZ).round() as u64;
            let enable_j = plan.enable.iter().fold(0.0, |a, x| a + x);
            let burst = stored + startup * per_cycle;
            let eta = mid_eta(p);
            out.push(TankProfile {
                set: p.name.clone(),
                label: p.label(),
                mode,
                eta,
                ledger_j: sum(&ledger(&cs, p, eta, mode)),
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
            });
        }
    }
    Ok(out)
}

fn pair(x: Pair, scale: f64, prec: usize) -> String {
    format!("{:.prec$}..{:.prec$}", x.0 * scale, x.1 * scale)
}

/// App 1's markdown section: the ledger table per set, then the tank.
pub fn markdown(rows: &[GridRow], tank: &[TankProfile]) -> String {
    let mut s = format!(
        "## App 1: grid_phasor_monitor (#45)\n\nOne grid cycle = {} once each, priced by the ledger at every η of the set; Baseline A = the exact sum of the matching Baseline A rows (one sum per CRC-32 row). Ratio = the array's energy over Baseline A's. Harmonic detector: {HARMONIC_DETECTOR}.\n",
        GRID_KERNELS.join(" + ")
    );
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Mode | η | {} | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio | Harmonic detector |\n|---|---|---|---|---|---|---|---|---|---|",
                r.set,
                r.label,
                GRID_KERNELS.map(|k| format!("{k} (nJ)")).join(" | ")
            );
        }
        let parts: Vec<String> = r.parts.iter().map(|x| pair(x.1, 1e9, 3)).collect();
        for b in &r.baseline {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | `{}` | {:.3} | {} | {HARMONIC_DETECTOR} |",
                r.mode.name(),
                r.eta,
                parts.join(" | "),
                pair(r.energy_j, 1e9, 3),
                b.workloads.join(" + "),
                b.energy_j * 1e9,
                pair(b.ratio, 1.0, 4)
            );
        }
    }
    let _ = writeln!(
        s,
        "\n### Continuous vs burst, one grid period at {GRID_HZ} Hz [I]\n\nAssumed: three kernels back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, {PHASES} rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the {STARTUP_TAUS}-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.\n\n| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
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
    s
}
