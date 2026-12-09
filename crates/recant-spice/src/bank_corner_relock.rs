//! Issue #1537 (Refs #586) Part 3A/3B: Live BSIM-CMG `tgate` corner stage
//! `τ(cond) = R_on_max(cond) * C_stage` extraction and deterministic
//! envelope-model sweeps (`150` runs/corner = `600` runs/pick) under both
//! corner-matched `τ` and TT-controller-vs-corner-plant mismatch.
//!
//! Live `ngspice 45.2` `6,144`-cycle validation lives in
//! [`crate::bank_corner_relock_run`].
//!
//! **Modeling scope:** `C_stage` is fixed at `Stage::of_data().c` (`1.036296 fF`,
//! LVT TT data) across all corners, ignoring smaller corner/temperature
//! capacitance variation relative to the `3.2×–7.4×` `R_on_max` swing.
//! `bank_relock_model` simulates the passive 1-rail BVD resonator bank loaded
//! by a linear series `R–C` rail of time constant `τ(cond)` (no active 8-phase
//! transistor block or even traps). Every sweep is judged honestly against both
//! frozen `TT` margins (`SRAM_070` / `SRAM_060`) and Part 1's corner-derived
//! margins at `PRIMARY_JOINT_SHARE = 0.15`.

use std::f64::consts::PI;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::asap7::{self, Flavor};
use crate::bank::{C_REF, Cx, Design, ORDER};
use crate::bank_anchor::{PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_g::BOUNDING_CORNERS;
use crate::bank_cosim_run::design;
use crate::bank_cosim_wire as wire;
use crate::bank_margins::{Device, Set};
use crate::bank_relock::{Law, READING_ERROR, tail};
use crate::bank_relock_model as model;
use crate::bank_settle::{Schedule, Stepper, guarded_for};
use crate::bank_slow::{Acc, SLOW, STROBES, Slow, State, strobe};
use crate::bank_slow_run::{CASES, Case, Cycle};
use crate::bank_trace::Stage;
use crate::bank_trap_corners as tco;
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::tgate::{self, Sweep};
use crate::tgate_sweep;
use crate::vdd_flavor::{self as vf, Cond};

/// Turned slow loop settings from `#398` / `#524` (`M = 32`, `step = 0.05`, `p = 1.5`).
pub const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

/// Disjoint model seed sets from `#524` (`5 × 5 × 6 = 150` runs per corner).
pub const MODEL_SETS: [&str; 5] = [
    "model426",
    "model453",
    "holdout3",
    "holdout465",
    "holdout474",
];

/// Unseen verification seeds from `#524` (`seeds 15..17`).
pub const UNSEEN_SEEDS: [usize; 3] = [15, 16, 17];

/// Relock + hold horizon (`6,144` cycles = `192` updates at `M = 32`).
pub const RELOCK_CYCLES: usize = 6144;

/// Tail window judged for joint hold (`1,024` cycles).
pub const TAIL_CYCLES: usize = 1024;

/// Controller vs physical plant `τ` configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtrlMode {
    /// Resonator bank and controller law trimmed for the corner's own `τ(cond)`.
    CornerMatched,
    /// Resonator bank and controller law frozen at `TT` (`tau_tt`), driving a
    /// corner silicon load at `τ(cond)`.
    TtMismatch,
}

impl CtrlMode {
    /// Short display tag.
    pub const fn tag(self) -> &'static str {
        match self {
            CtrlMode::CornerMatched => "matched",
            CtrlMode::TtMismatch => "tt-mismatch",
        }
    }
}

/// Live BSIM-CMG `tgate` stage time constant measurement for one `(pick, cond)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerTau {
    /// Pick index (`0`: `10 MHz 0.70 V`, `1`: `1 MHz 0.60 V`).
    pub pick: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Minimum 1-TG on-resistance over `V_in ∈ [0, Vdd]`, Ω.
    pub r_on_min_ohm: f64,
    /// Mid-swing (`V_in = Vdd/2`) 1-TG on-resistance, Ω.
    pub r_on_mid_ohm: f64,
    /// Worst-point (maximum) 1-TG on-resistance over `V_in ∈ [0, Vdd]`, Ω.
    pub r_on_max_ohm: f64,
    /// Signal voltage where `r_on_max_ohm` occurs, V.
    pub v_in_worst_v: f64,
    /// Carrying 2LAL stage capacitance `Stage::of_data().c`, F.
    pub c_stage_f: f64,
    /// Corner stage time constant `R_on_max(cond) * C_stage`, s.
    pub tau_s: f64,
}

/// Turned feed-forward law at reading error `err` (`±READING_ERROR`).
pub const fn turned_law(err: f64) -> Law {
    Law {
        scaled: true,
        ff: Some(err),
        turn: true,
        env: true,
    }
}

/// All 5 disturbance `(Case, reading_err)` scenarios used in `#524` model sweeps.
pub fn model_cases() -> [(Case, f64); 5] {
    [
        (CASES[2], READING_ERROR),
        (CASES[2], -READING_ERROR),
        (CASES[1], READING_ERROR),
        (CASES[1], -READING_ERROR),
        (CASES[0], READING_ERROR),
    ]
}

/// The 3 bounding disturbance cases validated in live `ngspice 45.2`:
/// `trim +0.06%`, `−286 ppm +25%`, and `−286 ppm −25%`.
pub fn bounding_cases() -> [(Case, f64); 3] {
    [
        (CASES[0], READING_ERROR),
        (CASES[2], READING_ERROR),
        (CASES[2], -READING_ERROR),
    ]
}

/// Deterministic FNV-1a model seed matching `tests/spice/bank_relock_pick.rs`.
pub fn model_seed(set: &str, name: &str, k: usize) -> u64 {
    format!("{set} {name} {k}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

/// Deterministic FNV-1a live-SPICE unseen seed matching `tests/spice/bank_relock_pick.rs`.
pub fn unseen_seed(c: &Case, s: &Slow, law: &Law, k: usize) -> u64 {
    format!("{} {s:?} {law:?} seed {k}", c.name)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

/// Construct `#18`'s bank [`Design`] for `pick` trimmed at stage time constant `tau` (s).
pub fn design_for_tau(pick: usize, tau: f64) -> Design {
    let base = Stage::of_data().expect("stage data");
    design(pick, &Stage { tau, ..base })
}

/// Construct a corner [`Device`] from `pick` and a derived [`Set`] at `PRIMARY_JOINT_SHARE`.
pub fn corner_device(pick: usize, set: Set) -> Device {
    Device {
        flavor: Flavor::Sram,
        vdd: px::PICKS[pick].vdd,
        set,
        joint: PRIMARY_JOINT_SHARE,
        worst: 0.0,
        even: crate::bank_anchor::FROZEN_EVEN_BUDGET[pick],
    }
}

/// Portable cached live BSIM-CMG `tgate` corner `τ(cond)` extractor across all
/// 5 [`BOUNDING_CORNERS`] (`TT 25 °C` + 4 extreme corners) × 2 picks (`10` points).
pub fn measure_corner_taus(root: &Path) -> Result<[[CornerTau; 5]; 2], String> {
    let (cosim, tg_dir) = (root.join("bank-cosim"), root.join("bank-tgate"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&tg_dir).map_err(|e| format!("{}: {e}", tg_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let c_stage = Stage::of_data()?.c;
    let mut out: [[Option<CornerTau>; 5]; 2] = Default::default();

    for (ci, &cond) in BOUNDING_CORNERS.iter().enumerate() {
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
        for (pick, slot) in out.iter_mut().enumerate() {
            let vdd = px::PICKS[pick].vdd;
            let sw = Sweep::new(vdd, cond.temp);
            let dk = tgate::deck(b.tools(), &b.tg.tg, &sw);
            let spec = tco::portable_spec(b.tools(), &dk)?;
            let tag = format!("sram-{}-{:.0}c-{:.2}v", cond.corner, cond.temp, vdd);
            let cp = tg_dir.join(format!("{}.txt", wire::key("corner-tg", &tag, &spec)));
            let vals = if let Some(arr) = read_floats::<4>(&cp) {
                arr
            } else {
                let curve = b.tg.run(&sw)?;
                let sum = tgate_sweep::summary(&curve);
                let r_min = curve.chain[0]
                    .iter()
                    .copied()
                    .fold(0.0f64, f64::max)
                    .recip();
                let arr = [r_min, sum.r_mid, sum.worst[0].r, sum.worst[0].v_in];
                let s = arr.map(|x| format!("{x:e}")).join(" ") + "\n";
                std::fs::write(&cp, s).map_err(|e| format!("{}: {e}", cp.display()))?;
                arr
            };
            let ct = CornerTau {
                pick,
                cond,
                r_on_min_ohm: vals[0],
                r_on_mid_ohm: vals[1],
                r_on_max_ohm: vals[2],
                v_in_worst_v: vals[3],
                c_stage_f: c_stage,
                tau_s: vals[2] * c_stage,
            };
            slot[ci] = Some(ct);
        }
    }
    Ok(out.map(|row| row.map(|x| x.unwrap())))
}

fn read_floats<const N: usize>(p: &Path) -> Option<[f64; N]> {
    let s = std::fs::read_to_string(p).ok()?;
    let v: Vec<f64> = s
        .split_whitespace()
        .map(|w| w.parse::<f64>().ok())
        .collect::<Option<_>>()?;
    let arr = <[f64; N]>::try_from(v).ok()?;
    arr.iter().all(|x| x.is_finite()).then_some(arr)
}

/// Envelope-model simulation supporting distinct controller `(d_ctrl, tau_ctrl)`
/// and physical plant `(d_plant, tau_plant)`. Bit-identical to
/// [`crate::bank_relock_model::run`] when `d_ctrl == d_plant` and
/// `tau_ctrl == tau_plant`.
pub fn model_run_mismatched(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
) -> Vec<Cycle> {
    let m = model::modes(d_plant, tau_plant, c);
    let start = law.start(d_ctrl, tau_ctrl, c);
    let steps = law.steps(s, d_ctrl, tau_ctrl, c);
    let mut st = State::new(&start);
    let mut drive = start;
    let mut acc = Acc::default();
    let mut sched = Stepper::new(*hold);
    let plant = d_plant.shifted(c.drift_ppm);
    let mut i: Vec<Cx> = m
        .iter()
        .map(|x| {
            let r = plant.res.iter().find(|r| r.k == x.k).expect("tuned");
            d_plant.target(x.k) / r.z(plant.w(x.k))
        })
        .collect();
    let mean = model::target_mean(d_plant);
    let mut v0 = mean;
    let cn = d_plant.c0() + C_REF;
    let mut out = Vec::with_capacity(cycles);
    for n in 0..cycles {
        let mut v = vec![Cx::default(); ORDER + 1];
        for (q, x) in m.iter().enumerate() {
            let j = drive.j[q];
            let before = (j - i[q]) / x.y;
            i[q] = x.a * i[q] + x.b * j;
            let after = (j - i[q]) / x.y;
            v[x.k] = (before + after).scale(0.5);
        }
        let before = v0;
        v0 += drive.dc / (cn * d_plant.pick.f);
        v[0] = Cx::new(0.5 * (before + v0), 0.0);
        let at = |th: f64| -> f64 {
            v[0].re
                + d_plant
                    .bank
                    .harmonics()
                    .map(|k| (v[k] * Cx::polar(1.0, k as f64 * th)).re)
                    .sum::<f64>()
        };
        let band = (0..64)
            .map(|q| 2.0 * PI * q as f64 / 64.0)
            .map(|th| (at(th) - d_plant.target_at(th)).abs())
            .fold(0.0, f64::max)
            / d_plant.pick.vdd;
        let strobed: Vec<f64> = (0..STROBES).map(|j| at(strobe(n, j))).collect();
        for (j, x) in strobed.iter().enumerate() {
            let dec = s.decide(d_ctrl, seed, n, j, *x);
            s.count(d_ctrl, &mut acc, n, j, dec);
        }
        if (n + 1) % s.m == 0 {
            drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
            acc = Acc::default();
        }
        out.push(Cycle { v, band, strobed });
    }
    out
}

/// Aggregate judgment metrics over a batch of runs against one margin [`Device`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelockSummary {
    /// Total runs evaluated.
    pub total: usize,
    /// Runs keeping all `1,024` tail cycles inside `dev.joint` (`0.15`) + band/1st.
    pub hold_ok: usize,
    /// Runs locking full margins with `0` exits after first lock.
    pub relock_ok: usize,
    /// Longest contiguous exit streak out of `dev.joint` across all runs.
    pub longest_out: usize,
    /// Minimum tail cycles within `dev.joint` across all runs.
    pub min_within: usize,
    /// Largest peak continuous harmonic share over the tail across all runs.
    pub max_share: f64,
    /// Total tail cycles failing wave-band or 1st-harmonic margins across all runs.
    pub band_1st_fails: usize,
}

/// Evaluate `150` deterministic envelope-model runs (`5` sets × `5` cases × `6` seeds)
/// at `(d_ctrl, tau_ctrl)` driving `(d_plant, tau_plant)`, judged against BOTH
/// `tt_dev` and `corner_dev`.
pub fn sweep_corner_model(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    tt_dev: &Device,
    corner_dev: &Device,
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    let sched = guarded_for(d_ctrl);
    let jobs: Vec<(Case, f64, u64)> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            model_cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let next = AtomicUsize::new(0);
    type Row = (usize, usize, bool, f64, usize);
    let rows: Mutex<Vec<(Row, Row)>> = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(e);
                    let cy = model_run_mismatched(
                        (d_ctrl, tau_ctrl),
                        (d_plant, tau_plant),
                        &c,
                        (&LOOP, &l, &sched),
                        (RELOCK_CYCLES, sd),
                    );
                    let judge = |dev: &Device| {
                        let t = tail(d_plant, &cy, LOOP.m, dev);
                        let ss = share_stats(d_plant, &cy, dev, TAIL_CYCLES);
                        (
                            t.within,
                            t.longest,
                            t.lock.is_some_and(|x| x.1 == 0),
                            ss.max_share,
                            ss.band_1st_fails,
                        )
                    };
                    rows.lock()
                        .unwrap()
                        .push((judge(tt_dev), judge(corner_dev)));
                }
            }));
        }
    });
    let all = rows.into_inner().unwrap();
    let agg = |pick_fn: fn(&(Row, Row)) -> Row| -> RelockSummary {
        let mut s = RelockSummary {
            total: all.len(),
            hold_ok: 0,
            relock_ok: 0,
            longest_out: 0,
            min_within: TAIL_CYCLES,
            max_share: 0.0,
            band_1st_fails: 0,
        };
        for item in &all {
            let (within, longest, relock, max_s, b1) = pick_fn(item);
            s.hold_ok += usize::from(within == TAIL_CYCLES);
            s.relock_ok += usize::from(relock);
            s.longest_out = s.longest_out.max(longest);
            s.min_within = s.min_within.min(within);
            s.max_share = s.max_share.max(max_s);
            s.band_1st_fails += b1;
        }
        s
    };
    (agg(|x| x.0), agg(|x| x.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matched_model_run_is_bit_identical_to_bank_relock_model() {
        let tau = 1.5e-11;
        let d = design_for_tau(0, tau);
        let l = turned_law(READING_ERROR);
        let sched = guarded_for(&d);
        let c = CASES[2];
        let sd = model_seed("model426", c.name, 0);
        let a = model::run(&d, tau, &c, (&LOOP, &l, &sched), (512, sd));
        let b = model_run_mismatched((&d, tau), (&d, tau), &c, (&LOOP, &l, &sched), (512, sd));
        assert_eq!(a, b);
        let m = model_run_mismatched(
            (&d, tau),
            (&d, 4.0 * tau),
            &c,
            (&LOOP, &l, &sched),
            (512, sd),
        );
        assert_ne!(a, m);
    }
}
