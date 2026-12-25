//! Issue #1731 (Refs #586): Close all three actionable PVT corner sign-off
//! residuals from #1625:
//! - Part 1: Antipodal odd-harmonic strobing + `2×`-area 8-point-mean DC
//!   comparator (`CORNER_EVEN_POLICY` `0/7 -> 7/7`, `FROZEN_EVEN_BUDGET` intact).
//! - Part 2: `1 MHz` derated `d286p` `k3` closure (`SCHED_060_DERATED` +
//!   Pelgrom-matched `LOOP_SIG05_PELGROM`, `14` live `ngspice 45.2` runs).
//! - Part 3: `FF 125 °C` upper `+Δτ/τ` ceiling resolution (`4` live boundary runs).

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    bank_anchor as ba, bank_card_key as bck,
    bank_corner_antipodal::worst_even_phasors_pinned,
    bank_corner_derated_tune::{
        DERATED_STAGE_AB_GRID, GUARDED_060_DERATED, LOOP_SIG05_PELGROM, SCHED_060_DERATED,
        WEIGHTS_060_DERATED, chopped_comp_gain_per_mv, derated_corner_specs,
        live_derated_tune_matrix,
    },
    bank_corner_even_policy::{CORNER_EVEN_POLICY, scale_phasors},
    bank_corner_ff_ceiling::{
        FF_CEIL_GRID_1M, FF_CEIL_GRID_10M, FF_CEIL_LIVE_BOUNDS, live_ff_ceiling_matrix,
        omega9_tau_metrics,
    },
    bank_corner_hot::{LOOP_SIG05, design_at, loop_energy_trade},
    bank_corner_real_trap::EXTREME_CORNERS,
    bank_corner_relock::{LOOP, design_for_tau, model_seed, turned_law},
    bank_corner_signoff_model::{FastTables, fast_model_run_even_mode},
    bank_cosim as bc,
    bank_slow::{DC_COMP_AREA, STROBES, StrobeMode},
    bank_slow_cost::COST,
    bank_slow_run::{CASES, Plant},
    bank_slow_segment as seg, lal2_prefix as px,
    vdd_flavor::Cond,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_antipodal::{
        antipodal_energy_trades, evaluate_antipodal_policy, measure_dc_rectification_contrast,
        run_antipodal_even_model_sweeps, run_antipodal_tt_regression, run_live_even_slow_antipodal,
    },
    bank_corner_antipodal_dc::run_1m_ss40_dc_area_ablation,
    bank_corner_antipodal_pins::{
        assert_part1_antipodal_model, assert_part1_dc_area_ablation, assert_part1_dc_contrast,
        assert_part1_energy, assert_part1_live_antipodal, assert_part1_policy_7of7,
    },
    bank_corner_derated_pins::{assert_part2_deterministic, assert_part2_live_derated},
    bank_corner_derated_tune::{
        run_derated_winner_checks, run_live_derated_tune_cases, run_stage_ab_sweep,
    },
    bank_corner_even_slow_run::live_even_slow_matrix,
    bank_corner_ff_ceiling::{run_live_ff_ceiling_cases, sweep_ff125_upper_ratios},
    bank_corner_ff_ceiling_pins::{assert_part3_ff_ceiling_model, assert_part3_live_ff_ceiling},
    bank_corner_hot_signoff::true_k3_corner_sets,
    bank_corner_margins_pins::PINNED_CORNER_SETS,
    bank_corner_relock::measure_corner_taus,
    bank_corner_relock_pins::assert_part3a_taus,
    ngspice,
    ngspice_budget::{Ledger, check as check_budget},
};
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

#[cfg(feature = "opt-in")]
const STORE_VAR: &str = "RECANT_CORNER_RESIDUALS_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

#[cfg(feature = "opt-in")]
fn run_part1(root: &Path) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let worst_ev = worst_even_phasors_pinned();
    let true_sets = true_k3_corner_sets();
    assert_part1_dc_contrast(&measure_dc_rectification_contrast(&taus, &worst_ev));
    assert_part1_energy(&antipodal_energy_trades(&taus));
    assert_part1_dc_area_ablation(&run_1m_ss40_dc_area_ablation(&taus, &worst_ev, 12));
    let mod_rows = run_antipodal_even_model_sweeps(&taus, &true_sets, &worst_ev, 12);
    let tt_reg = run_antipodal_tt_regression(&taus, 12);
    assert_part1_antipodal_model(&mod_rows, &tt_reg);
    let specs = live_even_slow_matrix();
    assert_eq!(specs.len(), 6);
    let live = run_live_even_slow_antipodal(root, &taus, &true_sets, &worst_ev, &specs, 8).unwrap();
    assert_part1_live_antipodal(&live);
    let verdicts = evaluate_antipodal_policy(&mod_rows, &live);
    assert_part1_policy_7of7(&verdicts);
}

#[cfg(feature = "opt-in")]
fn run_part2(root: &Path) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let tau_tt = taus[1][0].tau_s;
    let (sa, sb) = run_stage_ab_sweep(tau_tt, 12);
    let wc = run_derated_winner_checks(tau_tt, 12);
    assert_part2_deterministic(&sa, &sb, &wc);
    let specs = live_derated_tune_matrix();
    assert_eq!(specs.len(), 14);
    let live = run_live_derated_tune_cases(root, &taus, &specs, 8).unwrap();
    assert_part2_live_derated(&live);
}

#[cfg(feature = "opt-in")]
fn run_part3(root: &Path) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let r10 = sweep_ff125_upper_ratios(0, &taus, &PINNED_CORNER_SETS, &FF_CEIL_GRID_10M, 12);
    let r1 = sweep_ff125_upper_ratios(1, &taus, &PINNED_CORNER_SETS, &FF_CEIL_GRID_1M, 12);
    assert_part3_ff_ceiling_model(&r10, &r1);
    let specs = live_ff_ceiling_matrix();
    assert_eq!(specs.len(), 4);
    let live = run_live_ff_ceiling_cases(root, &taus, &PINNED_CORNER_SETS, &specs, 4).unwrap();
    assert_part3_live_ff_ceiling(&live);
}

#[test]
fn bank_corner_residuals_586_unit_invariants() {
    assert_eq!(DC_COMP_AREA, 2);
    assert_eq!(
        CORNER_EVEN_POLICY.tt_frozen_cell_budget,
        ba::FROZEN_EVEN_BUDGET
    );
    assert_eq!(DERATED_STAGE_AB_GRID.len(), 8);
    assert_eq!(derated_corner_specs().len(), 4);
    assert_eq!(live_derated_tune_matrix().len(), 14);
    assert_eq!(FF_CEIL_GRID_10M.len(), 14);
    assert_eq!(FF_CEIL_GRID_1M.len(), 17);
    assert_eq!(live_ff_ceiling_matrix().len(), 4);
    assert_eq!(FF_CEIL_LIVE_BOUNDS, [(3.1, 5.0), (8.75, 15.0)]);
    // Unified schedule keeps GUARDED_060's window/on/scale and matches grid[7].
    assert_eq!(
        (
            GUARDED_060_DERATED.on,
            GUARDED_060_DERATED.off,
            GUARDED_060_DERATED.scale
        ),
        (0.25, 1.0, 0.1875)
    );
    assert_eq!(WEIGHTS_060_DERATED, [1.5, 0.15, 0.4, 0.5, 0.5]);
    assert_eq!(DERATED_STAGE_AB_GRID[7].schedule(), SCHED_060_DERATED);
    // Pelgrom-matched comparator halves V_os (4x area) at identical sigma = 0.5 mV energy
    // (checked via loop_energy_trade) and restores exp(1.5) = 4.4817x small-signal gain.
    let g_ratio = chopped_comp_gain_per_mv(LOOP_SIG05_PELGROM.offset, LOOP_SIG05_PELGROM.noise)
        / chopped_comp_gain_per_mv(LOOP_SIG05.offset, LOOP_SIG05.noise);
    assert!((g_ratio - 1.5f64.exp()).abs() < 1e-12);
    assert_eq!(LOOP_SIG05_PELGROM.offset, 0.5 * LOOP_SIG05.offset);
    assert_eq!(
        (LOOP_SIG05_PELGROM.noise, LOOP_SIG05_PELGROM.m),
        (LOOP_SIG05.noise, LOOP_SIG05.m)
    );
    let d1 = design_for_tau(1, 192.8237e-12);
    assert_eq!(
        loop_energy_trade(&d1, LOOP_SIG05_PELGROM.noise, LOOP_SIG05_PELGROM.m),
        loop_energy_trade(&d1, LOOP_SIG05.noise, LOOP_SIG05.m)
    );
    let (se_lo, se_hi) = COST.per_cycle_mode(&LOOP, StrobeMode::SingleEnded);
    let (ap_lo, ap_hi) = COST.per_cycle_mode(&LOOP, StrobeMode::Antipodal);
    assert!(((ap_lo - se_lo) / (STROBES as f64 * COST.comparison.0) - 0.25).abs() < 1e-12);
    assert!(((ap_hi - se_hi) / (STROBES as f64 * COST.comparison.1) - 0.25).abs() < 1e-12);
    // Antipodal mode leaves odd harmonics and DC identical under 1x/2x worst-rail even ripple.
    let d0 = design_for_tau(0, 47.8648e-12);
    let tab = FastTables::new(&d0, &d0);
    let law = turned_law(0.25);
    let sd = model_seed("model426", CASES[2].name, 0);
    let ev1 = worst_even_phasors_pinned()[0][0];
    let c0 = fast_model_run_even_mode(
        &tab,
        (&d0, 153.4116e-12),
        (&d0, 153.4116e-12),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_DERATED),
        (512, sd),
        None,
        StrobeMode::Antipodal,
    );
    let c2 = fast_model_run_even_mode(
        &tab,
        (&d0, 153.4116e-12),
        (&d0, 153.4116e-12),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_DERATED),
        (512, sd),
        Some(scale_phasors(ev1, 2.0)),
        StrobeMode::Antipodal,
    );
    for (a, b) in c0.iter().zip(&c2) {
        assert_eq!(a.v[0], b.v[0]);
        for k in [1usize, 3, 5, 7, 9] {
            assert_eq!(a.v[k], b.v[k]);
        }
    }
    let (w9, w9_sq, dw9_sq) = omega9_tau_metrics(10e6, 21.3152e-12, 21.3152e-12 * 5.0);
    assert!((w9_sq - w9 * w9).abs() < 1e-15 && dw9_sq > 0.0 && dw9_sq < w9_sq);
}

#[test]
fn bank_corner_residuals_586_store_keys_distinct() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-residuals-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tools_for = |c: &str| {
        let card = format!("* stand-in 7nm_{c}_160803.pm\n.model nmos_sram nmos level=72 c={c}\n");
        bck::sample_tools(&dir, c, &card, b"stand-in osdi")
    };
    let seg_key = |tl: &recant_spice::deck::Tools,
                   cond: Cond,
                   d_plant: &recant_spice::bank::Design,
                   tau_plant: f64,
                   vdd: f64,
                   pick: usize,
                   drive: &bc::Drive,
                   even: Option<[recant_spice::bank::Cx; 3]>| {
        let model = bck::model_text(tl).unwrap();
        let timing = bc::timing(&px::Pick {
            vdd,
            ..px::PICKS[pick]
        });
        let p = Plant {
            tools: tl,
            temp: cond.temp,
            design: d_plant,
            timing: &timing,
            ph: bc::PHASE,
            tau: tau_plant,
        };
        let dk = seg::segment_deck_with_even(&p, &CASES[2], drive, None, even);
        seg::card_stored(&p, &CASES[2], &dk, &model, &dir)
    };
    let tl_ss = tools_for("SS");
    let tl_ff = tools_for("FF");
    let tl_tt = tools_for("TT");
    let law = turned_law(0.25);
    let d_tt0 = design_for_tau(0, 47.8648e-12);
    let d_tt1 = design_for_tau(1, 192.8237e-12);
    let mut keys = BTreeSet::new();
    // Part 2: all 4 derated corners + TT 25 C produce distinct segment keys.
    for sp in derated_corner_specs() {
        let tl = if sp.cond.corner == "SS" {
            &tl_ss
        } else {
            &tl_ff
        };
        let d = if (sp.vdd - 0.60).abs() < 1e-9 {
            d_tt1.clone()
        } else {
            design_at(sp.label, 1e6, sp.vdd, 192.8237e-12)
        };
        let dr = law.start(&d, sp.tau_ps * 1e-12, &CASES[2]);
        assert!(keys.insert(seg_key(
            tl,
            sp.cond,
            &d,
            sp.tau_ps * 1e-12,
            sp.vdd,
            1,
            &dr,
            None
        )));
    }
    let dr_tt = law.start(&d_tt1, 192.8237e-12, &CASES[2]);
    assert!(keys.insert(seg_key(
        &tl_tt,
        Cond {
            corner: "TT",
            temp: 25.0,
        },
        &d_tt1,
        192.8237e-12,
        0.60,
        1,
        &dr_tt,
        None
    )));
    // Part 3: all 4 FF 125 C boundary ratios produce distinct segment keys.
    for (pick, d, tau_ff, bounds) in [
        (0usize, &d_tt0, 21.3152e-12, FF_CEIL_LIVE_BOUNDS[0]),
        (1usize, &d_tt1, 43.1437e-12, FF_CEIL_LIVE_BOUNDS[1]),
    ] {
        for r in [bounds.0, bounds.1] {
            let dr = law.start(d, tau_ff * r, &CASES[2]);
            assert!(keys.insert(seg_key(
                &tl_ff,
                EXTREME_CORNERS[3],
                d,
                tau_ff,
                px::PICKS[pick].vdd,
                pick,
                &dr,
                None
            )));
        }
    }
    assert_eq!(keys.len(), 9);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_residuals_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    run_part1(&root);
    run_part2(&root);
    run_part3(&root);
    let (peaks, bad) = check_budget(&ledger);
    assert!(bad.is_empty(), "replay budget violations: {bad:?}");
    assert_eq!(
        peaks.len(),
        0,
        "0-ngspice replay simulated {} ledger entries",
        peaks.len()
    );
    let calls = ngspice::audit().0 - audit0;
    assert_eq!(calls, 0, "0-ngspice replay invoked ngspice {calls} times");
    finish_audit("bank_corner_residuals_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1731 Part 1 antipodal odd-harmonic strobing)"]
fn corner_residuals_part1_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part1(&root);
    finish_audit("corner_residuals_part1_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1731 Part 2 1 MHz derated k3 closure)"]
fn corner_residuals_part2_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part2(&root);
    finish_audit("corner_residuals_part2_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1731 Part 3 FF 125 C upper tau ceiling)"]
fn corner_residuals_part3_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part3(&root);
    finish_audit("corner_residuals_part3_live", &ledger, audit0);
}
