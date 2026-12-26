//! Park-at-peak retention policy breakeven analyzer (issue #2492).
//!
//! Evaluates identical idle-context workloads under [`Hold::All`] (kept held)
//! vs #301 domain stop-and-restart ([`Hold::Stopped`]) across configurable idle
//! window lengths and both [`Gating::Ideal`] and [`Gating::Clocked`], computing
//! the exact crossover idle-cycle threshold via [`crate::stop::breakeven`].

use std::collections::BTreeSet;

use recant_emu::encoding::encode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, LIVE, Machine, PEAK, Trap};

use super::SMT_SWEEP_SCHEMA_VERSION;
use super::render::{render_retention_json, render_retention_markdown};
use crate::energy::{Gating, Hold, Ledger, Prices};
use crate::events::{Bits, Events};
use crate::pipeline::{Core, UnFetch};
use crate::stop::breakeven;
use crate::tank::{Recovery, core_bits, reference_prices};
use crate::timing::Timing;

/// Upper bound on any single simulated idle window length, in cycles.
pub const MAX_RETENTION_WINDOW: u64 = 100_000;

/// Retention policy for a released idle barrel context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// Keep the idle context's rings clocked (`Hold::All`).
    Held,
    /// Stop the idle context's rings via #301 domain stop and restart (`Hold::Stopped`).
    Stopped,
}

impl RetentionPolicy {
    /// Stable machine-readable JSON key.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Stopped => "stopped",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Held => "Hold::Held",
            Self::Stopped => "Hold::Stopped",
        }
    }
}

/// Configuration for [`analyze_retention_policies`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetentionConfig {
    /// Distinct positive idle window lengths (in clock cycles) to evaluate.
    pub idle_windows: Vec<u64>,
    /// Distinct datapath gating policies to evaluate (default: Ideal and Clocked).
    pub gatings: Vec<Gating>,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            idle_windows: vec![1, 5, 10, 20, 40, 80, 160, 500],
            gatings: vec![Gating::Ideal, Gating::Clocked],
        }
    }
}

impl RetentionConfig {
    /// Validate idle windows and gating configurations, failing closed.
    pub fn validate(&self) -> Result<(), String> {
        if self.idle_windows.is_empty() {
            return Err("idle_windows must not be empty".into());
        }
        let mut seen_windows = BTreeSet::new();
        for &w in &self.idle_windows {
            if w == 0 || w > MAX_RETENTION_WINDOW {
                return Err(format!(
                    "idle window {w} out of valid range 1..={MAX_RETENTION_WINDOW}"
                ));
            }
            if !seen_windows.insert(w) {
                return Err(format!("duplicate idle window {w}"));
            }
        }
        if self.gatings.is_empty() {
            return Err("gatings must not be empty".into());
        }
        let mut seen_gatings = BTreeSet::new();
        for &g in &self.gatings {
            let tag = match g {
                Gating::Ideal => 0u8,
                Gating::Clocked => 1u8,
            };
            if !seen_gatings.insert(tag) {
                return Err(format!("duplicate gating policy {g:?}"));
            }
        }
        Ok(())
    }
}

/// Policy comparison at one `(gating, idle_cycles)` operating point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RetentionRow {
    /// Datapath gating mode (`Gating::Ideal` or `Gating::Clocked`).
    pub gating: Gating,
    /// Verified idle interval length of the released context, in clock cycles.
    pub idle_cycles: u64,
    /// Restated core energy when keeping the idle context clocked (`Hold::All`), joules.
    pub held_core_j: f64,
    /// Restated core energy when stopping and restarting the idle context over the window, joules.
    pub stopped_core_j: f64,
    /// Restated core energy of the threshold-gated `Ledger::of(..., Hold::Stopped)` policy, joules.
    pub policy_gated_core_j: f64,
    /// Energy saved by stopping (`held_core_j - stopped_core_j`; positive favors Stopped).
    pub delta_j: f64,
    /// Lower-energy retention policy at this idle window length.
    pub winner: RetentionPolicy,
    /// Whether the parked context woke cleanly in reverse after the idle interval.
    pub wake_verified: bool,
}

/// Complete park-at-peak retention policy and breakeven report.
#[derive(Clone, Debug, PartialEq)]
pub struct RetentionReport {
    /// Canonical schema version (`SMT_SWEEP_SCHEMA_VERSION`).
    pub schema_version: &'static str,
    /// Calibration and provenance label from the reference stage-2 price set.
    pub provenance_label: String,
    /// Reference clock frequency in hertz.
    pub clock_hz: f64,
    /// Reference resonant tank efficiency η.
    pub reference_eta: f64,
    /// Exact crossover idle length in cycles from [`crate::stop::breakeven`].
    pub breakeven_cycles: f64,
    /// Architectural held bits of one barrel context.
    pub context_bits: u64,
    /// Held-bit energy per cycle (median wire, clock loss included), joules.
    pub hold_per_bit_cycle_j: f64,
    /// Stopped-domain energy per bit per cycle (#301), joules.
    pub stopped_per_bit_cycle_j: f64,
    /// Domain stop-and-restart overhead per bit (#301), joules.
    pub restart_charge_per_bit_j: f64,
    /// True when exact crossover verification passed on both sides of `breakeven_cycles`.
    pub crossover_verified: bool,
    /// Evaluated rows ordered by `config.gatings`, then `config.idle_windows`.
    pub rows: Vec<RetentionRow>,
}

impl RetentionReport {
    /// Render this retention report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        render_retention_json(self)
    }

    /// Render this retention report as a clean Markdown summary table.
    pub fn to_markdown(&self) -> String {
        render_retention_markdown(self)
    }
}

fn parked_machine() -> Machine {
    let r1 = Reg::from_bits(1);
    let prog = vec![
        encode(Instr::Addi { d: r1, imm: 7 }),
        encode(Instr::Park { d: r1 }),
        encode(Instr::Halt),
    ];
    Machine::new(prog, 32, 0)
}

fn halt_machine() -> Machine {
    Machine::new(vec![encode(Instr::Halt)], 32, 0)
}

fn worker_machine() -> Machine {
    let r2 = Reg::from_bits(2);
    Machine::new(
        vec![encode(Instr::Addi { d: r2, imm: 1 }), encode(Instr::Halt)],
        32,
        0,
    )
}

fn empty_stop_machine() -> Machine {
    Machine::new(Vec::new(), 32, 0)
}

/// Simulate a real 5-thread barrel pipeline where Thread 0 parks `r1` at peak,
/// is released by the host (`Core::take(0)`), remains released for exactly
/// `window_cycles` clock cycles while a worker executes on another slot, and
/// then reverses cleanly back to its unparked initial state.
fn simulate_idle_window(timing: Timing, window_cycles: u64) -> Result<(Events, Bits), String> {
    let initial = parked_machine();
    let machines = vec![
        initial.clone(),
        halt_machine(),
        halt_machine(),
        halt_machine(),
        halt_machine(),
    ];
    let mut core = Core::new(timing, UnFetch::Carried, machines);
    let mut recovery = Recovery::new(&core)?;
    core.run_observed(
        100,
        |_, _| {},
        |snap| {
            let _ = recovery.push(snap);
        },
    )
    .map_err(|v| v.to_string())?;
    let r1 = Reg::from_bits(1);
    if core.threads[0].stop != Some(Trap::THalt)
        || core.threads[0].m.reg(r1) != 7
        || core.threads[0].m.park[r1.index()] != PEAK
    {
        return Err("parked thread did not reach expected peak-parked HALT state".into());
    }
    let parked_state = core.take(0);
    if parked_state.trap() != Some(Trap::THalt) {
        return Err("released parked thread lost THalt outcome".into());
    }

    let c1 = core.cycle;
    let mut offsets = [0u64; 5];
    let (worker_slot, worker, limit) = if window_cycles == 1 {
        (2usize, empty_stop_machine(), 10u64)
    } else if window_cycles == 5 {
        (1usize, empty_stop_machine(), 10u64)
    } else if !window_cycles.is_multiple_of(5) {
        let slot = ((c1 + window_cycles - 1) % 5) as usize;
        if slot == 0 {
            return Err(format!("internal slot collision at window {window_cycles}"));
        }
        if window_cycles >= 7 {
            offsets[slot] = window_cycles - 7;
            (slot, worker_machine(), 10u64)
        } else {
            (slot, halt_machine(), 10u64)
        }
    } else {
        offsets[1] = window_cycles - 6;
        (1usize, worker_machine(), 1u64)
    };

    core.load(worker_slot, worker).map_err(|v| v.to_string())?;
    core = core.with_launch_offsets(&offsets);
    core.events = Events::default();

    let mut phase2_recovery = Recovery::new(&core)?;
    core.run_checked(
        limit,
        |_, _| {},
        |view| {
            phase2_recovery.push(view.snap)?;
            Ok(())
        },
    )
    .map_err(|v| v.to_string())?;

    let ev = core.events.clone();
    let bits = core_bits(&core);
    if ev.cycles != window_cycles
        || !ev.released_ended.is_empty()
        || ev.released_open != [window_cycles, 0, 0, 0, 0]
    {
        return Err(format!(
            "idle window {window_cycles}: expected exact released interval, got cycles={} open={:?} ended={:?}",
            ev.cycles, ev.released_open, ev.released_ended
        ));
    }

    core = core.with_launch_offsets(&[0; 5]);
    core.set_dir(0, Dir::Backward).map_err(|v| v.to_string())?;
    core.run(100, |_, _| {}).map_err(|v| v.to_string())?;
    let expected_restored = Machine {
        dir: Dir::Backward,
        ..initial
    };
    if core.threads[0].stop != Some(Trap::TPc)
        || core.threads[0].m.park[r1.index()] != LIVE
        || core.threads[0].m != expected_restored
    {
        return Err(format!(
            "idle window {window_cycles}: parked thread failed reverse wake restoration"
        ));
    }
    Ok((ev, bits))
}

fn evaluate_window_row(
    ev: &Events,
    bits: &Bits,
    prices: &Prices,
    eta: f64,
    gating: Gating,
    idle_cycles: u64,
    breakeven_cycles: f64,
) -> Result<RetentionRow, String> {
    let hold_per_bit = prices.hold_at(eta).0;
    let held_core_j = Ledger::of(ev, bits, prices, eta, gating, Hold::All)
        .core_restated()
        .0;
    let policy_gated_core_j = Ledger::of(ev, bits, prices, eta, gating, Hold::Stopped)
        .core_restated()
        .0;
    let forced_savings_j = bits.context as f64
        * (idle_cycles as f64 * (hold_per_bit - prices.restart.stopped) - prices.restart.charge());
    let stopped_core_j = held_core_j - forced_savings_j;
    let delta_j = held_core_j - stopped_core_j;

    if !held_core_j.is_finite()
        || !stopped_core_j.is_finite()
        || !policy_gated_core_j.is_finite()
        || held_core_j <= 0.0
        || stopped_core_j <= 0.0
    {
        return Err(format!(
            "non-finite or non-positive retention energy at window {idle_cycles}"
        ));
    }

    let winner = if stopped_core_j < held_core_j {
        RetentionPolicy::Stopped
    } else {
        RetentionPolicy::Held
    };

    let tol = 1e-12 * held_core_j.abs().max(1e-30);
    if (idle_cycles as f64) < breakeven_cycles {
        if held_core_j >= stopped_core_j || winner != RetentionPolicy::Held {
            return Err(format!(
                "below breakeven ({idle_cycles} < {breakeven_cycles}): expected Held < Stopped"
            ));
        }
        if (policy_gated_core_j - held_core_j).abs() > tol {
            return Err(format!(
                "below breakeven ({idle_cycles}): policy-gated Hold::Stopped diverged from Hold::All"
            ));
        }
    } else if (idle_cycles as f64) > breakeven_cycles {
        if stopped_core_j >= held_core_j || winner != RetentionPolicy::Stopped {
            return Err(format!(
                "above breakeven ({idle_cycles} > {breakeven_cycles}): expected Stopped < Held"
            ));
        }
        if (policy_gated_core_j - stopped_core_j).abs() > tol {
            return Err(format!(
                "above breakeven ({idle_cycles}): policy-gated Hold::Stopped diverged from forced stop"
            ));
        }
    }

    Ok(RetentionRow {
        gating,
        idle_cycles,
        held_core_j,
        stopped_core_j,
        policy_gated_core_j,
        delta_j,
        winner,
        wake_verified: true,
    })
}

/// Analyze park-at-peak retention policies across `config.idle_windows` and
/// `config.gatings`, verifying the exact breakeven crossover on both sides of
/// `breakeven(&p.restart, p.hold_at(eta).0)`.
pub fn analyze_retention_policies(config: &RetentionConfig) -> Result<RetentionReport, String> {
    config.validate()?;
    let prices = reference_prices()?;
    let eta = *prices
        .etas()
        .first()
        .ok_or_else(|| "reference price set has no tank efficiency".to_string())?;
    let timing = Timing::at(prices.hz)?;
    let hold_per_bit = prices.hold_at(eta).0;
    let breakeven_cycles = breakeven(&prices.restart, hold_per_bit);
    if !breakeven_cycles.is_finite() || breakeven_cycles <= 1.0 {
        return Err(format!(
            "invalid retention breakeven_cycles: {breakeven_cycles}"
        ));
    }

    let below_win = if breakeven_cycles.fract() == 0.0 {
        (breakeven_cycles as u64).saturating_sub(1).max(1)
    } else {
        (breakeven_cycles.floor() as u64).max(1)
    };
    let above_win = if breakeven_cycles.fract() == 0.0 {
        (breakeven_cycles as u64) + 1
    } else {
        breakeven_cycles.ceil() as u64
    };
    let (below_ev, below_bits) = simulate_idle_window(timing, below_win)?;
    let (above_ev, above_bits) = simulate_idle_window(timing, above_win)?;
    for &gating in &config.gatings {
        let low_row = evaluate_window_row(
            &below_ev,
            &below_bits,
            prices,
            eta,
            gating,
            below_win,
            breakeven_cycles,
        )?;
        let high_row = evaluate_window_row(
            &above_ev,
            &above_bits,
            prices,
            eta,
            gating,
            above_win,
            breakeven_cycles,
        )?;
        if low_row.winner != RetentionPolicy::Held || high_row.winner != RetentionPolicy::Stopped {
            return Err(format!(
                "crossover verification failed around {breakeven_cycles} for {gating:?}"
            ));
        }
    }

    let mut simulated = Vec::with_capacity(config.idle_windows.len());
    for &window in &config.idle_windows {
        let (ev, bits) = simulate_idle_window(timing, window)?;
        simulated.push((window, ev, bits));
    }

    let mut rows = Vec::with_capacity(config.gatings.len() * config.idle_windows.len());
    for &gating in &config.gatings {
        for (window, ev, bits) in &simulated {
            rows.push(evaluate_window_row(
                ev,
                bits,
                prices,
                eta,
                gating,
                *window,
                breakeven_cycles,
            )?);
        }
    }

    Ok(RetentionReport {
        schema_version: SMT_SWEEP_SCHEMA_VERSION,
        provenance_label: prices.label(),
        clock_hz: prices.hz,
        reference_eta: eta,
        breakeven_cycles,
        context_bits: below_bits.context,
        hold_per_bit_cycle_j: hold_per_bit,
        stopped_per_bit_cycle_j: prices.restart.stopped,
        restart_charge_per_bit_j: prices.restart.charge(),
        crossover_verified: true,
        rows,
    })
}
