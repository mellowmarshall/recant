//! Issue #1562 (Refs #586) Part 1: Failure Mode 1 closure — separating
//! fixed-TT resonator banks with controller-only `τ_est` trim vs re-trimmed
//! banks, sweeping fractional `±Δτ/τ` trim tolerance and uniform log-spaced
//! 2/3/4-bit on-chip `τ` LUTs, and isolating + closing the `10 MHz SS −40 °C`
//! `1/150` matched outlier (`PINNED_CORNER_SWEEP_TT[0][0][0]`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::bank::Design;
use crate::bank_anchor::share_stats;
use crate::bank_corner_relock::{
    LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, design_for_tau, model_cases,
    model_run_mismatched, model_seed, turned_law,
};
use crate::bank_margins::Device;
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_070, Schedule, Settle, WEIGHTS_070, guarded_for};
use crate::bank_slow::Slow;
use crate::bank_slow_run::Case;

/// Retuned `10 MHz SRAM 0.70 V` guarded hold tightening global hold-entry and
/// per-harmonic return threshold from `0.375` to `0.25` (matching `GUARDED_060`).
pub const GUARDED_070_ON25: Settle = Settle {
    on: 0.25,
    ..GUARDED_070
};

/// Retuned `10 MHz` guarded schedule using [`GUARDED_070_ON25`] and [`WEIGHTS_070`].
pub const SCHED_070_ON25: Schedule = Schedule::Guarded(GUARDED_070_ON25, WEIGHTS_070);

/// Bank vs controller `τ` trim architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimArch {
    /// Physical resonator bank stays fixed at `TT` (`d_tt`); controller knows
    /// `d_tt` and receives only scalar `tau_est` (`law.start(d_tt, tau_est, c)`
    /// and `law.steps(s, d_tt, tau_est, c)`).
    FixedBankCtrlTt,
    /// Physical resonator bank stays fixed at `TT` (`d_tt`), while controller
    /// assumes a re-trimmed bank `d_est = design_for_tau(pick, tau_est)` at `tau_est`.
    FixedBankCtrlEst,
    /// Both physical resonator bank and controller are re-trimmed at `tau_est`
    /// (`d_est = design_for_tau(pick, tau_est)`), driving physical load `tau_plant`.
    RetrimmedBank,
}

impl TrimArch {
    /// Short table tag.
    pub const fn tag(self) -> &'static str {
        match self {
            TrimArch::FixedBankCtrlTt => "fixedTT-ctrlTT",
            TrimArch::FixedBankCtrlEst => "fixedTT-ctrlEst",
            TrimArch::RetrimmedBank => "retrimmed",
        }
    }

    /// Construct `(d_ctrl, d_plant)` for `pick`, TT bank time constant `tau_tt`,
    /// and controller estimate `tau_est`.
    pub fn designs(self, pick: usize, tau_tt: f64, tau_est: f64) -> (Design, Design) {
        match self {
            TrimArch::FixedBankCtrlTt => {
                let d_tt = design_for_tau(pick, tau_tt);
                (d_tt.clone(), d_tt)
            }
            TrimArch::FixedBankCtrlEst => {
                (design_for_tau(pick, tau_est), design_for_tau(pick, tau_tt))
            }
            TrimArch::RetrimmedBank => {
                let d_est = design_for_tau(pick, tau_est);
                (d_est.clone(), d_est)
            }
        }
    }
}

/// Uniform log-spaced `bits`-bit on-chip `τ` lookup table spanning `[tau_min, tau_max]`,
/// with `2^bits` midpoint-centered entries in log space so even the endpoints
/// (`FF 125 °C` and `SS −40 °C`) experience realistic quantization error.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogTauLut {
    /// LUT address bit width (`2`, `3`, or `4`).
    pub bits: u32,
    /// Lower span bound (`FF 125 °C`), s.
    pub tau_min: f64,
    /// Upper span bound (`SS −40 °C`), s.
    pub tau_max: f64,
}

impl LogTauLut {
    /// Create a uniform log-spaced `bits`-bit LUT on `[tau_min, tau_max]`.
    pub const fn new(bits: u32, tau_min: f64, tau_max: f64) -> Self {
        Self {
            bits,
            tau_min,
            tau_max,
        }
    }

    /// Number of LUT entries (`2^bits`).
    pub const fn entries(&self) -> usize {
        1usize << self.bits
    }

    /// Log-space bin width `Δ = ln(tau_max / tau_min) / 2^bits`.
    pub fn log_step(&self) -> f64 {
        (self.tau_max / self.tau_min).ln() / self.entries() as f64
    }

    /// Value of LUT entry `idx ∈ 0..entries()`, s.
    pub fn entry(&self, idx: usize) -> f64 {
        let f = (idx as f64 + 0.5) / self.entries() as f64;
        self.tau_min * (self.tau_max / self.tau_min).powf(f)
    }

    /// Quantize `tau` to the nearest log-space LUT entry: `(code, tau_est, rel_err)`
    /// where `rel_err = tau_est / tau - 1.0`.
    pub fn quantize(&self, tau: f64) -> (usize, f64, f64) {
        let n = self.entries();
        let best = (0..n)
            .map(|i| {
                let v = self.entry(i);
                (i, v, (v / tau).ln().abs())
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .expect("non-empty LUT");
        (best.0, best.1, best.1 / tau - 1.0)
    }

    /// Exact worst-case relative quantization error bounds `(neg_err, pos_err)`
    /// across the continuous span `[tau_min, tau_max]`.
    pub fn worst_rel_bounds(&self) -> (f64, f64) {
        let half = 0.5 * self.log_step();
        ((-half).exp() - 1.0, half.exp() - 1.0)
    }
}

/// Detailed diagnostic record for a single failing (or inspected) envelope-model run.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRunDiag {
    /// Seed set label from [`MODEL_SETS`].
    pub set_name: &'static str,
    /// Disturbance case.
    pub case: Case,
    /// Feed-forward reading error (`±READING_ERROR`).
    pub ff_err: f64,
    /// Local seed index `0..6`.
    pub seed_idx: usize,
    /// FNV-1a RNG seed.
    pub seed: u64,
    /// Tail cycles within `dev.joint` (`0..=1024`).
    pub within: usize,
    /// Longest contiguous exit streak in tail.
    pub longest: usize,
    /// Whether full margins locked with 0 exits after first lock.
    pub relock_ok: bool,
    /// Peak continuous harmonic share over tail.
    pub max_share: f64,
    /// Peak per-harmonic share `[k=3, 5, 7, 9]` over tail.
    pub per_h_max: [f64; 4],
    /// Tail band / 1st-harmonic failures.
    pub band_1st_fails: usize,
}

/// Evaluate `150` deterministic envelope-model runs (`5` sets × `5` cases × `6` seeds)
/// with explicit `slow` and `sched`, judged against BOTH `tt_dev` and `corner_dev`.
pub fn sweep_model_custom(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    (slow, sched): (&Slow, &Schedule),
    (tt_dev, corner_dev): (&Device, &Device),
    workers: usize,
) -> (RelockSummary, RelockSummary) {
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
                        (slow, &l, sched),
                        (RELOCK_CYCLES, sd),
                    );
                    let judge = |dev: &Device| {
                        let t = tail(d_plant, &cy, slow.m, dev);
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

/// Collect diagnostics for every run in the `150`-run sweep that exits `dev.joint`.
pub fn find_model_outliers(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    (slow, sched): (&Slow, &Schedule),
    dev: &Device,
    workers: usize,
) -> Vec<ModelRunDiag> {
    let jobs: Vec<(&'static str, Case, f64, usize, u64)> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            model_cases().into_iter().flat_map(move |(c, e)| {
                (0..6).map(move |k| (ms_name, c, e, k, model_seed(ms_name, c.name, k)))
            })
        })
        .collect();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<ModelRunDiag>> = Mutex::new(Vec::new());
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(set_name, case, ff_err, seed_idx, seed)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(ff_err);
                    let cy = model_run_mismatched(
                        (d_ctrl, tau_ctrl),
                        (d_plant, tau_plant),
                        &case,
                        (slow, &l, sched),
                        (RELOCK_CYCLES, seed),
                    );
                    let t = tail(d_plant, &cy, slow.m, dev);
                    if t.within < TAIL_CYCLES {
                        let ss = share_stats(d_plant, &cy, dev, TAIL_CYCLES);
                        out.lock().unwrap().push(ModelRunDiag {
                            set_name,
                            case,
                            ff_err,
                            seed_idx,
                            seed,
                            within: t.within,
                            longest: t.longest,
                            relock_ok: t.lock.is_some_and(|x| x.1 == 0),
                            max_share: ss.max_share,
                            per_h_max: ss.per_h_max,
                            band_1st_fails: ss.band_1st_fails,
                        });
                    }
                }
            }));
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by(|a, b| {
        a.within
            .cmp(&b.within)
            .then(a.set_name.cmp(b.set_name))
            .then(a.seed_idx.cmp(&b.seed_idx))
    });
    v
}

/// Helper for default schedule of `d_ctrl` (`guarded_for`).
pub fn default_sched(d_ctrl: &Design) -> Schedule {
    guarded_for(d_ctrl)
}

/// Cycle-level trajectory summary of one envelope-model run, including the exact
/// cycle [`Stepper::held`] latched and per-window peak shares (`[0..1024] .. [5120..6144]`).
#[derive(Debug, Clone, PartialEq)]
pub struct RunTrace {
    /// First cycle where `Schedule::Guarded` entered global hold.
    pub held: Option<usize>,
    /// `(held_updates, unhold_or_guard_trips)` from `Stepper::counts`.
    pub counts: (usize, usize),
    /// Tail cycles within `dev.joint`.
    pub within: usize,
    /// Longest contiguous exit streak in tail.
    pub longest: usize,
    /// First lock `(first_cycle, exits_after, last_exit)` on full `dev.set`.
    pub lock: Option<(usize, usize, Option<usize>)>,
    /// Peak continuous share in each `1,024`-cycle window (`6` windows over `6,144` cycles).
    pub window_max_share: [f64; 6],
    /// Tail peak per-harmonic share `[k=3, 5, 7, 9]`.
    pub tail_per_h_max: [f64; 4],
}

/// Replay one envelope-model run while recording its `Stepper` state (`held`, `counts`)
/// and per-`1,024`-cycle window peak shares against `dev`.
pub fn trace_model_run(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    c: &Case,
    ff_err: f64,
    (slow, sched): (&Slow, &Schedule),
    seed: u64,
    dev: &Device,
) -> RunTrace {
    use crate::bank_settle::Stepper;
    use crate::bank_slow::{Acc, STROBES, State};
    let l = turned_law(ff_err);
    let cy = model_run_mismatched(
        (d_ctrl, tau_ctrl),
        (d_plant, tau_plant),
        c,
        (slow, &l, sched),
        (RELOCK_CYCLES, seed),
    );
    // Re-run only the lightweight stepper decisions on the recorded strobes to extract `held`/`counts`.
    let steps = l.steps(slow, d_ctrl, tau_ctrl, c);
    let mut st = State::new(&l.start(d_ctrl, tau_ctrl, c));
    let mut acc = Acc::default();
    let mut stepper = Stepper::new(*sched);
    for (n, y) in cy.iter().enumerate() {
        for (j, &v) in y.strobed.iter().enumerate() {
            let dec = slow.decide(d_ctrl, seed, n, j, v);
            slow.count(d_ctrl, &mut acc, n, j, dec);
        }
        debug_assert_eq!(y.strobed.len(), STROBES);
        if (n + 1) % slow.m == 0 {
            let _ = slow.update_by(&mut st, &acc, &stepper.at(n, &acc, &steps));
            acc = Acc::default();
        }
    }
    let t = tail(d_plant, &cy, slow.m, dev);
    let ss = share_stats(d_plant, &cy, dev, TAIL_CYCLES);
    let window_max_share = std::array::from_fn(|w| {
        let slice = &cy[w * TAIL_CYCLES..(w + 1) * TAIL_CYCLES];
        share_stats(d_plant, slice, dev, TAIL_CYCLES).max_share
    });
    RunTrace {
        held: stepper.held,
        counts: stepper.counts,
        within: t.within,
        longest: t.longest,
        lock: t.lock,
        window_max_share,
        tail_per_h_max: ss.per_h_max,
    }
}

/// Evaluate `150`-run sweep for one [`TrimArch`] at `tau_est` driving `tau_plant`.
pub fn sweep_arch(
    arch: TrimArch,
    pick: usize,
    (tau_tt, tau_est, tau_plant): (f64, f64, f64),
    sched: Option<Schedule>,
    (tt_dev, corner_dev): (&Device, &Device),
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    let (d_ctrl, d_plant) = arch.designs(pick, tau_tt, tau_est);
    let sc = sched.unwrap_or_else(|| guarded_for(&d_ctrl));
    sweep_model_custom(
        (&d_ctrl, tau_est),
        (&d_plant, tau_plant),
        (&LOOP, &sc),
        (tt_dev, corner_dev),
        workers,
    )
}
