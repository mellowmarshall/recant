//! Per-cycle 8-phase resonant tank-load analyzer for the 5-thread barrel
//! pipeline (issues #879, #36, #27), mirroring `recant-engine/src/tank_trace.rs`.
//!
//! **Calibration status (`UNCALIBRATED` / `[I]`).** Every stage-equivalent count
//! and capacitance figure reported here is `UNCALIBRATED` (`[I]` model
//! assumptions over the #18 bank's carrying stage): no criterion of the
//! simulation gate `#23` covers them, so they stay `UNCALIBRATED` at every
//! pick, the gate-closed 10 MHz pick included.
//!
//! **Single-source reuse (Playbook §4).** Rail stage capacitance (`stage.c`),
//! ballast enable gate capacitance (`stage.c_gate`), and per-cycle binary
//! ballast planning come directly from
//! [`recant_spice::bank_trace::Stage::of_data`] and
//! [`recant_spice::bank_lock_ballast::Ballast::plan`]; 2LAL stage counts
//! ([`ADDER_SE`], [`MUL_SE`]), phase count ([`PHASES`]), and the TSV column
//! header ([`tank_trace_header`]) come directly from
//! [`recant_spice::tank_schema`]; architectural word width ([`WORD_BITS`])
//! comes directly from [`recant_energy::WORD_BITS`]; operand read stages come
//! from [`crate::front::READ_SE`].

use std::fmt::Write;

use recant_energy::{UNCALIBRATED, WORD_BITS};
use recant_spice::bank::PICKS;
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::bank_trace::Stage;
use recant_spice::tank_schema::{ADDER_SE, MUL_SE, PHASES, tank_trace_header};

use crate::events::Bits;
use crate::front::READ_SE;
use crate::invariants::Violation;
use crate::pipeline::{Core, CycleSnap};
use crate::tank_stream::TankSummary;
use crate::timing::{EX_LEVELS, TICKS};
use crate::uop::Class;

mod recovery;
pub(crate) use recovery::reference_prices;
pub use recovery::{Recovery, TankBalance};

/// Calibration tag attached to every [`TankTrace`] (its `[I]` stage model).
pub const CALIBRATION: &str = UNCALIBRATED;

/// Active 2LAL stage-equivalents of one 5-ramp MEM access `[I]`.
pub const MEM_ACCESS_SE: u64 = 5 * WORD_BITS * 2;

/// `[I]` `(total_se, level_ticks)` of one EX datapath pass by [`Class`].
///
/// `Class::Add` reads its level count directly from [`crate::timing::EX_LEVELS`]
/// (`9` ticks) and its stage count from [`ADDER_SE`]; `Mul` uses [`MUL_SE`]
/// from [`recant_spice::tank_schema`], and `Shift`, `Logic` (`2 * WORD_BITS`),
/// and `Move` (`WORD_BITS`) use [`WORD_BITS`] from [`recant_energy`] (shared
/// with `recant-engine/src/stages.rs`).
/// `Class::Mul` uses `2 * TICKS` (`16` ticks) as an `[I]` model assumption
/// spanning the core's 2-cycle `EX` window (`Timing::at`'s `ex == 2`), rather
/// than `recant-engine`'s standalone 24-tick PE multiplier latency.
pub const fn class_profile(class: Class) -> (u64, u32) {
    match class {
        Class::Mul => (MUL_SE, 2 * TICKS),
        Class::Add => (ADDER_SE, EX_LEVELS as u32),
        Class::Shift => (5 * 2 * WORD_BITS, 5),
        Class::Logic => (2 * WORD_BITS, 2),
        Class::Move => (WORD_BITS, 1),
        Class::Control => (0, 0),
    }
}

/// One simulated clock cycle in a [`TankTrace`].
#[derive(Clone, Debug, PartialEq)]
pub struct TankRow {
    /// 1-based cycle number.
    pub cycle: u64,
    /// Active operation stages (SE) on each of the 8 clock phases `[I]`.
    pub op_stages: [f64; PHASES],
    /// Held-bit ring stages present on every phase.
    pub hold_stages: u64,
    /// Peak active (dynamic, hold-excluded) capacitance across the 8 phases, F.
    pub active_f: f64,
    /// Peak total (active + hold) data capacitance across the 8 phases, F.
    pub data_f: f64,
    /// Required dummy ballast capacitance for this cycle from [`Ballast::plan`], F.
    pub ballast_f: f64,
    /// Ballast enable-gate switching energy for this cycle from [`Ballast::plan`], J.
    pub enable_j: f64,
}

/// Per-cycle 8-phase resonant tank trace of a `Core` run (`UNCALIBRATED` / `[I]`).
#[derive(Clone, Debug, PartialEq)]
pub struct TankTrace {
    /// Calibration label (`UNCALIBRATED`: the `[I]` stage model).
    pub label: &'static str,
    /// Per-cycle rows.
    pub rows: Vec<TankRow>,
    /// Carrying 2LAL stage parameters from [`Stage::of_data`].
    pub stage: Stage,
    /// Binary-weighted ballast groups needed for the dynamic capacitance range.
    pub bits: u32,
    /// Enable swing, volts (`PICKS[0].vdd`, 10 MHz pick).
    pub vdd: f64,
}

impl TankTrace {
    /// Highest total (hold + active) per-cycle data load, F.
    pub fn peak_f(&self) -> f64 {
        self.rows.iter().map(|r| r.data_f).fold(0.0, f64::max)
    }

    /// Mean total per-cycle data load, F.
    pub fn mean_f(&self) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        self.rows.iter().map(|r| r.data_f).sum::<f64>() / self.rows.len() as f64
    }

    /// Peak active (dynamic, hold-excluded) per-cycle load, F.
    pub fn active_peak_f(&self) -> f64 {
        self.rows.iter().map(|r| r.active_f).fold(0.0, f64::max)
    }

    /// Mean active (dynamic, hold-excluded) per-cycle load, F.
    pub fn active_mean_f(&self) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        self.rows.iter().map(|r| r.active_f).sum::<f64>() / self.rows.len() as f64
    }

    /// Peak-to-mean ratio of total per-cycle data capacitance (`>= 1.0`).
    pub fn peak_to_mean(&self) -> f64 {
        let m = self.mean_f();
        if m == 0.0 { 1.0 } else { self.peak_f() / m }
    }

    /// Peak-to-mean ratio of active (dynamic) per-cycle capacitance (`>= 1.0`).
    pub fn active_peak_to_mean(&self) -> f64 {
        let m = self.active_mean_f();
        if m == 0.0 {
            1.0
        } else {
            self.active_peak_f() / m
        }
    }

    /// Peak total load quantized in integer carrying stages (`peak_f / stage.c`).
    pub fn peak_stages(&self) -> u64 {
        (self.peak_f() / self.stage.c).round() as u64
    }

    /// Peak active (dynamic) load quantized in integer carrying stages.
    pub fn active_peak_stages(&self) -> u64 {
        (self.active_peak_f() / self.stage.c).round() as u64
    }

    /// Total dummy ballast capacitance-cycles required over the run, F·cycles.
    pub fn total_ballast_f(&self) -> f64 {
        self.rows.iter().map(|r| r.ballast_f).sum()
    }

    /// Mean dummy ballast capacitance per cycle, F.
    pub fn mean_ballast_f(&self) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        self.total_ballast_f() / self.rows.len() as f64
    }

    /// Total ballast enable-gate switching energy over the run, J.
    pub fn enable_j(&self) -> f64 {
        self.rows.iter().map(|r| r.enable_j).sum()
    }

    /// The run's summary, the figures [`crate::tank_stream::TankStream`]
    /// gives without the rows.
    pub fn summary(&self) -> TankSummary {
        TankSummary {
            label: self.label,
            cycles: self.rows.len() as u64,
            peak_f: self.peak_f(),
            mean_f: self.mean_f(),
            active_peak_f: self.active_peak_f(),
            bits: self.bits,
            enable_j: self.enable_j(),
        }
    }

    /// Render the trace as TSV ([`tank_trace_header`], then one row per cycle).
    pub fn tsv(&self) -> String {
        let mut s = tank_trace_header() + "\n";
        for r in &self.rows {
            let p: Vec<String> = r.op_stages.iter().map(|x| format!("{x}")).collect();
            let _ = writeln!(
                s,
                "{}\t{}\t{}\t{:e}\t{:e}\t{:e}",
                r.cycle,
                p.join("\t"),
                r.hold_stages,
                r.data_f,
                r.ballast_f,
                r.enable_j
            );
        }
        s
    }
}

/// Add the active stages of one EX instruction in sub-cycle `subcycle` to the
/// 8-phase vector `phases`.
fn add_ex_subcycle(phases: &mut [f64; PHASES], subcycle: usize, class: Class) {
    let (se, lat) = class_profile(class);
    if se == 0 || lat == 0 {
        return;
    }
    let per_tick = se as f64 / f64::from(lat);
    let tick_lo = subcycle * PHASES;
    let tick_hi = tick_lo + PHASES;
    let end = (lat as usize).min(tick_hi);
    for t in tick_lo..end {
        phases[t - tick_lo] += per_tick;
    }
}

/// Map one cycle's active pipeline snapshot [`CycleSnap`] into its 8-phase
/// active operation stages `[I]`.
#[doc = "Operand reads pulse at phase 4, after ID predecode, row enable and thread select [I]."]
pub fn cycle_op_stages(snap: &CycleSnap) -> [f64; PHASES] {
    let mut phases = [0.0f64; PHASES];
    for (k, lanes) in snap.ex_ops.iter().enumerate() {
        for class in lanes.iter().flatten() {
            add_ex_subcycle(&mut phases, k, *class);
        }
    }
    if snap.mem_ticks > 0 {
        let ticks = usize::from(snap.mem_ticks).min(PHASES);
        let per_tick = MEM_ACCESS_SE as f64 / ticks as f64;
        for slot in phases.iter_mut().take(ticks) {
            *slot += per_tick;
        }
    }
    if snap.id_reads > 0 {
        phases[PHASES / 2] += f64::from(snap.id_reads) * READ_SE as f64;
    }
    if snap.wb_uncomputes > 0 {
        phases[PHASES - 1] += f64::from(snap.wb_uncomputes) * READ_SE as f64;
    }
    phases
}

pub(crate) fn whole_stages(x: f64) -> f64 {
    (x - 1e-9).ceil().max(0.0)
}

/// One cycle's peak active and peak total data loads, F, over the 8
/// phases of its operation stages `op`, with `hold_stages` held-bit ring
/// stages on every phase, each rounded up to whole stages of capacitance
/// `c`.
pub fn cycle_loads(op: &[f64; PHASES], hold_stages: u64, c: f64) -> (f64, f64) {
    let active = op.iter().map(|&x| whole_stages(x)).fold(0.0, f64::max) * c;
    let data = op
        .iter()
        .map(|&x| whole_stages(x + hold_stages as f64))
        .fold(0.0, f64::max)
        * c;
    (active, data)
}

pub(crate) fn stage_data() -> Result<Stage, String> {
    static STAGE: recant_meter::Once<Result<Stage, String>> = recant_meter::Once::new();
    STAGE.get_or_init(Stage::of_data).clone()
}

/// Build an 8-phase [`TankTrace`] from recorded [`CycleSnap`]s and a per-phase
/// held-bit ring floor `hold_stages`, reusing [`Stage::of_data`] and
/// [`Ballast::plan`].
pub fn analyze_snaps(snaps: &[CycleSnap], hold_stages: u64) -> Result<TankTrace, String> {
    let stage = stage_data()?;
    let vdd = PICKS[0].vdd;

    let mut ops = Vec::with_capacity(snaps.len());
    let mut active_caps = Vec::with_capacity(snaps.len());
    let mut data_caps = Vec::with_capacity(snaps.len());

    for snap in snaps {
        let op = cycle_op_stages(snap);
        let (active_max, data_max) = cycle_loads(&op, hold_stages, stage.c);
        ops.push(op);
        active_caps.push(active_max);
        data_caps.push(data_max);
    }

    let plan = Ballast::plan(Some(BALLAST), &data_caps, &stage, vdd);
    let rows = snaps
        .iter()
        .zip(ops)
        .zip(active_caps)
        .zip(plan.loads)
        .zip(plan.enable)
        .map(
            |((((snap, op_stages), active_f), (data_f, ballast_f)), enable_j)| TankRow {
                cycle: snap.cycle,
                op_stages,
                hold_stages,
                active_f,
                data_f,
                ballast_f,
                enable_j,
            },
        )
        .collect();

    Ok(TankTrace {
        label: CALIBRATION,
        rows,
        stage,
        bits: plan.bits,
        vdd,
    })
}

/// Run `core` for up to `limit` instructions per thread while recording every
/// cycle and returning its 8-phase [`TankTrace`] (with held bits from
/// [`Bits::of`], adding the second lane when `core.dual_issue()` is enabled).
pub fn trace_core(core: &mut Core, limit: u64, include_hold: bool) -> Result<TankTrace, String> {
    let mut snaps = Vec::new();
    core.run_observed(limit, |_, _| {}, |s| snaps.push(s.clone()))
        .map_err(|v: Violation| v.to_string())?;
    let hold_stages = if include_hold { core_hold(core) } else { 0 };
    analyze_snaps(&snaps, hold_stages)
}

fn core_hold(core: &Core) -> u64 {
    core_bits(core).core()
}

pub(crate) fn core_bits(core: &Core) -> Bits {
    let nregs = core
        .threads
        .iter()
        .map(|t| t.m.regs.len())
        .max()
        .unwrap_or(32);
    let words = core
        .threads
        .iter()
        .map(|t| t.m.prog.len())
        .max()
        .unwrap_or(0);
    let touched: Vec<_> = core.threads.iter().map(|t| t.touched).collect();
    let mut bits = Bits::of(&core.timing, nregs, &touched, words);
    if core.dual_issue() {
        bits = bits.with_second_lane(&core.timing, nregs);
    }
    bits
}
