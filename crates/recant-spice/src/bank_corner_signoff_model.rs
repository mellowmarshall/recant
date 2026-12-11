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
use crate::bank_corner_th::FrontEndPerturb;
use crate::bank_corner_th_sweep::sample_cycle_antipodal_frontend;
use crate::bank_cosim as bc;
use crate::bank_even::EVENS;
use crate::bank_margins::{self as ms, Device};
use crate::bank_relock::{Law, tail};
use crate::bank_relock_model as model;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{
    Acc, DC_COMP_AREA, ROTATIONS, STROBE_SLOTS, STROBES, Slow, State, StrobeMode, StrobeTable,
};
use crate::bank_slow_run::{Case, Cycle};

/// Precomputed strobe and `64`-point wave-band tables for bit-identical replay.
pub struct FastTables {
    pub(crate) ctrl: StrobeTable,
    pub(crate) plant: StrobeTable,
    pub(crate) band_target: [f64; 64],
    pub(crate) band_polar: [[Cx; ORDER + 1]; 64],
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
/// voltage ripple `even` under [`StrobeMode::SingleEnded`]. Bit-identical to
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
    let m = (StrobeMode::SingleEnded, DC_COMP_AREA);
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, m, None, true).0
}

/// [`fast_model_run_even`] with explicit [`StrobeMode`] (using [`DC_COMP_AREA`]).
#[allow(clippy::too_many_arguments)]
pub fn fast_model_run_even_mode(
    tab: &FastTables,
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
    mode: StrobeMode,
) -> Vec<Cycle> {
    let m = (mode, DC_COMP_AREA);
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, m, None, true).0
}

/// [`fast_model_run_even_mode`] with explicit dedicated DC comparator area `dc_area`.
#[allow(clippy::too_many_arguments)]
pub fn fast_model_run_even_mode_area(
    tab: &FastTables,
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
    mode: StrobeMode,
    dc_area: usize,
) -> Vec<Cycle> {
    let m = (mode, dc_area);
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, m, None, true).0
}

/// [`fast_model_run_even_mode`] returning `(cycles, sched.held)` without copying `strobed`.
#[allow(clippy::too_many_arguments)]
pub fn fast_model_run_even_mode_held(
    tab: &FastTables,
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
    mode: StrobeMode,
) -> (Vec<Cycle>, Option<usize>) {
    let m = (mode, DC_COMP_AREA);
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, m, None, false)
}

/// [`fast_model_run_even_mode`] under `StrobeMode::Antipodal` with BSIM-CMG [`FrontEndPerturb`].
#[allow(clippy::too_many_arguments)]
pub fn fast_model_run_antipodal_fe(
    tab: &FastTables,
    ramp_w: &[f64; STROBE_SLOTS],
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
    fe: FrontEndPerturb,
) -> Vec<Cycle> {
    let m = (StrobeMode::Antipodal, DC_COMP_AREA);
    let f = Some((ramp_w, fe));
    fast_model_run_inner(tab, ctrl, plant, c, loop_cfg, run_cfg, even, m, f, false).0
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
    (mode, dc_area): (StrobeMode, usize),
    fe: Option<(&[f64; STROBE_SLOTS], FrontEndPerturb)>,
    keep_strobed: bool,
) -> (Vec<Cycle>, Option<usize>) {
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
            let ev_q = band_ev.map_or(0.0, |b| b[q]);
            band = band.max((v[0].re + y + ev_q - tab.band_target[q]).abs());
        }
        band /= d_plant.pick.vdd;
        let base_slot = (n % ROTATIONS) * STROBES;
        let mut st_arr = [0.0f64; STROBES];
        for (j, st_slot) in st_arr.iter_mut().enumerate() {
            let slot = base_slot + j;
            let pp = &tab.plant.polar[slot];
            let mut y = 0.0;
            for &k in &harms {
                let (vk, pk) = (v[k], pp[k]);
                y += vk.re * pk.re - vk.im * pk.im;
            }
            *st_slot = v[0].re + y + strobe_ev.map_or(0.0, |e| e[slot]);
        }
        if mode == StrobeMode::Antipodal {
            let (rw, fe_p) = match fe {
                Some((rw, p)) => (Some(rw), p),
                None => (None, FrontEndPerturb::ZERO),
            };
            sample_cycle_antipodal_frontend(
                s,
                &tab.ctrl,
                d_ctrl.pick.vdd,
                rw,
                fe_p,
                dc_area,
                &mut acc,
                (seed, n),
                &st_arr,
            );
        } else {
            s.sample_cycle_with(
                &tab.ctrl,
                0.5 * d_ctrl.pick.vdd,
                mode,
                &mut acc,
                (seed, n),
                &st_arr,
            );
        }
        let strobed = if keep_strobed {
            st_arr.to_vec()
        } else {
            Vec::new()
        };
        if (n + 1) % s.m == 0 {
            drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
            acc.dc = 0;
            acc.k.fill([0, 0]);
        }
        out.push(Cycle { v, band, strobed });
    }
    (out, sched.held)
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

fn build_jobs(sets: &[&str], cases: [(Case, f64); 5]) -> Vec<(Case, f64, u64)> {
    sets.iter()
        .flat_map(|&ms_name| {
            cases
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect()
}

fn run_jobs<T: Send>(
    jobs: &[(Case, f64, u64)],
    workers: usize,
    f: impl Fn(Case, f64, u64) -> T + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let rows: Mutex<Vec<T>> = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    rows.lock().unwrap().push(f(c, e, sd));
                }
            }));
        }
    });
    rows.into_inner().unwrap()
}

/// Evaluate deterministic envelope-model sweeps across `sets` (`5` sets = `150`,
/// `10` sets = `300`) with optional unchopped even voltage ripple `even` under
/// [`StrobeMode::SingleEnded`].
pub fn sweep_model_sets_even(
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    loop_cfg: (&Slow, &Schedule),
    devs: (&Device, &Device),
    even: Option<[Cx; 3]>,
    sets: &[&str],
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    sweep_model_sets_even_mode(
        ctrl,
        plant,
        loop_cfg,
        devs,
        even,
        StrobeMode::SingleEnded,
        sets,
        workers,
    )
}

/// [`sweep_model_sets_even`] with explicit [`StrobeMode`].
#[allow(clippy::too_many_arguments)]
pub fn sweep_model_sets_even_mode(
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    (slow, sched): (&Slow, &Schedule),
    (tt_dev, cor_dev): (&Device, &Device),
    even: Option<[Cx; 3]>,
    mode: StrobeMode,
    sets: &[&str],
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    let tab = FastTables::new(ctrl.0, plant.0);
    let jobs = build_jobs(sets, model_cases());
    let all = run_jobs(&jobs, workers, |c, e, sd| {
        let l = turned_law(e);
        let cy = fast_model_run_inner(
            &tab,
            ctrl,
            plant,
            &c,
            (slow, &l, sched),
            (RELOCK_CYCLES, sd),
            even,
            (mode, DC_COMP_AREA),
            None,
            false,
        )
        .0;
        (
            judge_dev(plant.0, &cy, slow.m, tt_dev),
            judge_dev(plant.0, &cy, slow.m, cor_dev),
        )
    });
    let tt_v: Vec<_> = all.iter().map(|x| x.0).collect();
    let cor_v: Vec<_> = all.iter().map(|x| x.1).collect();
    (aggregate(&tt_v), aggregate(&cor_v))
}

/// Fast `150`-run (or arbitrary `sets`) [`HotSweepMetrics`] evaluator at explicit
/// `ff_err` under [`StrobeMode::SingleEnded`].
pub fn sweep_hot_fast(
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    loop_cfg: (&Slow, &Schedule, f64),
    devs: (&Device, &Device),
    sets: &[&str],
    workers: usize,
) -> HotSweepMetrics {
    sweep_hot_fast_mode(
        ctrl,
        plant,
        loop_cfg,
        devs,
        StrobeMode::SingleEnded,
        sets,
        workers,
    )
}

/// [`sweep_hot_fast`] with explicit [`StrobeMode`].
#[allow(clippy::too_many_arguments)]
pub fn sweep_hot_fast_mode(
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    (slow, sched, ff_err): (&Slow, &Schedule, f64),
    (tt_dev, cor_dev): (&Device, &Device),
    mode: StrobeMode,
    sets: &[&str],
    workers: usize,
) -> HotSweepMetrics {
    let tab = FastTables::new(ctrl.0, plant.0);
    let jobs = build_jobs(sets, model_cases_err(ff_err));
    let (a3_lim, p3_lim) = ms::margin_in(&cor_dev.set, 3);
    let all = run_jobs(&jobs, workers, |c, e, sd| {
        let l = turned_law(e);
        let cy = fast_model_run_inner(
            &tab,
            ctrl,
            plant,
            &c,
            (slow, &l, sched),
            (RELOCK_CYCLES, sd),
            None,
            (mode, DC_COMP_AREA),
            None,
            false,
        )
        .0;
        let t_cor = tail(plant.0, &cy, slow.m, cor_dev);
        let end = &cy[cy.len().saturating_sub(TAIL_CYCLES)..];
        let (mut a3_sq, mut a3_max, mut p3_sq, mut s3_max) = (0.0, 0.0f64, 0.0, 0.0f64);
        for y in end {
            let (_, a3, p3) = bc::errors(plant.0, &y.v)[1];
            a3_sq += a3 * a3;
            a3_max = a3_max.max(a3.abs());
            p3_sq += p3 * p3;
            s3_max = s3_max.max((a3.abs() / a3_lim).max(p3.abs() / p3_lim));
        }
        let n = end.len().max(1) as f64;
        (
            judge_dev(plant.0, &cy, slow.m, tt_dev),
            judge_dev(plant.0, &cy, slow.m, cor_dev),
            (a3_sq / n, a3_max, p3_sq / n, t_cor.by_harmonic[1], s3_max),
        )
    });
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
        let (cfg, rc) = ((&LOOP, &l, &SCHED_070_ON25), (512, sd));
        let (ct, pt) = ((&d, 130.0e-12), (&d, 153.41e-12));
        let base = model_run_mismatched(ct, pt, &CASES[2], cfg, rc);
        assert_eq!(
            base,
            fast_model_run_even(&tab, ct, pt, &CASES[2], cfg, rc, None)
        );
        // Also verify bit-identity when controller and plant designs differ (`d_ctrl != d_plant`).
        let d_plant = design_for_tau(0, 46.0051e-12);
        let tab_diff = FastTables::new(&d, &d_plant);
        let pt_d = (&d_plant, 146.89e-12);
        assert_eq!(
            model_run_mismatched(ct, pt_d, &CASES[2], cfg, rc),
            fast_model_run_even(&tab_diff, ct, pt_d, &CASES[2], cfg, rc, None)
        );
        let ev = [
            Cx::polar(1.5e-3, -0.3),
            Cx::polar(0.9e-3, 1.2),
            Cx::polar(0.3e-3, -2.1),
        ];
        let with = fast_model_run_even(&tab, ct, pt, &CASES[2], cfg, rc, Some(ev));
        assert_eq!([with[0].v[2], with[0].v[4], with[0].v[6]], ev);
        assert_ne!(base[0].strobed, with[0].strobed);
        // Antipodal mode leaves DC + all odd harmonics invariant under arbitrary k=2,4,6 ripple.
        let ap_m = StrobeMode::Antipodal;
        let ap_clean = fast_model_run_even_mode(&tab, ct, pt, &CASES[2], cfg, rc, None, ap_m);
        let ap_even = fast_model_run_even_mode(&tab, ct, pt, &CASES[2], cfg, rc, Some(ev), ap_m);
        let ap_area =
            |a| fast_model_run_even_mode_area(&tab, ct, pt, &CASES[2], cfg, rc, Some(ev), ap_m, a);
        assert_eq!(ap_even, ap_area(DC_COMP_AREA));
        assert_ne!(ap_even, ap_area(1));
        for (a, b) in ap_clean.iter().zip(&ap_even) {
            assert_eq!(a.v[0], b.v[0]);
            for k in [1usize, 3, 5, 7, 9] {
                assert_eq!(a.v[k], b.v[k]);
            }
        }
    }
}
