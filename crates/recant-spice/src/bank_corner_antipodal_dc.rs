//! Issue #1731 / #1826 (Refs #586): Dedicated `DC_COMP_AREA` (`1×` vs `2×`)
//! deterministic sizing ablation on `1 MHz SS -40 °C 1×` even ripple across
//! `MODEL_SETS` (`150`) and `MODEL_SETS_10` (`300`) runs, delegating directly
//! to [`crate::bank_corner_signoff_model::fast_model_run_even_mode_area`].

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::bank::Cx;
use crate::bank_anchor::share_stats;
use crate::bank_corner_beol_lut::MODEL_SETS_10;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, design_for_tau, model_cases, model_seed,
    turned_law,
};
use crate::bank_corner_signoff_model::{FastTables, fast_model_run_even_mode_area};
use crate::bank_margins as ms;
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::StrobeMode;
use crate::bank_slow_run::Case;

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
    let tab = FastTables::new(&d, &d);
    let v_dc_nom = 0.5 * d.pick.vdd;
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
                        let cy = fast_model_run_even_mode_area(
                            &tab,
                            (&d, tau_c),
                            (&d, tau_c),
                            &c,
                            (&LOOP, &l, &sc),
                            (RELOCK_CYCLES, sd),
                            Some(ev),
                            StrobeMode::Antipodal,
                            area,
                        );
                        let tail_slice = &cy[cy.len().saturating_sub(TAIL_CYCLES)..];
                        let max_dc = tail_slice
                            .iter()
                            .map(|y| (y.v[0].re - v_dc_nom).abs())
                            .fold(0.0f64, f64::max);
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

#[cfg(test)]
mod tests {
    use crate::bank_corner_antipodal_pins::{PINNED_ANTIPODAL_MODEL, PINNED_DC_AREA_ABLATION};

    #[test]
    fn pinned_dc_area_2x_matches_part1_antipodal_model_row() {
        let row_2x = PINNED_DC_AREA_ABLATION[1];
        let part1_1m_ss40_1x_tt = PINNED_ANTIPODAL_MODEL[2].0[1];
        assert_eq!(row_2x.0, 2);
        assert_eq!(row_2x.1, part1_1m_ss40_1x_tt.0);
        assert_eq!(row_2x.2, part1_1m_ss40_1x_tt.3);
    }
}
