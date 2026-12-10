//! Issue #1601 (Refs #586): Shared fast bit-identical envelope-model runner
//! using [`StrobeTable`] and precomputed `64`-point waveform tables, supporting
//! optional steady `k = 2, 4, 6` even-ripple injection, arbitrary disjoint seed
//! sets, and custom feed-forward errors.

use std::f64::consts::PI;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::bank::{C_REF, Cx, Design, ORDER};
use crate::bank_anchor::share_stats;
use crate::bank_corner_hot::{HotSweepMetrics, model_cases_err};
use crate::bank_corner_relock::{
    RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, model_cases, model_seed, turned_law,
};
use crate::bank_cosim as bc;
use crate::bank_even::EVENS;
use crate::bank_margins::{self as ms, Device};
use crate::bank_relock::{Law, tail};
use crate::bank_relock_model as model;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, ROTATIONS, STROBES, Slow, State, StrobeTable};
use crate::bank_slow_run::{Case, Cycle};

/// Precomputed strobe and `64`-point wave-band tables for bit-identical replay.
pub struct FastTables {
    ctrl: StrobeTable,
    plant: StrobeTable,
    band_target: [f64; 64],
    band_polar: [[Cx; ORDER + 1]; 64],
}

impl FastTables {
    /// Build precomputed tables for controller `d_ctrl` and plant `d_plant`.
    pub fn new(d_ctrl: &Design, d_plant: &Design) -> Self {
        let mut band_target = [0.0; 64];
        let mut band_polar = [[Cx::default(); ORDER + 1]; 64];
        for q in 0..64 {
            let th = 2.0 * PI * q as f64 / 64.0;
            band_target[q] = d_plant.target_at(th);
            for (k, slot) in band_polar[q].iter_mut().enumerate().skip(1) {
                *slot = Cx::polar(1.0, k as f64 * th);
            }
        }
        Self {
            ctrl: StrobeTable::new(d_ctrl),
            plant: StrobeTable::new(d_plant),
            band_target,
            band_polar,
        }
    }
}

/// Fast envelope-model run with optional steady unchopped `k = 2, 4, 6` even
/// voltage ripple `even`. Bit-identical to
/// [`crate::bank_corner_relock::model_run_mismatched`] when `even` is `None`.
pub fn fast_model_run_even(
    tab: &FastTables,
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
) -> Vec<Cycle> {
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, true)
}

#[allow(clippy::too_many_arguments)]
fn fast_model_run_inner(
    tab: &FastTables,
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    even: Option<[Cx; 3]>,
    keep_strobed: bool,
) -> Vec<Cycle> {
    let m = model::modes(d_plant, tau_plant, c);
    let start = law.start(d_ctrl, tau_ctrl, c);
    let steps = law.steps(s, d_ctrl, tau_ctrl, c);
    let mut st = State::new(&start);
    let mut drive = start;
    let mut acc = Acc {
        dc: 0,
        k: vec![[0, 0]; tab.ctrl.n_harm],
    };
    let mut sched = Stepper::new(*hold);
    let plant = d_plant.shifted(c.drift_ppm);
    let mut i: Vec<Cx> = m
        .iter()
        .map(|x| {
            let r = plant.res.iter().find(|r| r.k == x.k).expect("tuned");
            d_plant.target(x.k) / r.z(plant.w(x.k))
        })
        .collect();
    let mut v0 = model::target_mean(d_plant);
    let cn = d_plant.c0() + C_REF;
    let harms: Vec<usize> = d_plant.bank.harmonics().collect();
    let band_ev = even.map(|ev| {
        std::array::from_fn::<f64, 64, _>(|q| {
            EVENS
                .iter()
                .zip(ev)
                .map(|(&k, vk)| (vk * tab.band_polar[q][k]).re)
                .sum()
        })
    });
    let strobe_ev = even.map(|ev| {
        std::array::from_fn::<f64, { ROTATIONS * STROBES }, _>(|slot| {
            EVENS
                .iter()
                .zip(ev)
                .map(|(&k, vk)| (vk * tab.plant.polar[slot][k]).re)
                .sum()
        })
    });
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
        if let Some(ev) = even {
            for (&k, &vk) in EVENS.iter().zip(&ev) {
                v[k] = vk;
            }
        }
        let before = v0;
        v0 += drive.dc / (cn * d_plant.pick.f);
        v[0] = Cx::new(0.5 * (before + v0), 0.0);
        let mut band = 0.0f64;
        for q in 0..64 {
            let bp = &tab.band_polar[q];
            let mut y = 0.0;
            for &k in &harms {
                let vk = v[k];
                let pk = bp[k];
                y += vk.re * pk.re - vk.im * pk.im;
            }
            let ev_q = match band_ev {
                Some(b) => b[q],
                None => 0.0,
            };
            band = band.max((v[0].re + y + ev_q - tab.band_target[q]).abs());
        }
        band /= d_plant.pick.vdd;
        let base_slot = (n % ROTATIONS) * STROBES;
        let mut strobed = if keep_strobed {
            Vec::with_capacity(STROBES)
        } else {
            Vec::new()
        };
        for j in 0..STROBES {
            let slot = base_slot + j;
            let pp = &tab.plant.polar[slot];
            let mut y = 0.0;
            for &k in &harms {
                let vk = v[k];
                let pk = pp[k];
                y += vk.re * pk.re - vk.im * pk.im;
            }
            let ev_s = match strobe_ev {
                Some(e) => e[slot],
                None => 0.0,
            };
            let x = v[0].re + y + ev_s;
            if keep_strobed {
                strobed.push(x);
            }
            let dec = s.decide_at(tab.ctrl.target[slot], seed, n, j, x);
            s.count_with(&tab.ctrl, &mut acc, n, j, dec);
        }
        if (n + 1) % s.m == 0 {
            drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
            acc.dc = 0;
            acc.k.fill([0, 0]);
        }
        out.push(Cycle { v, band, strobed });
    }
    out
}

type JudgeTuple = (usize, usize, bool, f64, usize);

fn judge_dev(d_plant: &Design, cy: &[Cycle], m: usize, dev: &Device) -> JudgeTuple {
    let t = tail(d_plant, cy, m, dev);
    let ss = share_stats(d_plant, cy, dev, TAIL_CYCLES);
    (
        t.within,
        t.longest,
        t.lock.is_some_and(|x| x.1 == 0),
        ss.max_share,
        ss.band_1st_fails,
    )
}

fn aggregate(rows: &[JudgeTuple]) -> RelockSummary {
    let mut s = RelockSummary {
        total: rows.len(),
        hold_ok: 0,
        relock_ok: 0,
        longest_out: 0,
        min_within: TAIL_CYCLES,
        max_share: 0.0,
        band_1st_fails: 0,
    };
    for &(within, longest, relock, max_s, b1) in rows {
        s.hold_ok += usize::from(within == TAIL_CYCLES);
        s.relock_ok += usize::from(relock);
        s.longest_out = s.longest_out.max(longest);
        s.min_within = s.min_within.min(within);
        s.max_share = s.max_share.max(max_s);
        s.band_1st_fails += b1;
    }
    s
}

/// Evaluate deterministic envelope-model sweeps across `sets` (`5` sets = `150`,
/// `10` sets = `300`) with optional unchopped even voltage ripple `even`.
pub fn sweep_model_sets_even(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    (slow, sched): (&Slow, &Schedule),
    (tt_dev, cor_dev): (&Device, &Device),
    even: Option<[Cx; 3]>,
    sets: &[&str],
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    let tab = FastTables::new(d_ctrl, d_plant);
    let jobs: Vec<(Case, f64, u64)> = sets
        .iter()
        .flat_map(|&ms_name| {
            model_cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let rows: Mutex<Vec<(JudgeTuple, JudgeTuple)>> = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(e);
                    let cy = fast_model_run_inner(
                        &tab,
                        (d_ctrl, tau_ctrl),
                        (d_plant, tau_plant),
                        &c,
                        (slow, &l, sched),
                        (RELOCK_CYCLES, sd),
                        even,
                        false,
                    );
                    rows.lock().unwrap().push((
                        judge_dev(d_plant, &cy, slow.m, tt_dev),
                        judge_dev(d_plant, &cy, slow.m, cor_dev),
                    ));
                }
            }));
        }
    });
    let all = rows.into_inner().unwrap();
    let tt_v: Vec<_> = all.iter().map(|x| x.0).collect();
    let cor_v: Vec<_> = all.iter().map(|x| x.1).collect();
    (aggregate(&tt_v), aggregate(&cor_v))
}

/// Fast `150`-run (or arbitrary `sets`) [`HotSweepMetrics`] evaluator at explicit `ff_err`.
pub fn sweep_hot_fast(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    (slow, sched, ff_err): (&Slow, &Schedule, f64),
    (tt_dev, cor_dev): (&Device, &Device),
    sets: &[&str],
    workers: usize,
) -> HotSweepMetrics {
    let tab = FastTables::new(d_ctrl, d_plant);
    let cases = model_cases_err(ff_err);
    let jobs: Vec<(Case, f64, u64)> = sets
        .iter()
        .flat_map(|&ms_name| {
            cases
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let next = AtomicUsize::new(0);
    type Row = (JudgeTuple, JudgeTuple, (f64, f64, f64, usize, f64));
    let rows: Mutex<Vec<Row>> = Mutex::new(Vec::with_capacity(jobs.len()));
    let (a3_lim, p3_lim) = ms::margin_in(&cor_dev.set, 3);
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(e);
                    let cy = fast_model_run_inner(
                        &tab,
                        (d_ctrl, tau_ctrl),
                        (d_plant, tau_plant),
                        &c,
                        (slow, &l, sched),
                        (RELOCK_CYCLES, sd),
                        None,
                        false,
                    );
                    let t_cor = tail(d_plant, &cy, slow.m, cor_dev);
                    let end = &cy[cy.len().saturating_sub(TAIL_CYCLES)..];
                    let (mut a3_sq, mut a3_max, mut p3_sq, mut s3_max) = (0.0, 0.0f64, 0.0, 0.0f64);
                    for y in end {
                        let (_, a3, p3) = bc::errors(d_plant, &y.v)[1];
                        a3_sq += a3 * a3;
                        a3_max = a3_max.max(a3.abs());
                        p3_sq += p3 * p3;
                        s3_max = s3_max.max((a3.abs() / a3_lim).max(p3.abs() / p3_lim));
                    }
                    let n = end.len().max(1) as f64;
                    rows.lock().unwrap().push((
                        judge_dev(d_plant, &cy, slow.m, tt_dev),
                        judge_dev(d_plant, &cy, slow.m, cor_dev),
                        (a3_sq / n, a3_max, p3_sq / n, t_cor.by_harmonic[1], s3_max),
                    ));
                }
            }));
        }
    });
    let all = rows.into_inner().unwrap();
    let tt_v: Vec<_> = all.iter().map(|x| x.0).collect();
    let cor_v: Vec<_> = all.iter().map(|x| x.1).collect();
    let n = all.len().max(1) as f64;
    HotSweepMetrics {
        cor: aggregate(&cor_v),
        tt: aggregate(&tt_v),
        k3_amp_rms_pct: 100.0 * (all.iter().map(|r| r.2.0).sum::<f64>() / n).sqrt(),
        k3_amp_max_pct: 100.0 * all.iter().map(|r| r.2.1).fold(0.0, f64::max),
        k3_phase_rms_deg: (all.iter().map(|r| r.2.2).sum::<f64>() / n).sqrt(),
        k3_tail_exits: all.iter().map(|r| r.2.3).sum(),
        k3_max_share: all.iter().map(|r| r.2.4).fold(0.0, f64::max),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_relock::{LOOP, design_for_tau, model_run_mismatched};
    use crate::bank_corner_trim::SCHED_070_ON25;
    use crate::bank_relock::READING_ERROR;
    use crate::bank_slow_run::CASES;

    #[test]
    fn fast_model_run_matches_mismatched_and_injects_even_ripple() {
        let d = design_for_tau(0, 47.86e-12);
        let tab = FastTables::new(&d, &d);
        let l = turned_law(READING_ERROR);
        let sd = model_seed("model426", CASES[2].name, 0);
        let base = model_run_mismatched(
            (&d, 130.0e-12),
            (&d, 153.41e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
        );
        let fast = fast_model_run_even(
            &tab,
            (&d, 130.0e-12),
            (&d, 153.41e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
            None,
        );
        assert_eq!(base, fast);
        // Also verify bit-identity when controller and plant designs differ (`d_ctrl != d_plant`).
        let d_plant = design_for_tau(0, 46.0051e-12);
        let tab_diff = FastTables::new(&d, &d_plant);
        let base_diff = model_run_mismatched(
            (&d, 130.0e-12),
            (&d_plant, 146.89e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
        );
        let fast_diff = fast_model_run_even(
            &tab_diff,
            (&d, 130.0e-12),
            (&d_plant, 146.89e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
            None,
        );
        assert_eq!(base_diff, fast_diff);
        let ev = [
            Cx::polar(1.5e-3, -0.3),
            Cx::polar(0.9e-3, 1.2),
            Cx::polar(0.3e-3, -2.1),
        ];
        let with = fast_model_run_even(
            &tab,
            (&d, 130.0e-12),
            (&d, 153.41e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
            Some(ev),
        );
        assert_eq!([with[0].v[2], with[0].v[4], with[0].v[6]], ev);
        assert_ne!(base[0].strobed, with[0].strobed);
    }
}
