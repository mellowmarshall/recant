//! Multi-thread S2LAL/2LAL barrel-core throughput/energy sweep and
//! park-at-peak retention policy analyzer (issue #2492, Part of #36, #2).
//!
//! Composes directly with [`Core`], [`Timing`], [`Gating`], [`Hold`],
//! [`Ledger`], [`crate::tank::Recovery`], and
//! [`crate::trace::verify_forward_reverse_symmetry`] to execute real
//! reversible PISA-T programs across barrel thread counts (`1..=16`) with
//! lockstep emulator parity and exact integer attojoule tank conservation.

mod conservation;
mod render;
mod retention;

use std::collections::BTreeSet;

use recant_emu::machine::{Dir, Machine};

use self::conservation::{compute_effective_eta, verify_tank_conservation};
use crate::energy::Ledger;
pub use crate::energy::{Gating, Hold};
use crate::pipeline::{Core, UnFetch};
use crate::tank::reference_prices;
use crate::timing::Timing;
pub use crate::trace::Family;
use crate::trace::{TraceConfig, verify_forward_reverse_with_telemetry};

pub use render::{
    render_retention_json, render_retention_markdown, render_smt_sweep_json,
    render_smt_sweep_markdown,
};
pub use retention::{
    MAX_RETENTION_WINDOW, RetentionConfig, RetentionPolicy, RetentionReport, RetentionRow,
    analyze_retention_policies,
};

/// Canonical JSON schema version for SMT sweep and retention reports.
pub const SMT_SWEEP_SCHEMA_VERSION: &str = "1.0.0";

/// Maximum active barrel threads permitted in one sweep configuration.
pub const MAX_SMT_THREADS: usize = 16;

/// Validated configuration for [`run_smt_sweep`] and [`run_smt_sweep_with`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmtSweepConfig {
    /// Active thread counts to sweep (non-empty, unique, each in `1..=16`).
    pub thread_counts: Vec<usize>,
    /// Adiabatic clock family (`S2lal`: 8 phases, `Lal2`: 4 grouped phases).
    pub family: Family,
    /// Per-thread retired instruction cap per direction (`> 0`).
    pub limit_per_thread: u64,
    /// Datapath gating policy (`Gating::Clocked` or `Gating::Ideal`).
    pub gating: Gating,
    /// Context retention policy (`Hold::All`, `Hold::Live`, or `Hold::Stopped`).
    pub hold: Hold,
    /// Enable Invariant-9 2-wide dual-issue bundling (`Core::with_dual_issue`).
    pub dual_issue: bool,
    /// Un-fetch source for WB (`UnFetch::Carried` or `UnFetch::Reread`).
    pub unfetch: UnFetch,
    /// Optional per-thread launch stagger stride in whole barrel turns.
    pub stagger_stride_turns: u64,
}

impl Default for SmtSweepConfig {
    fn default() -> Self {
        Self {
            thread_counts: vec![1, 2, 4, 8],
            family: Family::S2lal,
            limit_per_thread: 10_000,
            gating: Gating::Clocked,
            hold: Hold::Stopped,
            dual_issue: true,
            unfetch: UnFetch::Carried,
            stagger_stride_turns: 0,
        }
    }
}

impl SmtSweepConfig {
    /// Validate every configuration bound, failing closed on invalid inputs.
    pub fn validate(&self) -> Result<(), String> {
        if self.thread_counts.is_empty() {
            return Err("thread_counts must not be empty".into());
        }
        if self.limit_per_thread == 0 {
            return Err("limit_per_thread must be positive".into());
        }
        let base_timing = Timing::at(reference_prices()?.hz)?;
        let mut seen = BTreeSet::new();
        for &threads in &self.thread_counts {
            if threads == 0 || threads > MAX_SMT_THREADS {
                return Err(format!(
                    "thread count {threads} out of valid range 1..={MAX_SMT_THREADS}"
                ));
            }
            if !seen.insert(threads) {
                return Err(format!("duplicate thread count {threads}"));
            }
            let barrel_slots = base_timing.min_threads().max(threads);
            let max_delay = (threads.saturating_sub(1) as u64)
                .checked_mul(self.stagger_stride_turns)
                .and_then(|v| v.checked_mul(barrel_slots as u64))
                .ok_or_else(|| format!("stagger delay overflow for {threads} threads"))?;
            if max_delay > Core::MAX_LAUNCH_DELAY {
                return Err(format!(
                    "stagger delay {max_delay} exceeds MAX_LAUNCH_DELAY ({})",
                    Core::MAX_LAUNCH_DELAY
                ));
            }
        }
        Ok(())
    }
}

/// Verified throughput, energy, and resonant tank metrics at one thread count.
#[derive(Clone, Debug, PartialEq)]
pub struct SmtPoint {
    /// Active threads executed in this configuration.
    pub threads: usize,
    /// Physical barrel slots (`max(min_threads, threads)`).
    pub barrel_slots: usize,
    /// Clock family (`S2lal` or `Lal2`).
    pub family: Family,
    /// Number of clock phases per cycle (8 for S2LAL, 4 for 2LAL).
    pub phases_per_cycle: usize,
    /// Total instructions retired across both forward and reverse legs.
    pub total_retired: u64,
    /// Total clock cycles elapsed across both forward and reverse legs.
    pub total_cycles: u64,
    /// Aggregate instructions retired per clock cycle (`total_retired / total_cycles`).
    pub ipc: f64,
    /// Clock cycles where a runnable scheduled slot waited on launch stagger.
    pub stall_cycles: u64,
    /// Clock cycles where ID rejected a fetched second bundle candidate.
    pub pair_blocked_cycles: u64,
    /// Peak simultaneous registers retained at peak (`PEAK`, excluding NullZero).
    pub peak_parked_regs: usize,
    /// Forward-leg restated core energy (median wire, joules).
    pub forward_core_j: f64,
    /// Reverse-leg restated core energy (median wire, joules).
    pub reverse_core_j: f64,
    /// Combined restated core energy per retired instruction (joules).
    pub energy_per_retired_j: f64,
    /// Continuous forward+reverse tank gross input energy (attojoules).
    pub tank_input_aj: u128,
    /// Continuous forward+reverse tank recovered energy (attojoules).
    pub tank_recovered_aj: u128,
    /// Continuous forward+reverse tank dissipated energy (attojoules).
    pub tank_dissipated_aj: u128,
    /// Net closing-minus-opening stored tank energy (attojoules).
    pub tank_stored_delta_aj: i128,
    /// Effective continuous tank recovery ratio (`tank_recovered_aj / tank_input_aj`).
    pub effective_eta: f64,
    /// Exact integer attojoule tank conservation held across both legs.
    pub conservation_ok: bool,
    /// Full forward/reverse lockstep and architectural restoration held.
    pub symmetry_ok: bool,
}

/// Complete multi-thread barrel sweep report across all configured thread counts.
#[derive(Clone, Debug, PartialEq)]
pub struct SmtSweepReport {
    /// Canonical schema version (`SMT_SWEEP_SCHEMA_VERSION`).
    pub schema_version: &'static str,
    /// Caller-provided workload identifier.
    pub workload: String,
    /// Calibration and provenance label from the reference stage-2 price set.
    pub provenance_label: String,
    /// Reference stage-2 clock frequency in hertz.
    pub clock_hz: f64,
    /// Reference stage-2 resonant tank efficiency η.
    pub reference_eta: f64,
    /// Validated configuration used for this sweep.
    pub config: SmtSweepConfig,
    /// Per-thread-count sweep points in `config.thread_counts` order.
    pub points: Vec<SmtPoint>,
}

impl SmtSweepReport {
    /// Render this report as canonical RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        render_smt_sweep_json(self)
    }

    /// Render this report as a clean Markdown summary table.
    pub fn to_markdown(&self) -> String {
        render_smt_sweep_markdown(self)
    }
}

/// Number of clock phases per cycle for `family`.
pub const fn phases_per_cycle(family: Family) -> usize {
    match family {
        Family::S2lal => 8,
        Family::Lal2 => 4,
    }
}

/// Construct a validated barrel [`Core`] for `threads` active machines.
fn build_sweep_core(
    config: &SmtSweepConfig,
    base_timing: Timing,
    threads: usize,
    machines: Vec<Machine>,
) -> Result<(Core, Timing), String> {
    if machines.len() != threads {
        return Err(format!(
            "expected {threads} machines for sweep point, got {}",
            machines.len()
        ));
    }
    let mut timing = base_timing;
    timing.threads = base_timing.min_threads().max(threads);
    if machines.len() > timing.threads {
        return Err(format!(
            "{} machines exceed {} barrel slots",
            machines.len(),
            timing.threads
        ));
    }
    for (idx, m) in machines.iter().enumerate() {
        if m.prog.is_empty() {
            return Err(format!("thread {idx}: program memory must not be empty"));
        }
        if m.regs.is_empty() {
            return Err(format!("thread {idx}: register file must not be empty"));
        }
        if m.dir != Dir::Forward {
            return Err(format!("thread {idx}: expected forward initial direction"));
        }
    }
    let mut core = Core::new(timing, config.unfetch, machines);
    if config.stagger_stride_turns > 0 {
        let mut offsets = Vec::with_capacity(threads);
        for t in 0..threads {
            let delay = (t as u64)
                .checked_mul(config.stagger_stride_turns)
                .and_then(|v| v.checked_mul(timing.threads as u64))
                .ok_or_else(|| format!("thread {t}: launch delay overflow"))?;
            if delay > Core::MAX_LAUNCH_DELAY {
                return Err(format!(
                    "thread {t}: launch delay {delay} exceeds MAX_LAUNCH_DELAY ({})",
                    Core::MAX_LAUNCH_DELAY
                ));
            }
            offsets.push(delay);
        }
        core = core.with_launch_offsets(&offsets);
    }
    if config.dual_issue {
        core = core.with_dual_issue();
    }
    Ok((core, timing))
}

/// Run a multi-thread barrel sweep using a template pool of machines.
///
/// For each thread count `n` in `config.thread_counts`, thread `i` receives
/// `machines[i % machines.len()]`. Fails closed on empty `machines`, invalid
/// configuration, lockstep mismatch, reversal drift, or tank conservation error.
pub fn run_smt_sweep(
    config: &SmtSweepConfig,
    workload: &str,
    machines: &[Machine],
) -> Result<SmtSweepReport, String> {
    if machines.is_empty() {
        return Err("machines template slice must not be empty".into());
    }
    run_smt_sweep_with(config, workload, |threads| {
        Ok((0..threads)
            .map(|i| machines[i % machines.len()].clone())
            .collect())
    })
}

/// Run a multi-thread barrel sweep with a custom per-thread-count builder.
pub fn run_smt_sweep_with<F>(
    config: &SmtSweepConfig,
    workload: &str,
    mut build_machines: F,
) -> Result<SmtSweepReport, String>
where
    F: FnMut(usize) -> Result<Vec<Machine>, String>,
{
    config.validate()?;
    let prices = reference_prices()?;
    let eta = *prices
        .etas()
        .first()
        .ok_or_else(|| "reference price set has no tank efficiency".to_string())?;
    let base_timing = Timing::at(prices.hz)?;
    let trace_cfg = TraceConfig {
        family: config.family,
        max_cycles: 0,
    };

    let mut points = Vec::with_capacity(config.thread_counts.len());
    for &threads in &config.thread_counts {
        let machines = build_machines(threads)?;
        let (core, timing) = build_sweep_core(config, base_timing, threads, machines)?;
        let (sym, telemetry, bits) =
            verify_forward_reverse_with_telemetry(core, config.limit_per_thread, trace_cfg)?;

        let fwd = &sym.forward;
        let rev = &sym.reverse;
        if fwd.events.retired != rev.events.retired
            || fwd.events.passes != rev.events.passes
            || fwd.trace.closing != rev.trace.opening
        {
            return Err(format!(
                "thread count {threads}: forward/reverse symmetry mismatch"
            ));
        }
        let total_retired = fwd
            .events
            .retired
            .checked_add(rev.events.retired)
            .ok_or("retired instruction count overflow")?;
        let total_cycles = fwd
            .events
            .cycles
            .checked_add(rev.events.cycles)
            .ok_or("cycle count overflow")?;
        if total_retired == 0 || total_cycles == 0 {
            return Err(format!(
                "thread count {threads}: zero retired ({total_retired}) or zero cycles ({total_cycles})"
            ));
        }

        let (tank_input_aj, tank_recovered_aj, tank_dissipated_aj, tank_stored_delta_aj) =
            verify_tank_conservation(fwd.trace.opening, fwd.trace.closing, rev.trace.closing)?;
        let effective_eta = compute_effective_eta(tank_recovered_aj, tank_input_aj)?;

        let fwd_ledger = Ledger::of(&fwd.events, &bits, prices, eta, config.gating, config.hold);
        let rev_ledger = Ledger::of(&rev.events, &bits, prices, eta, config.gating, config.hold);
        let forward_core_j = fwd_ledger.core_restated().0;
        let reverse_core_j = rev_ledger.core_restated().0;
        let ipc = total_retired as f64 / total_cycles as f64;
        let energy_per_retired_j = (forward_core_j + reverse_core_j) / total_retired as f64;
        if !forward_core_j.is_finite()
            || forward_core_j <= 0.0
            || !reverse_core_j.is_finite()
            || reverse_core_j <= 0.0
            || !ipc.is_finite()
            || ipc <= 0.0
            || !energy_per_retired_j.is_finite()
            || energy_per_retired_j <= 0.0
        {
            return Err(format!(
                "thread count {threads}: non-finite or non-positive energy/throughput metric"
            ));
        }

        points.push(SmtPoint {
            threads,
            barrel_slots: timing.threads,
            family: config.family,
            phases_per_cycle: phases_per_cycle(config.family),
            total_retired,
            total_cycles,
            ipc,
            stall_cycles: telemetry.stall_cycles,
            pair_blocked_cycles: telemetry.pair_blocked_cycles,
            peak_parked_regs: telemetry.peak_parked_regs,
            forward_core_j,
            reverse_core_j,
            energy_per_retired_j,
            tank_input_aj,
            tank_recovered_aj,
            tank_dissipated_aj,
            tank_stored_delta_aj,
            effective_eta,
            conservation_ok: true,
            symmetry_ok: true,
        });
    }

    Ok(SmtSweepReport {
        schema_version: SMT_SWEEP_SCHEMA_VERSION,
        workload: workload.to_string(),
        provenance_label: prices.label(),
        clock_hz: prices.hz,
        reference_eta: eta,
        config: config.clone(),
        points,
    })
}
