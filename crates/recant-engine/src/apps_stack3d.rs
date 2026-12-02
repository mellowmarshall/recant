//! App B, the 3D-stack thermal ledger (#43): every report kernel
//! ([`crate::cases::all`]) stacked tier on tier, one copy of its array a
//! tier, through `recant-sim`'s 3D power-clock delivery
//! ([`recant_sim::stack_3d::analyze_3d_stack`]) with `recant-energy`'s
//! scenario inputs (`recant_energy::scenario`, #40):
//!
//! - a tier's power-clock load is the kernel's peak tank load
//!   ([`crate::tank_trace`], the mode's trace, rather than the fixed
//!   `recant_energy::scenario::STACK_TIER_LOAD_F`) [SIM on I];
//! - the stack's derated recovery η (`eta_3d`, from the set's middle η)
//!   re-prices the ledger ([`crate::ledger::Ledger::of`]) at every tier
//!   count, so the delivery loss of a taller stack is in its energy;
//! - a stack is sustainable while its `W/cm²` (tiers × per tier) is at
//!   most [`STACK_THERMAL_LIMIT_W_PER_CM2`] [I], its tier skew within the
//!   phase margin and its η above 0, up to `MAX_STACK_TIERS`.
//!
//! Baseline A stacks at its measured `W/cm²` per tier under the same
//! limit (no power clock). A kernel without a Baseline A row (the lone
//! quarter round) has `baseline: None`. The INT8 GEMM tile is Baseline
//! A's `qgemm` (#26) and also stacks against Baseline B's SIMD `qgemm`
//! ([`crate::baseline::rows_b_for`]) on Baseline B's own core, a
//! sensitivity. Every row carries its set's label.

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_energy::scenario::{
    STACK_HYBRID_BONDS, STACK_INTER_TIER_CAP_F, STACK_PHASE_MARGIN_DEG, STACK_PKG_CAP_F,
    STACK_PKG_H, STACK_PKG_OHM, STACK_Q_TANK, STACK_TSV_ARRAY, baseline_a_core_area_cm2,
};
use recant_sim::delivery::Segment;
use recant_sim::stack_3d::{MAX_STACK_TIERS, Stack3dInputs, analyze_3d_stack};

use crate::apps_orbital::{APP_ASSUMPTIONS, array_area_cm2, mid_eta, run_of, run_seconds};
use crate::baseline::{self, BASELINE_B_IMAGE, Baseline};
use crate::cases::Case;
use crate::counters::Counters;
use crate::ledger::{Ledger, Mode, Shape, null_stop_decision};
use crate::prices::Prices;
use crate::tank_trace;

/// The stack's heat-removal ceiling, W/cm² of footprint [I] (a cold
/// plate on one face of the stack).
pub const STACK_THERMAL_LIMIT_W_PER_CM2: f64 = 100.0;

/// The vertical power-clock interconnects: name and hop segment.
pub const INTERCONNECTS: [(&str, Segment); 2] = [
    ("hybrid bonds", STACK_HYBRID_BONDS),
    ("TSV array", STACK_TSV_ARRAY),
];

/// What stops a stack growing one more tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// Its `W/cm²` passes [`STACK_THERMAL_LIMIT_W_PER_CM2`].
    Thermal,
    /// Tier-to-tier skew passes the phase margin.
    Skew,
    /// The delivery model has no in-phase mode, or η reaches 0.
    Delivery,
    /// `MAX_STACK_TIERS`.
    Cap,
}

impl Limit {
    /// Its name in the table.
    pub fn name(self) -> &'static str {
        match self {
            Limit::Thermal => "thermal",
            Limit::Skew => "skew",
            Limit::Delivery => "delivery",
            Limit::Cap => "tier cap",
        }
    }
}

/// The Baseline A side of one stack row.
#[derive(Clone, Debug, PartialEq)]
pub struct StackBaseline {
    /// The Baseline A workload.
    pub workload: &'static str,
    /// Its `W/cm²` per tier.
    pub w_per_cm2_per_tier: f64,
    /// Its sustainable tiers.
    pub max_tiers: u32,
    /// Its stacked runs per second per cm² of footprint.
    pub runs_per_s_per_cm2: f64,
    /// The array's stacked throughput over Baseline A's, low..high
    /// energy end (infinite where Baseline A sustains no tier).
    pub throughput_ratio: Pair,
}

/// One kernel at one pick, mode and interconnect.
#[derive(Clone, Debug, PartialEq)]
pub struct StackRow {
    /// Kernel name.
    pub kernel: &'static str,
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The interconnect.
    pub interconnect: &'static str,
    /// The single-tier η (the set's middle point).
    pub eta: f64,
    /// A tier's power-clock load at the high energy endpoint, F (in [`Mode::Gated`],
    /// each endpoint fixes its `NullZero` hold/stop policy at its single-tier η).
    pub tier_load_f: f64,
    /// One tier's `W/cm²`, low..high energy end.
    pub w_per_cm2_per_tier: Pair,
    /// Sustainable tiers, low..high energy end.
    pub max_tiers: (u32, u32),
    /// What stops the high energy end.
    pub limit: Limit,
    /// `eta_3d` at the high end's tallest stack (the single-tier η when
    /// none is sustainable).
    pub eta_3d: f64,
    /// Stacked runs per second per cm² of footprint, low..high end.
    pub runs_per_s_per_cm2: Pair,
    /// Baseline A; `None` where no Baseline A workload does this work.
    pub baseline: Option<StackBaseline>,
    /// Baseline B ([`BASELINE_B_IMAGE`]) on its own core, on the kernel's
    /// first row only; empty where it has no row.
    pub baseline_b: Vec<StackBaseline>,
}

struct Kernel<'a> {
    k: &'a Counters,
    sh: Shape,
    area: f64,
    seconds: f64,
}

/// The tallest sustainable stack for one energy endpoint (`0` low, `1` high),
/// what stops it, its `eta_3d`, and its consistent tier load.
fn grow_end(
    kn: &Kernel<'_>,
    p: &Prices,
    mode: Mode,
    loads: (f64, f64),
    hop: Segment,
    end_idx: usize,
) -> (u32, Limit, f64, f64) {
    let eta = mid_eta(p);
    let cycles = (kn.k.cycles + kn.k.backward_cycles) as f64;
    let stop_null = mode == Mode::Gated && null_stop_decision(cycles, p, eta).0[end_idx];
    let load = if stop_null { loads.1 } else { loads.0 };
    let r_end = if end_idx == 0 { p.r.0 } else { p.r.1 };
    let pkg = [Segment {
        ohm: STACK_PKG_OHM,
        henry: STACK_PKG_H,
        parallel: 1,
    }];
    let mut best = 0u32;
    let mut limit = None;
    let mut eta_top = eta;
    for n in 1..=MAX_STACK_TIERS {
        let Ok(s) = analyze_3d_stack(&Stack3dInputs {
            tiers: n,
            frequency_hz: p.hz,
            q_tank: STACK_Q_TANK,
            base_eta: eta,
            tier_load_f: load,
            inter_tier_cap_f: STACK_INTER_TIER_CAP_F,
            package_cap_f: STACK_PKG_CAP_F,
            package_path: &pkg,
            vertical_hop: hop,
            phase_margin_deg: STACK_PHASE_MARGIN_DEG,
        }) else {
            limit = Some(Limit::Delivery);
            break;
        };
        let Ok(eta_3d) = s.eta_3d_for_ct_per_delivered(eta, r_end) else {
            limit = Some(Limit::Delivery);
            break;
        };
        if eta_3d <= 0.0 {
            limit = Some(Limit::Delivery);
            break;
        }
        if !s.skew_within_margin {
            limit = Some(Limit::Skew);
            break;
        }
        let e = Ledger::of_with_null_stop(kn.k, &kn.sh, p, eta_3d, mode, [stop_null, stop_null])
            .total();
        let j = if end_idx == 0 { e.0 } else { e.1 };
        if f64::from(n) * j / kn.seconds / kn.area <= STACK_THERMAL_LIMIT_W_PER_CM2 {
            best = n;
            eta_top = eta_3d;
        } else {
            limit = Some(Limit::Thermal);
            break;
        }
    }
    (best, limit.unwrap_or(Limit::Cap), eta_top, load)
}

/// The tallest sustainable stack per end, what stops the high end, its
/// `eta_3d`, and its consistent tier load.
fn grow(
    kn: &Kernel<'_>,
    p: &Prices,
    mode: Mode,
    loads: (f64, f64),
    hop: Segment,
) -> ((u32, u32), Limit, f64, f64) {
    let (lo, _, _, _) = grow_end(kn, p, mode, loads, hop, 0);
    let (hi, limit, eta_top, load_top) = grow_end(kn, p, mode, loads, hop, 1);
    ((lo, hi), limit, eta_top, load_top)
}

fn versus(b: &Baseline, area: f64, ours: Pair) -> Result<StackBaseline, String> {
    let w = b.energy / b.seconds() / area;
    let n = (STACK_THERMAL_LIMIT_W_PER_CM2 / w)
        .floor()
        .min(f64::from(MAX_STACK_TIERS)) as u32;
    let runs = f64::from(n) / b.seconds() / area;
    Ok(StackBaseline {
        workload: b.workload,
        w_per_cm2_per_tier: w,
        max_tiers: n,
        runs_per_s_per_cm2: runs,
        throughput_ratio: (ours.0 / runs, ours.1 / runs),
    })
}

/// App B's rows: every pick of `prices`, every interconnect, both modes,
/// every kernel of `cases`, one row per Baseline A row (one with
/// `baseline: None` where the kernel has none).
pub fn rows(cases: &[Case], prices: &[Prices]) -> Result<Vec<StackRow>, String> {
    let mut out = Vec::new();
    let (a_area, b_area) = (
        baseline_a_core_area_cm2()?,
        baseline::baseline_b_core_area_cm2()?,
    );
    for p in prices {
        for (ic, hop) in INTERCONNECTS {
            for mode in Mode::ALL {
                for c in cases {
                    let (k, sh) = run_of(c);
                    let kn = Kernel {
                        k,
                        area: array_area_cm2(sh.pes)?,
                        seconds: run_seconds(k, p),
                        sh,
                    };
                    let cfg = c.run.engine.array().config();
                    let loads = (
                        tank_trace::rows_with_null_stopped(cfg, mode, false)?.peak_f(),
                        tank_trace::rows_with_null_stopped(cfg, mode, true)?.peak_f(),
                    );
                    let (max_tiers, limit, eta_3d, load) = grow(&kn, p, mode, loads, hop);
                    let eta = mid_eta(p);
                    let e = Ledger::of(k, &kn.sh, p, eta, mode).total();
                    let rate = 1.0 / kn.seconds / kn.area;
                    let runs = (f64::from(max_tiers.0) * rate, f64::from(max_tiers.1) * rate);
                    let mut b_side = baseline::rows_b_for(c.name)?
                        .iter()
                        .map(|b| versus(b, b_area, runs))
                        .collect::<Result<Vec<_>, String>>()?;
                    let mut row = |baseline| StackRow {
                        kernel: c.name,
                        set: p.name.clone(),
                        label: p.label(),
                        mode,
                        interconnect: ic,
                        eta,
                        tier_load_f: load,
                        w_per_cm2_per_tier: (
                            e.0 / kn.seconds / kn.area,
                            e.1 / kn.seconds / kn.area,
                        ),
                        max_tiers,
                        limit,
                        eta_3d,
                        runs_per_s_per_cm2: runs,
                        baseline,
                        baseline_b: std::mem::take(&mut b_side),
                    };
                    let bs = baseline::rows_for(c.name)?;
                    if bs.is_empty() {
                        out.push(row(None));
                    }
                    for b in &bs {
                        out.push(row(Some(versus(b, a_area, runs)?)));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn ratio(x: f64) -> String {
    match x.is_finite() {
        true => format!("{x:.3}"),
        false => "∞".into(),
    }
}

/// App B's markdown section: one table per set and interconnect, rows in
/// [`rows`]'s order.
pub fn markdown(rows: &[StackRow]) -> String {
    let mut s = format!(
        "## App B: 3D-stack thermal ledger (#43)\n\nOne copy of the kernel's array per tier; thermal limit {STACK_THERMAL_LIMIT_W_PER_CM2} W/cm² of footprint [I]; up to {MAX_STACK_TIERS} tiers. In Gated mode, each endpoint fixes its `NullZero` hold/stop policy at its single-tier η and the table displays the high endpoint's tier load. Throughput ratio = the array's stacked runs/(s·cm²) over Baseline A's. `none` where no Baseline A workload does the work.\n"
    );
    let mut head = (String::new(), "");
    for r in rows {
        if (r.set.as_str(), r.interconnect) != (head.0.as_str(), head.1) {
            head = (r.set.clone(), r.interconnect);
            let _ = writeln!(
                s,
                "\n### {} ({}), {}, η = {}\n\n| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|",
                r.set, r.label, r.interconnect, r.eta
            );
        }
        let b = match &r.baseline {
            None => "none | – | – | – | –".to_string(),
            Some(b) => format!(
                "`{}` | {:.3} | {} | {:.4e} | {}..{}",
                b.workload,
                b.w_per_cm2_per_tier,
                b.max_tiers,
                b.runs_per_s_per_cm2,
                ratio(b.throughput_ratio.1),
                ratio(b.throughput_ratio.0)
            ),
        };
        let _ = writeln!(
            s,
            "| {} | {} | {:.3} | {:.4}..{:.4} | {}..{} | {} | {:.4} | {:.4e}..{:.4e} | {b} |",
            r.kernel,
            r.mode.name(),
            r.tier_load_f * 1e12,
            r.w_per_cm2_per_tier.0,
            r.w_per_cm2_per_tier.1,
            r.max_tiers.1,
            r.max_tiers.0,
            r.limit.name(),
            r.eta_3d,
            r.runs_per_s_per_cm2.1,
            r.runs_per_s_per_cm2.0
        );
    }
    markdown_b(&mut s, rows);
    let _ = writeln!(s, "\nAssumptions [I]:\n");
    for (a, t) in [APP_ASSUMPTIONS[0], APP_ASSUMPTIONS[2]] {
        let _ = writeln!(s, "- `assume {a}`: {t}");
    }
    s
}

/// The Baseline B sensitivity table: every row with a Baseline B side.
fn markdown_b(s: &mut String, rows: &[StackRow]) {
    let _ = writeln!(
        s,
        "\n### Baseline B sensitivity (CV32E40P `{BASELINE_B_IMAGE}`, #49)\n\nBaseline B (`baseline_b.tsv`: the gated CV32E40P with the CORE-V SIMD kernels, 500 MHz, ASAP7 RVT TT) on the same work, stacked under the same limit on its own core (its cell area over its utilization). A sensitivity, not the reference: throughput ratio = the array's stacked runs/(s·cm²) over Baseline B's.\n\n| Set | Label | Interconnect | Kernel | Mode | W/cm² per tier | Max tiers | Baseline B | Baseline B W/cm² per tier | Baseline B tiers | Baseline B runs/(s·cm²) | Throughput ratio vs B |\n|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for r in rows {
        for b in &r.baseline_b {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {:.4}..{:.4} | {}..{} | `{}` | {:.3} | {} | {:.4e} | {}..{} |",
                r.set,
                r.label,
                r.interconnect,
                r.kernel,
                r.mode.name(),
                r.w_per_cm2_per_tier.0,
                r.w_per_cm2_per_tier.1,
                r.max_tiers.1,
                r.max_tiers.0,
                b.workload,
                b.w_per_cm2_per_tier,
                b.max_tiers,
                b.runs_per_s_per_cm2,
                ratio(b.throughput_ratio.1),
                ratio(b.throughput_ratio.0)
            );
        }
    }
}
