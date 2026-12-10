//! Issue #1731 (Refs #586) Part 1: Dedicated `DC_COMP_AREA` (`1×` vs `2×`)
//! deterministic sizing ablation on `1 MHz SS -40 °C 1×` even ripple across
//! `MODEL_SETS` (`150`) and `MODEL_SETS_10` (`300`) runs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::bank::{C_REF, Cx, ORDER};
use crate::bank_anchor::share_stats;
use crate::bank_corner_beol_lut::MODEL_SETS_10;
use crate::bank_corner_even_policy::antipodal_odd_sample;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, design_for_tau, model_cases, model_seed,
    turned_law,
};
use crate::bank_even::EVENS;
use crate::bank_margins as ms;
use crate::bank_relock::tail;
use crate::bank_relock_model as model;
use crate::bank_settle::{GUARDED_060, Schedule, Stepper, WEIGHTS_060};
use crate::bank_slow::{Acc, ROTATIONS, STROBES, State, StrobeTable};
use crate::bank_slow_run::{Case, Cycle};

/// `DC_COMP_AREA` sizing ablation row (`1×` vs `2×` unit StrongARM area) on
/// `1 MHz SS -40 °C 1×` even ripple across `150` (`MODEL_SETS`) and `300`
/// (`MODEL_SETS_10`) runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DcAreaAblationRow {
    /// Dedicated DC comparator relative area (`1` or `2`).
    pub area: usize,
    /// `150`-run (`MODEL_SETS`) frozen-`TT` hold count (`within == 1024`).
    pub hold_150: usize,
    /// `150`-run tail `band`/`k1` failure count (`b1`).
    pub b1_150: usize,
    /// `300`-run (`MODEL_SETS_10`) frozen-`TT` hold count.
    pub hold_300: usize,
    /// `300`-run tail `band`/`k1` failure count (`b1`).
    pub b1_300: usize,
    /// Worst tail `|v[0] − 0.5 * V_dd|` across all `300` runs, mV.
    pub max_dc_excursion_mv: f64,
}

/// Evaluate `DC_COMP_AREA ∈ {1, 2}` on `1 MHz SS -40 °C 1×` even ripple across
/// `MODEL_SETS` (`150`) and `MODEL_SETS_10` (`300`), pinning why `DC_COMP_AREA = 2`
/// is required to eliminate the `1/150` `5.842 mV` DC ringing outlier.
pub fn run_1m_ss40_dc_area_ablation(
    taus: &[[CornerTau; 5]; 2],
    worst_evens: &[[[Cx; 3]; 2]; 2],
    workers: usize,
) -> [DcAreaAblationRow; 2] {
    let d = design_for_tau(1, taus[1][0].tau_s);
    let tau_c = taus[1][1].tau_s;
    let ev = worst_evens[1][0];
    let sc = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let tab = StrobeTable::new(&d);
    let v_dc_nom = 0.5 * d.pick.vdd;
    let harms: Vec<usize> = d.bank.harmonics().collect();
    let band_polar: [[Cx; ORDER + 1]; 64] = std::array::from_fn(|q| {
        let th = std::f64::consts::TAU * q as f64 / 64.0;
        std::array::from_fn(|k| {
            if k == 0 {
                Cx::default()
            } else {
                Cx::polar(1.0, k as f64 * th)
            }
        })
    });
    let band_tgt: [f64; 64] =
        std::array::from_fn(|q| d.target_at(std::f64::consts::TAU * q as f64 / 64.0));
    let band_ev: [f64; 64] = std::array::from_fn(|q| {
        EVENS
            .iter()
            .zip(ev)
            .map(|(&k, vk)| (vk * band_polar[q][k]).re)
            .sum()
    });
    let strobe_ev: [f64; ROTATIONS * STROBES] = std::array::from_fn(|slot| {
        EVENS
            .iter()
            .zip(ev)
            .map(|(&k, vk)| (vk * tab.polar[slot][k]).re)
            .sum()
    });
    let jobs: Vec<(usize, Case, f64, u64)> = MODEL_SETS_10
        .iter()
        .enumerate()
        .flat_map(|(si, &ms_name)| {
            model_cases().into_iter().flat_map(move |(c, e)| {
                (0..6).map(move |k| (si, c, e, model_seed(ms_name, c.name, k)))
            })
        })
        .collect();
    let eval_area = |area: usize| -> DcAreaAblationRow {
        let next = AtomicUsize::new(0);
        let rows: Mutex<Vec<(usize, bool, usize, f64)>> =
            Mutex::new(Vec::with_capacity(jobs.len()));
        std::thread::scope(|scope| {
            for _ in 0..workers.max(1) {
                scope.spawn(recant_meter::carry(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(si, c, e, sd)) = jobs.get(i) else {
                            break;
                        };
                        let l = turned_law(e);
                        let modes = model::modes(&d, tau_c, &c);
                        let start = l.start(&d, tau_c, &c);
                        let steps = l.steps(&LOOP, &d, tau_c, &c);
                        let (mut st, mut drive) = (State::new(&start), start);
                        let mut acc = Acc {
                            dc: 0,
                            k: vec![[0, 0]; tab.n_harm],
                        };
                        let mut sched = Stepper::new(sc);
                        let plant = d.shifted(c.drift_ppm);
                        let mut cur: Vec<Cx> = modes
                            .iter()
                            .map(|x| {
                                let r = plant.res.iter().find(|r| r.k == x.k).unwrap();
                                d.target(x.k) / r.z(plant.w(x.k))
                            })
                            .collect();
                        let (mut v0, cn) = (model::target_mean(&d), d.c0() + C_REF);
                        let mut cy = Vec::with_capacity(RELOCK_CYCLES);
                        let mut max_dc = 0.0f64;
                        for n in 0..RELOCK_CYCLES {
                            let mut v = vec![Cx::default(); ORDER + 1];
                            for (q, x) in modes.iter().enumerate() {
                                let j = drive.j[q];
                                let b = (j - cur[q]) / x.y;
                                cur[q] = x.a * cur[q] + x.b * j;
                                v[x.k] = (b + (j - cur[q]) / x.y).scale(0.5);
                            }
                            for (&k, &vk) in EVENS.iter().zip(&ev) {
                                v[k] = vk;
                            }
                            let b0 = v0;
                            v0 += drive.dc / (cn * d.pick.f);
                            v[0] = Cx::new(0.5 * (b0 + v0), 0.0);
                            if n + TAIL_CYCLES >= RELOCK_CYCLES {
                                max_dc = max_dc.max((v[0].re - v_dc_nom).abs());
                            }
                            let mut band = 0.0f64;
                            for q in 0..64 {
                                let mut y = 0.0;
                                for &k in &harms {
                                    y += v[k].re * band_polar[q][k].re
                                        - v[k].im * band_polar[q][k].im;
                                }
                                band = band.max((v[0].re + y + band_ev[q] - band_tgt[q]).abs());
                            }
                            let base_slot = (n % ROTATIONS) * STROBES;
                            let mut st_arr = [0.0; STROBES];
                            for (j, slot_v) in st_arr.iter_mut().enumerate() {
                                let sl = base_slot + j;
                                let mut y = 0.0;
                                for &k in &harms {
                                    y += v[k].re * tab.polar[sl][k].re
                                        - v[k].im * tab.polar[sl][k].im;
                                }
                                *slot_v = v[0].re + y + strobe_ev[sl];
                            }
                            let half = STROBES / 2;
                            for j in 0..STROBES {
                                let ja = (j + half) % STROBES;
                                let vo = antipodal_odd_sample(st_arr[j], st_arr[ja]);
                                let to = antipodal_odd_sample(
                                    tab.target[base_slot + j],
                                    tab.target[base_slot + ja],
                                );
                                let dec = LOOP.decide_at(to, sd, n, j, vo);
                                LOOP.count_odd_with(&tab, &mut acc, n, j, dec);
                            }
                            let v_mean = st_arr.iter().sum::<f64>() / STROBES as f64;
                            acc.dc += LOOP.decide_dc_area(v_dc_nom, sd, n, v_mean, area);
                            if (n + 1) % LOOP.m == 0 {
                                drive = LOOP.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
                                acc.dc = 0;
                                acc.k.fill([0, 0]);
                            }
                            cy.push(Cycle {
                                v,
                                band: band / d.pick.vdd,
                                strobed: Vec::new(),
                            });
                        }
                        let t = tail(&d, &cy, LOOP.m, &ms::SRAM_060);
                        let ss = share_stats(&d, &cy, &ms::SRAM_060, TAIL_CYCLES);
                        rows.lock().unwrap().push((
                            si,
                            t.within == TAIL_CYCLES,
                            ss.band_1st_fails,
                            max_dc,
                        ));
                    }
                }));
            }
        });
        let all = rows.into_inner().unwrap();
        let hold_150 = all.iter().filter(|r| r.0 < 5 && r.1).count();
        let b1_150: usize = all.iter().filter(|r| r.0 < 5).map(|r| r.2).sum();
        let hold_300 = all.iter().filter(|r| r.1).count();
        let b1_300: usize = all.iter().map(|r| r.2).sum();
        let max_dc_excursion_mv = all.iter().map(|r| r.3).fold(0.0f64, f64::max) * 1e3;
        eprintln!(
            "  R1-DC-AREA area={area}x | 150=({hold_150}/150 b1={b1_150}) | 300=({hold_300}/300 b1={b1_300}) | max_dc={max_dc_excursion_mv:.3}mV"
        );
        DcAreaAblationRow {
            area,
            hold_150,
            b1_150,
            hold_300,
            b1_300,
            max_dc_excursion_mv,
        }
    };
    [eval_area(1), eval_area(2)]
}
