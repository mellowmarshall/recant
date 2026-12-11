//! Issue #1826 (Refs #586) Part 2: Exact `rel = false` cycle-span
//! decomposition (`first_lock`, `pre_held_out`, `post_held_out`, `max_cont_out`,
//! `last_out_cycle`) diagnosing `#1815`'s derated `10/10` `rel = false`
//! closures without altering `tail().lock`, plus the `6`-run live combined
//! `Antipodal` + `SCHED_060_DERATED` + `LOOP_SIG05_PELGROM` validation matrix.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::asap7::Flavor;
use crate::bank::{C_REF, Cx, Design, ORDER};
use crate::bank_anchor::{FROZEN_EVEN_BUDGET, PRIMARY_JOINT_SHARE};
use crate::bank_corner_derated_tune::{
    LOOP_SIG05_PELGROM, SCHED_060_DERATED, derated_corner_specs,
};
use crate::bank_corner_hot::{design_at, model_cases_err};
use crate::bank_corner_relock::{
    MODEL_SETS, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases, model_seed, turned_law,
};
use crate::bank_corner_signoff_model::FastTables;
use crate::bank_cosim as bc;
use crate::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use crate::bank_margins::{self as ms, Device};
use crate::bank_relock::{Law, held as first_held_lock, joint_on, tail};
use crate::bank_relock_model as model;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, ROTATIONS, STROBES, Slow, State, StrobeMode};
use crate::bank_slow_run::{Case, Cycle};

/// Exact cycle-span decomposition of `tail().lock` (`rel = false` diagnosis).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelockSpan {
    /// First cycle with `m` consecutive full-margin cycles (`tail().lock.map(|x| x.0)`).
    pub first_lock: Option<usize>,
    /// Total cycles out of full margins after `first_lock` (`tail().lock.map(|x| x.1)`).
    pub total_out: usize,
    /// Out-of-full-margin cycles in `[first_lock, held)` (during acquiring phase).
    pub pre_held_out: usize,
    /// Out-of-full-margin cycles in `[held, len)` (after guarded hold engaged).
    pub post_held_out: usize,
    /// Longest contiguous out-of-full-margin streak after `first_lock`.
    pub max_cont_out: usize,
    /// Last cycle out of full margins after `first_lock` (`tail().lock.and_then(|x| x.2)`).
    pub last_out_cycle: Option<usize>,
    /// Per-harmonic out-of-full-margin cycle counts after `first_lock` (`[k1, k3, k5, k7, k9]`).
    pub out_by_harm: [usize; 5],
}

/// Decompose `tail().lock` without changing `tail()` or `held()`.
pub fn analyze_relock_span(
    d: &Design,
    cy: &[Cycle],
    m: usize,
    dev: &Device,
    held_cycle: Option<usize>,
) -> RelockSpan {
    let ok: Vec<bool> = cy
        .iter()
        .map(|y| joint_on(d, y, &dev.set, [1.0; 4]))
        .collect();
    let Some((first, total_out, last_out_cycle)) = first_held_lock(&ok, m) else {
        return RelockSpan {
            first_lock: None,
            total_out: 0,
            pre_held_out: 0,
            post_held_out: 0,
            max_cont_out: 0,
            last_out_cycle: None,
            out_by_harm: [0; 5],
        };
    };
    let split = held_cycle.unwrap_or(first).clamp(first, cy.len());
    let pre_held_out = ok[first..split].iter().filter(|x| !**x).count();
    let post_held_out = ok[split..].iter().filter(|x| !**x).count();
    let max_cont_out = ok[first..]
        .split(|x| *x)
        .map(<[bool]>::len)
        .max()
        .unwrap_or(0);
    let mut out_by_harm = [0usize; 5];
    for y in &cy[first..] {
        if joint_on(d, y, &dev.set, [1.0; 4]) {
            continue;
        }
        for (q, e) in bc::errors(d, &y.v).iter().enumerate() {
            let (a, p) = if e.0 == 1 {
                (AMP_MARGIN, PHASE_MARGIN_DEG)
            } else {
                ms::margin_in(&dev.set, e.0)
            };
            if e.1.abs() > a || e.2.abs() > p {
                out_by_harm[q] += 1;
            }
        }
        let _ = WAVE_MARGIN;
    }
    RelockSpan {
        first_lock: Some(first),
        total_out,
        pre_held_out,
        post_held_out,
        max_cont_out,
        last_out_cycle,
        out_by_harm,
    }
}

/// Deterministic `150`-run `rel = false` diagnostic summary for one `(corner, mode)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelockDiagSummary {
    /// Derated corner index (`0..4`).
    pub corner_idx: usize,
    /// Strobing mode (`SingleEnded` vs `Antipodal`).
    pub mode: StrobeMode,
    /// Corner-margin tail hold count (`within == 1024`) out of `150`.
    pub hold_ok: usize,
    /// Runs with `rel == true` (`first_lock.is_some() && total_out == 0`).
    pub rel_true: usize,
    /// Runs with `within == 1024` YET `rel == false` (strictly transient post-first-lock excursion).
    pub hold_ok_rel_false: usize,
    /// Among `hold_ok_rel_false`, runs with `post_held_out == 0` (100% pre-hold acquiring excursion).
    pub pre_only_runs: usize,
    /// Among `hold_ok_rel_false`, runs with `post_held_out > 0` (excursion persists after hold entry).
    pub post_also_runs: usize,
    /// Max `pre_held_out` across `hold_ok_rel_false` runs.
    pub max_pre_out: usize,
    /// Max `post_held_out` across `hold_ok_rel_false` runs.
    pub max_post_out: usize,
    /// Max `max_cont_out` across `hold_ok_rel_false` runs.
    pub max_cont_out: usize,
    /// Among `hold_ok_rel_false`, runs whose harmonic exits were strictly `k3`-only.
    pub k3_only_runs: usize,
}

#[allow(clippy::too_many_arguments)]
fn model_run_with_held(
    tab: &FastTables,
    (d, tau): (&Design, f64),
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    mode: StrobeMode,
) -> (Vec<Cycle>, Option<usize>) {
    let m = model::modes(d, tau, c);
    let (start, steps) = (law.start(d, tau, c), law.steps(s, d, tau, c));
    let (mut st, mut drive) = (State::new(&start), start);
    let mut acc = Acc {
        dc: 0,
        k: vec![[0, 0]; tab.ctrl.n_harm],
    };
    let mut sched = Stepper::new(*hold);
    let plant = d.shifted(c.drift_ppm);
    let mut cur: Vec<Cx> = m
        .iter()
        .map(|x| {
            let r = plant.res.iter().find(|r| r.k == x.k).expect("tuned");
            d.target(x.k) / r.z(plant.w(x.k))
        })
        .collect();
    let (mut v0, cn) = (model::target_mean(d), d.c0() + C_REF);
    let harms: Vec<usize> = d.bank.harmonics().collect();
    let mut out = Vec::with_capacity(cycles);
    for n in 0..cycles {
        let mut v = vec![Cx::default(); ORDER + 1];
        for (q, x) in m.iter().enumerate() {
            let (j, b) = (drive.j[q], (drive.j[q] - cur[q]) / x.y);
            cur[q] = x.a * cur[q] + x.b * j;
            v[x.k] = (b + (j - cur[q]) / x.y).scale(0.5);
        }
        let b0 = v0;
        v0 += drive.dc / (cn * d.pick.f);
        v[0] = Cx::new(0.5 * (b0 + v0), 0.0);
        let eval = |pol: &[Cx; ORDER + 1]| -> f64 {
            harms
                .iter()
                .map(|&k| v[k].re * pol[k].re - v[k].im * pol[k].im)
                .sum()
        };
        let mut band = 0.0f64;
        for q in 0..64 {
            band = band.max((v[0].re + eval(&tab.band_polar[q]) - tab.band_target[q]).abs());
        }
        let base_slot = (n % ROTATIONS) * STROBES;
        let st_arr: [f64; STROBES] =
            std::array::from_fn(|j| v[0].re + eval(&tab.plant.polar[base_slot + j]));
        s.sample_cycle_with(
            &tab.ctrl,
            0.5 * d.pick.vdd,
            mode,
            &mut acc,
            (seed, n),
            &st_arr,
        );
        if (n + 1) % s.m == 0 {
            drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
            acc.dc = 0;
            acc.k.fill([0, 0]);
        }
        out.push(Cycle {
            v,
            band: band / d.pick.vdd,
            strobed: Vec::new(),
        });
    }
    (out, sched.held)
}

/// Compare deterministic `150`-run `rel = false` span decomposition across all `4`
/// derated corners for `SingleEnded` (`[0..4]`) vs `Antipodal` (`[4..8]`).
pub fn diagnose_derated_relock(tau_tt: f64, workers: usize) -> [RelockDiagSummary; 8] {
    let specs = derated_corner_specs();
    let jobs: Vec<(Case, f64, u64)> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            model_cases_err(0.25)
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    std::array::from_fn(|idx| {
        let (mode, ci) = if idx < 4 {
            (StrobeMode::SingleEnded, idx)
        } else {
            (StrobeMode::Antipodal, idx - 4)
        };
        let sp = specs[ci];
        let d = design_at(sp.label, 1e6, sp.vdd, tau_tt);
        let tau_c = sp.tau_ps * 1e-12;
        let tab = FastTables::new(&d, &d);
        let cdev = Device {
            flavor: Flavor::Sram,
            vdd: sp.vdd,
            set: sp.set,
            joint: PRIMARY_JOINT_SHARE,
            worst: 0.0,
            even: FROZEN_EVEN_BUDGET[1],
        };
        let next = AtomicUsize::new(0);
        let rows: Mutex<Vec<(bool, bool, RelockSpan)>> = Mutex::new(Vec::with_capacity(jobs.len()));
        std::thread::scope(|sc| {
            for _ in 0..workers.max(1) {
                sc.spawn(recant_meter::carry(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(c, e, sd)) = jobs.get(i) else {
                            break;
                        };
                        let l = turned_law(e);
                        let (cy, h) = model_run_with_held(
                            &tab,
                            (&d, tau_c),
                            &c,
                            (&LOOP_SIG05_PELGROM, &l, &SCHED_060_DERATED),
                            (RELOCK_CYCLES, sd),
                            mode,
                        );
                        let t = tail(&d, &cy, LOOP_SIG05_PELGROM.m, &cdev);
                        let span = analyze_relock_span(&d, &cy, LOOP_SIG05_PELGROM.m, &cdev, h);
                        let rel = t.lock.is_some_and(|x| x.1 == 0);
                        rows.lock()
                            .unwrap()
                            .push((t.within == TAIL_CYCLES, rel, span));
                    }
                }));
            }
        });
        let all = rows.into_inner().unwrap();
        let mut s = RelockDiagSummary {
            corner_idx: ci,
            mode,
            hold_ok: 0,
            rel_true: 0,
            hold_ok_rel_false: 0,
            pre_only_runs: 0,
            post_also_runs: 0,
            max_pre_out: 0,
            max_post_out: 0,
            max_cont_out: 0,
            k3_only_runs: 0,
        };
        for (hok, rel, spn) in all {
            s.hold_ok += usize::from(hok);
            s.rel_true += usize::from(rel);
            if hok && !rel {
                s.hold_ok_rel_false += 1;
                if spn.post_held_out == 0 {
                    s.pre_only_runs += 1;
                } else {
                    s.post_also_runs += 1;
                }
                s.max_pre_out = s.max_pre_out.max(spn.pre_held_out);
                s.max_post_out = s.max_post_out.max(spn.post_held_out);
                s.max_cont_out = s.max_cont_out.max(spn.max_cont_out);
                let bh = spn.out_by_harm;
                if bh[1] > 0 && bh[0] == 0 && bh[2] == 0 && bh[3] == 0 && bh[4] == 0 {
                    s.k3_only_runs += 1;
                }
            }
        }
        let mtag = if mode == StrobeMode::SingleEnded {
            "SE"
        } else {
            "AP"
        };
        eprintln!(
            "  P2-REL-DIAG {mtag} {:<17} | hold={:3}/150 rel_true={:3} hold&!rel={:3} (pre_only={:3} post_also={:3} k3_only={:3}) | max_pre={:4} max_post={:4} max_cont={:4}",
            sp.label,
            s.hold_ok,
            s.rel_true,
            s.hold_ok_rel_false,
            s.pre_only_runs,
            s.post_also_runs,
            s.k3_only_runs,
            s.max_pre_out,
            s.max_post_out,
            s.max_cont_out,
        );
        s
    })
}

/// Specification for one of the `6` live Part 2 `6,144`-cycle `Antipodal` runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveCombinedCase {
    /// Short label.
    pub label: &'static str,
    /// Derated corner index (`0`: SS85 0.60V, `1`: FF85 0.60V, `3`: FF125 0.70V).
    pub derated_idx: usize,
    /// Part 1 T/H deck index (`Some(6)` or `Some(9)` for combined stress; `None` for ideal `0×`).
    pub th_deck_idx: Option<usize>,
    /// Disturbance case (`trim` or `d286p`).
    pub case: Case,
    /// Feed-forward error (`0.25`).
    pub ff_err: f64,
    /// Unseen seed index (`15`).
    pub seed_idx: usize,
}

/// Evaluated live Part 2 result with full `rel = false` span decomposition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveCombinedResult {
    /// Input specification.
    pub spec: LiveCombinedCase,
    /// First held cycle.
    pub held: Option<usize>,
    /// Max steady-tail even-ripple tracking error (`0.0` when `even` is `None`).
    pub tail_track_err_max: f64,
    /// Frozen `TT` margins `(within, longest, rel, max_share, b1)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Corner margins `(within, longest, rel, max_share, b1)`.
    pub cor: (usize, usize, bool, f64, usize),
    /// Exact corner-margin `rel = false` span decomposition.
    pub cor_span: RelockSpan,
    /// Tail `|k3 amp error|` RMS, %.
    pub k3_amp_rms_pct: f64,
    /// Tail `|k3 amp error|` peak, %.
    pub k3_amp_max_pct: f64,
    /// Per-harmonic tail exit counts `[k1, k3, k5, k7, k9]`.
    pub tail_by_harm: [usize; 5],
}

/// Build the `6`-run Part 2 live validation matrix:
/// `0..4`: `0.60 V 85 °C` ideal `Antipodal` (`SS/FF × {trim, d286p}`),
/// `4..6`: combined `1×` even + Part 1 measured BSIM-CMG `FrontEndPerturb(C_h*)`
/// (`SS 85 °C 0.60 V d286p` and `FF 125 °C 0.70 V d286p`).
pub fn live_combined_matrix() -> [LiveCombinedCase; 6] {
    let bc = bounding_cases();
    let mk = |label, derated_idx, th_deck_idx, bi: usize| LiveCombinedCase {
        label,
        derated_idx,
        th_deck_idx,
        case: bc[bi].0,
        ff_err: bc[bi].1,
        seed_idx: UNSEEN_SEEDS[0],
    };
    [
        mk("1M-SS85-060V-ap-trim", 0, None, 0),
        mk("1M-SS85-060V-ap-d286p", 0, None, 1),
        mk("1M-FF85-060V-ap-trim", 1, None, 0),
        mk("1M-FF85-060V-ap-d286p", 1, None, 1),
        mk("1M-SS85-060V-comb-d286p", 0, Some(6), 1),
        mk("1M-FF125-070V-comb-d286p", 3, Some(9), 1),
    ]
}
