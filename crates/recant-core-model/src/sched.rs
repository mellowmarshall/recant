//! Barrel-thread launch stagger search and Pass 3 evaluation for the 5-thread
//! adiabatic core pipeline (issues #879, #36, #27).
//!
//! Searches deterministic initial launch offsets (in whole barrel turns,
//! `slot_offset * timing.threads` cycles) across the barrel contexts so heavy
//! functional units (`Mul`, `Mem`, `Add`, `Shift`) in `EX` and `MEM` desynchronize
//! across threads, lowering peak capacitance and mean dummy ballast capacitance
//! (never regressing either relative to the unstaggered baseline, while breaking
//! ties on ballast enable switching energy and total cycles; `crate::tank`,
//! `UNCALIBRATED` / `[I]`: no `#23` gate criterion covers it) and preserving 0 invariant
//! violations and bit-exact lockstep parity with `recant-emu`.
//!
//! **Capacitance vs. enable-switching trade-off.** Desynchronizing bursts across
//! more cycles lowers peak active/total capacitance and mean per-cycle dummy
//! ballast capacitance, but can increase ballast enable-gate switching toggles
//! (`enable_j`) because the smaller ballast code changes more often over the
//! longer staggered run. Both metrics are reported directly on [`StaggerReport`]
//! and [`Pass3Comparison`].

use std::collections::BTreeSet;

use recant_emu::machine::Machine;

use crate::events::Events;
use crate::pipeline::{Core, UnFetch};
use crate::tank::{TankTrace, trace_core};
use crate::timing::Timing;

/// Configuration for [`search_stagger`] and [`compare_pass3`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaggerConfig {
    /// Maximum launch stagger per thread in barrel turns (`* timing.threads`
    /// clock cycles). Default: `6`.
    pub max_slot_offset: u64,
    /// Include core held-bit rings (`Bits::core()`) in [`TankTrace`]. Default: `true`.
    pub include_hold: bool,
    /// Enable Invariant-9 2-wide dual issue (`Core::with_dual_issue`). Default: `true`.
    pub dual_issue: bool,
}

impl Default for StaggerConfig {
    fn default() -> StaggerConfig {
        StaggerConfig {
            max_slot_offset: 6,
            include_hold: true,
            dual_issue: true,
        }
    }
}

/// Result of one hazard-free barrel run with specific per-thread launch offsets.
#[derive(Clone, Debug)]
pub struct StaggerRun {
    /// Initial launch delay per thread, in clock cycles.
    pub offsets: Vec<u64>,
    /// Pipeline event counts (retired, cycles, bundles, pairing_rate, ...).
    pub events: Events,
    /// Measured per-cycle 8-phase resonant tank trace (`UNCALIBRATED` / `[I]`).
    pub tank: TankTrace,
}

/// Comparison between naive unstaggered execution (`offsets = [0; N]`) and the
/// best hazard-free launch stagger found by [`search_stagger`].
#[derive(Clone, Debug)]
pub struct StaggerReport {
    /// Naive unstaggered baseline (`offsets = [0; threads]`).
    pub baseline: StaggerRun,
    /// Best hazard-free staggered run found.
    pub best: StaggerRun,
    /// Total distinct stagger candidates simulated.
    pub candidates_evaluated: usize,
}

impl StaggerReport {
    /// Peak total tank capacitance reduction (`baseline - best`, F).
    pub fn peak_reduction_f(&self) -> f64 {
        self.baseline.tank.peak_f() - self.best.tank.peak_f()
    }

    /// Peak active (dynamic) capacitance reduction (`baseline - best`, F).
    pub fn active_peak_reduction_f(&self) -> f64 {
        self.baseline.tank.active_peak_f() - self.best.tank.active_peak_f()
    }

    /// Mean per-cycle dummy ballast capacitance reduction (`baseline - best`, F).
    pub fn ballast_reduction_f(&self) -> f64 {
        self.baseline.tank.mean_ballast_f() - self.best.tank.mean_ballast_f()
    }

    /// Total ballast enable switching energy delta (`baseline - best`, J;
    /// positive = lower switching energy, negative = enable-switching trade-off
    /// against lower peak and mean ballast capacitance).
    pub fn enable_reduction_j(&self) -> f64 {
        self.baseline.tank.enable_j() - self.best.tank.enable_j()
    }

    /// Dual-issue pairing-rate delta (`best - baseline`).
    pub fn pairing_rate_delta(&self) -> f64 {
        self.best.events.pairing_rate() - self.baseline.events.pairing_rate()
    }
}

/// End-to-end comparison between naive unscheduled + unstaggered execution and
/// Pass 3 scheduled + barrel-staggered execution on `Core::with_dual_issue()`.
#[derive(Clone, Debug)]
pub struct Pass3Comparison {
    /// Unscheduled programs with zero launch stagger.
    pub naive: StaggerRun,
    /// Pass 3 scheduled programs with the best barrel launch stagger.
    pub scheduled: StaggerRun,
    /// Number of stagger candidates evaluated on the scheduled machines.
    pub candidates_evaluated: usize,
}

impl Pass3Comparison {
    /// Dual-issue pairing rate of the naive baseline.
    pub fn pairing_rate_before(&self) -> f64 {
        self.naive.events.pairing_rate()
    }

    /// Dual-issue pairing rate after Pass 3 scheduling and stagger.
    pub fn pairing_rate_after(&self) -> f64 {
        self.scheduled.events.pairing_rate()
    }

    /// Peak total capacitance reduction (`naive - scheduled`, F).
    pub fn peak_reduction_f(&self) -> f64 {
        self.naive.tank.peak_f() - self.scheduled.tank.peak_f()
    }

    /// Peak active capacitance reduction (`naive - scheduled`, F).
    pub fn active_peak_reduction_f(&self) -> f64 {
        self.naive.tank.active_peak_f() - self.scheduled.tank.active_peak_f()
    }

    /// Mean per-cycle dummy ballast capacitance reduction (`naive - scheduled`, F).
    pub fn ballast_reduction_f(&self) -> f64 {
        self.naive.tank.mean_ballast_f() - self.scheduled.tank.mean_ballast_f()
    }

    /// Total ballast enable switching energy delta (`naive - scheduled`, J;
    /// positive = lower switching energy, negative = enable-switching trade-off
    /// against lower peak and mean ballast capacitance).
    pub fn enable_reduction_j(&self) -> f64 {
        self.naive.tank.enable_j() - self.scheduled.tank.enable_j()
    }
}

/// Deterministic comparison key where smaller tuples are strictly better:
/// 1. Peak total carrying stages (lowest peak capacitance).
/// 2. Peak active carrying stages.
/// 3. Mean ballast capacitance per cycle (in millistages).
/// 4. Total ballast enable switching energy (in attojoules).
/// 5. Total cycles (minimal launch-stagger overhead on ties).
fn run_rank(r: &StaggerRun) -> (u64, u64, u64, u64, u64) {
    let mean_ballast_mstages = if r.tank.stage.c > 0.0 {
        ((r.tank.mean_ballast_f() / r.tank.stage.c) * 1000.0).round() as u64
    } else {
        0
    };
    let enable_aj = (r.tank.enable_j() * 1e18).round() as u64;
    (
        r.tank.peak_stages(),
        r.tank.active_peak_stages(),
        mean_ballast_mstages,
        enable_aj,
        r.events.cycles,
    )
}

/// True when `cand` does not regress peak capacitance or mean ballast
/// capacitance relative to `baseline` (preventing pathological staggers that
/// lower peak only by inserting idle ramp-up/drain cycles that inflate ballast).
fn dominates_baseline(cand: &StaggerRun, baseline: &StaggerRun) -> bool {
    cand.tank.peak_stages() <= baseline.tank.peak_stages()
        && cand.tank.mean_ballast_f() <= baseline.tank.mean_ballast_f() + 1e-24
}

fn is_better(cand: &StaggerRun, best: &StaggerRun, baseline: &StaggerRun) -> bool {
    if !dominates_baseline(cand, baseline) {
        return false;
    }
    let (rc, rb) = (run_rank(cand), run_rank(best));
    rc < rb || (rc == rb && cand.offsets < best.offsets)
}

/// Run `machines` on a fresh `Core` with `offsets` and return its [`StaggerRun`].
pub fn run_staggered(
    timing: Timing,
    unfetch: UnFetch,
    machines: &[Machine],
    offsets: &[u64],
    limit: u64,
    cfg: &StaggerConfig,
) -> Result<StaggerRun, String> {
    let mut core = Core::new(timing, unfetch, machines.to_vec()).with_launch_offsets(offsets);
    if cfg.dual_issue {
        core = core.with_dual_issue();
    }
    let norm = core.launch_offsets();
    let tank = trace_core(&mut core, limit, cfg.include_hold)?;
    Ok(StaggerRun {
        offsets: norm,
        events: core.events,
        tank,
    })
}

/// Deterministic structured launch-offset candidates in whole barrel turns.
///
/// `Core::fetch_stage` visits threads in barrel ring order `1, 2, ..., N-1, 0`
/// (since `cycle` starts at 1), so candidates index threads by their barrel
/// ring position `ring_pos = (t + N - 1) % N`.
fn structured_candidates(n: usize, stride_cycles: u64, max_slot: u64) -> Vec<Vec<u64>> {
    let mut out = Vec::new();
    if n <= 1 || max_slot == 0 {
        return out;
    }
    let ring = |t: usize| ((t + n - 1) % n) as u64;
    // 1. Uniform ascending & descending linear strides along the barrel ring.
    for s in 1..=max_slot {
        out.push((0..n).map(|t| ring(t) * s * stride_cycles).collect());
        out.push(
            (0..n)
                .map(|t| ((n - 1) as u64 - ring(t)) * s * stride_cycles)
                .collect(),
        );
    }
    // 2. Compact cyclic modulo spreads along the barrel ring.
    for period in 2..=(max_slot + 1).min(n as u64) {
        out.push((0..n).map(|t| (ring(t) % period) * stride_cycles).collect());
        out.push(
            (0..n)
                .map(|t| (period - 1 - (ring(t) % period)) * stride_cycles)
                .collect(),
        );
    }
    // 3. Even/odd alternating strides along the barrel ring.
    for s in 1..=max_slot {
        out.push((0..n).map(|t| (ring(t) % 2) * s * stride_cycles).collect());
    }
    out
}

/// Normalize offsets by subtracting the minimum whole-turn delay across threads.
fn normalize_offsets(offsets: &mut [u64], stride_cycles: u64) {
    if let Some(&min_val) = offsets.iter().min() {
        let drop = (min_val / stride_cycles) * stride_cycles;
        if drop > 0 {
            for v in offsets.iter_mut() {
                *v -= drop;
            }
        }
    }
}

/// Search hazard-free barrel-thread launch staggers over `machines`, comparing
/// every candidate against the naive unstaggered baseline (`offsets = [0; N]`).
pub fn search_stagger(
    timing: Timing,
    unfetch: UnFetch,
    machines: &[Machine],
    limit: u64,
    cfg: &StaggerConfig,
) -> Result<StaggerReport, String> {
    let n = machines.len();
    let zeros = vec![0u64; n];
    let baseline = run_staggered(timing, unfetch, machines, &zeros, limit, cfg)?;
    let mut best = baseline.clone();
    let mut seen: BTreeSet<Vec<u64>> = BTreeSet::new();
    seen.insert(zeros);

    if n <= 1 || cfg.max_slot_offset == 0 {
        return Ok(StaggerReport {
            baseline,
            best,
            candidates_evaluated: 1,
        });
    }

    let stride_cycles = timing.threads as u64;
    for mut cand in structured_candidates(n, stride_cycles, cfg.max_slot_offset) {
        normalize_offsets(&mut cand, stride_cycles);
        if !seen.insert(cand.clone()) {
            continue;
        }
        let run = run_staggered(timing, unfetch, machines, &cand, limit, cfg)?;
        if is_better(&run, &best, &baseline) {
            best = run;
        }
    }

    // Two deterministic coordinate-refinement passes over all threads.
    for _ in 0..2 {
        let mut improved = false;
        for t in 0..n {
            let anchor = best.offsets.clone();
            for slot in 0..=cfg.max_slot_offset {
                let mut cand = anchor.clone();
                cand[t] = slot * stride_cycles;
                normalize_offsets(&mut cand, stride_cycles);
                if !seen.insert(cand.clone()) {
                    continue;
                }
                let run = run_staggered(timing, unfetch, machines, &cand, limit, cfg)?;
                if is_better(&run, &best, &baseline) {
                    best = run;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }

    Ok(StaggerReport {
        baseline,
        best,
        candidates_evaluated: seen.len(),
    })
}

/// Compare naive unscheduled + unstaggered execution against Pass 3 scheduled
/// programs with the best hazard-free barrel launch stagger.
pub fn compare_pass3(
    timing: Timing,
    unfetch: UnFetch,
    naive_machines: &[Machine],
    scheduled_machines: &[Machine],
    limit: u64,
    cfg: &StaggerConfig,
) -> Result<Pass3Comparison, String> {
    let zeros = vec![0u64; naive_machines.len()];
    let naive = run_staggered(timing, unfetch, naive_machines, &zeros, limit, cfg)?;
    let stagger = search_stagger(timing, unfetch, scheduled_machines, limit, cfg)?;
    Ok(Pass3Comparison {
        naive,
        scheduled: stagger.best,
        candidates_evaluated: stagger.candidates_evaluated,
    })
}
