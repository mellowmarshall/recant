//! Issue #1826 (Refs #586) Part 1: Propagation of measured BSIM-CMG
//! [`FrontEndPerturb`] (odd-pair droop/settling/qinj/even-leakage offsets,
//! 8-point DC bias, and differential/DC `kT/C` noise added in quadrature) into
//! `150`-run `StrobeMode::Antipodal` envelope sweeps across `C_h ∈ {10, 25, 50, 100} fF`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::asap7::Flavor;
use crate::bank::{Cx, Design};
use crate::bank_anchor::{FROZEN_EVEN_BUDGET, PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_derated_tune::{
    LOOP_SIG05_PELGROM, SCHED_060_DERATED, derated_corner_specs,
};
use crate::bank_corner_even_policy::antipodal_odd_sample;
use crate::bank_corner_hot::{LOOP_SIG05, SCHED_070_HOT, design_at};
use crate::bank_corner_hot_signoff::true_k3_corner_sets;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, corner_device,
    design_for_tau, model_cases, model_seed, turned_law,
};
use crate::bank_corner_signoff_model::{FastTables, fast_model_run_antipodal_fe};
use crate::bank_corner_th::{FrontEndPerturb, TH_CAPS_FF, ThDeckResult};
use crate::bank_corner_trim::SCHED_070_ON25;
use crate::bank_margins::{self as ms, Device};
use crate::bank_relock::{Law, tail};
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::{
    Acc, DC_COMP_AREA, ROTATIONS, STROBE_SLOTS, STROBES, Slow, StrobeMode, StrobeTable, strobe,
};
use crate::bank_slow_run::{Case, Cycle};

/// Precomputed signed normalized slew `dV_target/dθ / max|dV_target/dθ| ∈ [-1, 1]`
/// at each of the `32` strobe slots `(r, j)`.
pub fn strobe_ramp_weights(d: &Design) -> [f64; STROBE_SLOTS] {
    let mut raw = [0.0f64; STROBE_SLOTS];
    let mut max_abs = 0.0f64;
    for r in 0..ROTATIONS {
        for j in 0..STROBES {
            let th = strobe(r, j);
            let mut dv = 0.0;
            for k in d.bank.harmonics() {
                let vk = d.target(k);
                let p = Cx::polar(1.0, k as f64 * th);
                // d/dθ Re{V_k e^{j k θ}} = Re{j k V_k e^{j k θ}} = -k Im{V_k e^{j k θ}}
                dv -= (k as f64) * (vk * p).im;
            }
            raw[r * STROBES + j] = dv;
            max_abs = max_abs.max(dv.abs());
        }
    }
    if max_abs > 0.0 {
        for x in &mut raw {
            *x /= max_abs;
        }
    }
    raw
}

/// Sample one cycle under [`StrobeMode::Antipodal`] with real BSIM-CMG
/// [`FrontEndPerturb`] (unchopped front-end offsets before comparators +
/// analytical `kT/C` noise added in quadrature to comparator noise).
///
/// Note: `kT/C` noise is drawn independently per strobe `j` (ignoring half-cycle
/// correlation between `j` and `j+4` sharing the same two hold capacitors, which
/// can understate correlated variance by up to `√2`).
///
/// Bit-identical to [`Slow::sample_cycle_with`] when `fe.is_zero()` and
/// `dc_area == DC_COMP_AREA`.
#[allow(clippy::too_many_arguments)]
pub fn sample_cycle_antipodal_frontend(
    s: &Slow,
    table: &StrobeTable,
    vdd: f64,
    ramp_w: Option<&[f64; STROBE_SLOTS]>,
    fe: FrontEndPerturb,
    dc_area: usize,
    acc: &mut Acc,
    (seed, n): (u64, usize),
    strobed: &[f64],
) {
    debug_assert_eq!(strobed.len(), STROBES);
    let target_dc = 0.5 * vdd;
    let zero_fe = fe.is_zero();
    if zero_fe && dc_area == DC_COMP_AREA {
        s.sample_cycle_with(
            table,
            target_dc,
            StrobeMode::Antipodal,
            acc,
            (seed, n),
            strobed,
        );
        return;
    }
    let (s_odd, s_dc) = if zero_fe {
        (*s, *s)
    } else {
        let sqrt_a = (dc_area as f64).sqrt();
        (
            Slow {
                noise: s.noise.hypot(fe.sigma_ktc_odd_v),
                ..*s
            },
            Slow {
                noise: (s.noise / sqrt_a).hypot(fe.sigma_ktc_dc_v) * sqrt_a,
                ..*s
            },
        )
    };
    let base_slot = (n % ROTATIONS) * STROBES;
    let half = STROBES / 2;
    for j in 0..STROBES {
        let slot = base_slot + j;
        let ja = (j + half) % STROBES;
        let t_odd = antipodal_odd_sample(table.target[slot], table.target[base_slot + ja]);
        let v_odd = antipodal_odd_sample(strobed[j], strobed[ja]);
        let dv_odd = if zero_fe {
            0.0
        } else {
            let w = ramp_w.map_or(0.0, |rw| rw[slot]);
            let v_t = table.target[slot];
            let flat_err = if v_t >= target_dc {
                fe.odd_hi_v
            } else {
                fe.odd_lo_v
            };
            let ramp_err = if w < 0.0 {
                fe.odd_fall_v
            } else {
                fe.odd_rise_v
            };
            let u = (2.0 * (v_t - target_dc) / vdd).clamp(-1.0, 1.0);
            let alpha = (w.abs() * (1.0 - u * u)).min(1.0);
            (1.0 - alpha) * flat_err + alpha * ramp_err
        };
        let dec = s_odd.decide_at(t_odd, seed, n, j, v_odd + dv_odd);
        s.count_odd_with(table, acc, n, j, dec);
    }
    let v_dc = strobed.iter().sum::<f64>() / STROBES as f64 + fe.dc_bias_v;
    acc.dc += s_dc.decide_dc_area(target_dc, seed, n, v_dc, dc_area);
}

/// Fast `StrobeMode::Antipodal` envelope-model run with optional steady even
/// ripple `even` and BSIM-CMG front-end perturbation `fe` (delegating to the
/// single shared loop in [`crate::bank_corner_signoff_model`]).
#[allow(clippy::too_many_arguments)]
pub fn fast_model_run_antipodal_frontend(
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
    fast_model_run_antipodal_fe(tab, ramp_w, ctrl, plant, c, loop_cfg, run_cfg, even, fe)
}

/// Evaluate `150`-run (`sets`) `Antipodal` sweep with steady `even` and BSIM-CMG `fe`.
#[allow(clippy::too_many_arguments)]
pub fn sweep_model_sets_antipodal_frontend(
    ctrl: (&Design, f64),
    plant: (&Design, f64),
    (slow, sched): (&Slow, &Schedule),
    (tt_dev, cor_dev): (&Device, &Device),
    even: Option<[Cx; 3]>,
    fe: FrontEndPerturb,
    sets: &[&str],
    workers: usize,
) -> (RelockSummary, RelockSummary) {
    let tab = FastTables::new(ctrl.0, plant.0);
    let ramp_w = strobe_ramp_weights(ctrl.0);
    let jobs: Vec<(Case, f64, u64)> = sets
        .iter()
        .flat_map(|&ms_name| {
            model_cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let next = AtomicUsize::new(0);
    type Row = (
        (usize, usize, bool, f64, usize),
        (usize, usize, bool, f64, usize),
    );
    let rows: Mutex<Vec<Row>> = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(e);
                    let cy = fast_model_run_antipodal_frontend(
                        &tab,
                        &ramp_w,
                        ctrl,
                        plant,
                        &c,
                        (slow, &l, sched),
                        (RELOCK_CYCLES, sd),
                        even,
                        fe,
                    );
                    let judge = |dev: &Device| {
                        let t = tail(plant.0, &cy, slow.m, dev);
                        let ss = share_stats(plant.0, &cy, dev, TAIL_CYCLES);
                        (
                            t.within,
                            t.longest,
                            t.lock.is_some_and(|x| x.1 == 0),
                            ss.max_share,
                            ss.band_1st_fails,
                        )
                    };
                    rows.lock().unwrap().push((judge(tt_dev), judge(cor_dev)));
                }
            }));
        }
    });
    let all = rows.into_inner().unwrap();
    let agg = |pick_cor: bool| -> RelockSummary {
        let mut s = RelockSummary {
            total: all.len(),
            hold_ok: 0,
            relock_ok: 0,
            longest_out: 0,
            min_within: TAIL_CYCLES,
            max_share: 0.0,
            band_1st_fails: 0,
        };
        for r in &all {
            let (w, l, rel, ms_v, b1) = if pick_cor { r.1 } else { r.0 };
            s.hold_ok += usize::from(w == TAIL_CYCLES);
            s.relock_ok += usize::from(rel);
            s.longest_out = s.longest_out.max(l);
            s.min_within = s.min_within.min(w);
            s.max_share = s.max_share.max(ms_v);
            s.band_1st_fails += b1;
        }
        s
    };
    (agg(false), agg(true))
}

/// One deck's `150`-run `Antipodal` envelope sweep across `C_h ∈ {10, 25, 50, 100} fF`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThCapSweepRow {
    /// Deck index in [`crate::bank_corner_th::th_deck_specs`] (`0..10`).
    pub deck_idx: usize,
    /// Ideal `Antipodal` (`1×` even, zero T/H perturbation) `(TT, COR)` summary.
    pub ideal: (RelockSummary, RelockSummary),
    /// Per-`C_h` (`[10, 25, 50, 100] fF`) measured BSIM-CMG `FrontEndPerturb` `(TT, COR)` summaries.
    pub by_cap: [(RelockSummary, RelockSummary); 4],
}

fn deck_sweep_setup(
    di: usize,
    taus: &[[CornerTau; 5]; 2],
    true_sets: &[[crate::bank_margins::Set; 4]; 2],
) -> (Design, f64, Slow, Schedule, Device, Device) {
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let d0 = || design_for_tau(0, taus[0][0].tau_s);
    let d1 = || design_for_tau(1, taus[1][0].tau_s);
    match di {
        0 => (
            d0(),
            taus[0][0].tau_s,
            LOOP,
            SCHED_070_ON25,
            ms::SRAM_070,
            ms::SRAM_070,
        ),
        1 => (
            d0(),
            taus[0][1].tau_s,
            LOOP,
            SCHED_070_ON25,
            ms::SRAM_070,
            corner_device(0, true_sets[0][0]),
        ),
        2 => (
            d0(),
            taus[0][4].tau_s,
            LOOP_SIG05,
            SCHED_070_HOT,
            ms::SRAM_070,
            corner_device(0, true_sets[0][3]),
        ),
        3 => (
            d1(),
            taus[1][0].tau_s,
            LOOP,
            sc1,
            ms::SRAM_060,
            ms::SRAM_060,
        ),
        4 => (
            d1(),
            taus[1][1].tau_s,
            LOOP,
            sc1,
            ms::SRAM_060,
            corner_device(1, true_sets[1][0]),
        ),
        5 => (
            d1(),
            taus[1][4].tau_s,
            LOOP,
            sc1,
            ms::SRAM_060,
            corner_device(1, true_sets[1][3]),
        ),
        6..=9 => {
            let ds = derated_corner_specs()[di - 6];
            let d = design_at(ds.label, 1e6, ds.vdd, taus[1][0].tau_s);
            let cdev = Device {
                flavor: Flavor::Sram,
                vdd: ds.vdd,
                set: ds.set,
                joint: PRIMARY_JOINT_SHARE,
                worst: 0.0,
                even: FROZEN_EVEN_BUDGET[1],
            };
            (
                d,
                ds.tau_ps * 1e-12,
                LOOP_SIG05_PELGROM,
                SCHED_060_DERATED,
                ms::SRAM_060,
                cdev,
            )
        }
        _ => unreachable!(),
    }
}

/// Propagate Part 1's measured BSIM-CMG `FrontEndPerturb` across all `10` decks
/// and `C_h ∈ {10, 25, 50, 100} fF` (`150`-run `MODEL_SETS` `Antipodal` sweeps).
pub fn run_th_cap_sweeps(
    taus: &[[CornerTau; 5]; 2],
    decks: &[ThDeckResult; 10],
    workers: usize,
) -> [ThCapSweepRow; 10] {
    let true_sets = true_k3_corner_sets();
    std::array::from_fn(|di| {
        let (dr, sp) = (&decks[di], decks[di].spec);
        let (d_tt, tau_c, slow, sched, tt_dev, cor_dev) = deck_sweep_setup(di, taus, &true_sets);
        let eval = |fe: FrontEndPerturb| {
            sweep_model_sets_antipodal_frontend(
                (&d_tt, tau_c),
                (&d_tt, tau_c),
                (&slow, &sched),
                (&tt_dev, &cor_dev),
                Some(sp.even),
                fe,
                &MODEL_SETS,
                workers,
            )
        };
        let ideal = eval(FrontEndPerturb::ZERO);
        let by_cap: [(RelockSummary, RelockSummary); 4] =
            std::array::from_fn(|ci| eval(dr.caps[ci].perturb));
        let (it, ic) = ideal;
        eprintln!(
            "  P1-SWEEP {:<15} | ideal TT=({:3}/150 l={:3} ms={:.4} b1={}) COR=({:3}/150 l={:3} ms={:.4})",
            sp.label,
            it.hold_ok,
            it.longest_out,
            it.max_share,
            it.band_1st_fails,
            ic.hold_ok,
            ic.longest_out,
            ic.max_share
        );
        for (ci, &cap_ff) in TH_CAPS_FF.iter().enumerate() {
            let (t, c) = by_cap[ci];
            eprintln!(
                "    C={cap_ff:>3.0}fF | TT=({:3}/150 l={:4} ms={:.4} b1={:5}) | COR=({:3}/150 l={:4} ms={:.4} b1={:5})",
                t.hold_ok,
                t.longest_out,
                t.max_share,
                t.band_1st_fails,
                c.hold_ok,
                c.longest_out,
                c.max_share,
                c.band_1st_fails
            );
        }
        ThCapSweepRow {
            deck_idx: di,
            ideal,
            by_cap,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_relock_pins::PINNED_CORNER_TAUS;
    use crate::bank_corner_signoff_model::fast_model_run_even_mode;
    use crate::bank_relock::READING_ERROR;
    use crate::bank_slow_run::CASES;

    #[test]
    fn zero_frontend_perturb_is_bit_identical_to_ideal_antipodal() {
        let d = design_for_tau(0, PINNED_CORNER_TAUS[0][0][4] * 1e-12);
        let tab = FastTables::new(&d, &d);
        let rw = strobe_ramp_weights(&d);
        let l = turned_law(READING_ERROR);
        let sd = model_seed("model426", CASES[2].name, 0);
        let ev = [
            Cx::polar(1.5e-3, -0.3),
            Cx::polar(0.9e-3, 1.2),
            Cx::polar(0.3e-3, -2.1),
        ];
        let base = fast_model_run_even_mode(
            &tab,
            (&d, 153.41e-12),
            (&d, 153.41e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
            Some(ev),
            StrobeMode::Antipodal,
        );
        let got = fast_model_run_antipodal_frontend(
            &tab,
            &rw,
            (&d, 153.41e-12),
            (&d, 153.41e-12),
            &CASES[2],
            (&LOOP, &l, &SCHED_070_ON25),
            (512, sd),
            Some(ev),
            FrontEndPerturb::ZERO,
        );
        assert_eq!(base.len(), got.len());
        for (a, b) in base.iter().zip(&got) {
            assert_eq!(a.v, b.v);
            assert_eq!(a.band, b.band);
        }
        // Ramp weights peak at mid-falling (r=0, j=2 -> -1) and mid-rising (r=0, j=6 -> +1).
        assert!((rw[2] + 1.0).abs() < 1e-12 && (rw[6] - 1.0).abs() < 1e-12);
        assert!(rw[0].abs() < 1e-12 && rw[4].abs() < 1e-12);
    }
}
