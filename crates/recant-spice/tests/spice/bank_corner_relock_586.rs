//! Issue #1537 (Refs #586): PVT corner steady harmonic margins, corner 8-phase
//! block admissibility, and corner stage `τ(cond)` + slow-loop relock/hold
//! (`SS`/`FF` × `{−40, 125 °C}`) on `10 MHz SRAM 0.70 V` and `1 MHz SRAM 0.60 V`.

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    bank_anchor as ba,
    bank_corner_g::BOUNDING_CORNERS,
    bank_corner_margins_pins as mp,
    bank_corner_real_trap::EXTREME_CORNERS,
    bank_corner_relock::{UNSEEN_SEEDS, bounding_cases},
    bank_corner_relock_pins as rp,
    bank_corner_relock_run::live_relock_matrix,
    bank_trace::Stage,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_block::{CornerBlockRow, run_corner_block_admissibility},
    bank_corner_margins::{CornerMarginRow, LABELS, fmt_set, run_corner_margins},
    bank_corner_relock::{corner_device, design_for_tau, measure_corner_taus, sweep_corner_model},
    bank_corner_relock_run::run_live_relock_cases,
    bank_margins as ms, ngspice,
    ngspice_budget::{Ledger, check as check_budget},
};
#[cfg(feature = "opt-in")]
use std::path::{Path, PathBuf};

#[cfg(feature = "opt-in")]
const STORE_VAR: &str = "RECANT_CORNER_RELOCK_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

#[cfg(feature = "opt-in")]
fn csets_from_rows(mrows: &[Vec<CornerMarginRow>; 2]) -> [[ms::Set; 4]; 2] {
    [
        std::array::from_fn(|ci| mrows[0][ci].set),
        std::array::from_fn(|ci| mrows[1][ci].set),
    ]
}

#[cfg(feature = "opt-in")]
fn verify_part1(root: &Path, ledger: &Ledger) -> [Vec<CornerMarginRow>; 2] {
    let rows = run_corner_margins(root, ledger, true);
    for (pick, rvec) in rows.iter().enumerate() {
        let tt = if pick == 0 {
            ms::SRAM_070
        } else {
            ms::SRAM_060
        };
        eprintln!(
            "=== {} #1537 Part 1 summary (TT baseline: 2deg={:.4}pt set=[{}] jt={:.3}x ev_bdg={:.2}x) ===",
            LABELS[pick],
            recant_spice::steady_margins::COST[pick],
            fmt_set(&tt.set),
            tt.worst,
            tt.even,
        );
        for r in rvec {
            eprintln!(
                "  | {} {:>5.1}C | nom_ok={} used={:.4} | 2deg={:+.6}pt (-2deg={:+.6}pt) | [{}] | scr={:.4}x{:?} 3200={:.4}x{:?} | ev_ph={} scr={:.4}x 3200={:.4}x |",
                r.cond.corner,
                r.cond.temp,
                r.nom_functional,
                r.nom_used,
                100.0 * r.two_deg_cost,
                100.0 * r.neg_two_deg_cost,
                fmt_set(&r.set),
                r.joint_screen_x,
                r.joint_screen_pat,
                r.joint_confirm_x,
                r.joint_confirm_pat,
                r.even_worst_ph,
                r.even_screen_x,
                r.even_cost_x,
            );
        }
    }
    rows
}

#[cfg(feature = "opt-in")]
fn verify_part2(
    root: &Path,
    csets: &[[ms::Set; 4]; 2],
    ledger: &Ledger,
) -> [Vec<CornerBlockRow>; 2] {
    let rows = run_corner_block_admissibility(root, csets, ledger, true);
    for (pick, rvec) in rows.iter().enumerate() {
        eprintln!(
            "=== {} #1537 Part 2 block admissibility (after_waves=1, ramp/40, Random) ===",
            LABELS[pick]
        );
        for r in rvec {
            eprintln!(
                "  | {} {:>5.1}C | diff={} | nom(ok={} u={:.4} d0={:.8e} k0={:.6}pt) | jTT(ok={} u={:.4} k={:.6}pt G={:.6?}) | jCor(ok={} u={:.4} k={:.6}pt G={:.6?}) | ev(ok={} u={:.4} k={:.6}pt G={:.6?}) |",
                r.cond.corner,
                r.cond.temp,
                r.corner_set_differs,
                r.nominal.functional,
                r.nominal.used,
                r.nominal.del_j,
                r.nominal.kept_pt,
                r.joint_tt.functional,
                r.joint_tt.used,
                r.joint_tt.kept_pt,
                r.joint_tt.g_rel,
                r.joint_corner.functional,
                r.joint_corner.used,
                r.joint_corner.kept_pt,
                r.joint_corner.g_rel,
                r.evens.functional,
                r.evens.used,
                r.evens.kept_pt,
                r.evens.g_rel,
            );
        }
    }
    rows
}

#[cfg(feature = "opt-in")]
fn verify_part3ab(
    root: &Path,
    csets: &[[ms::Set; 4]; 2],
) -> [[recant_spice::bank_corner_relock::CornerTau; 5]; 2] {
    let taus = measure_corner_taus(root).unwrap();
    rp::assert_part3a_taus(&taus);
    let stage_data = Stage::of_data().unwrap();
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    eprintln!(
        "=== #1537 Part 3A live BSIM-CMG tgate corner tau (C_stage={:.6e} F, LVT TT data tau={:.3} ps) ===",
        stage_data.c,
        stage_data.tau * 1e12,
    );
    for pick in 0..2 {
        eprintln!("--- {} ---", LABELS[pick]);
        for t in &taus[pick] {
            eprintln!(
                "  | {} {:>5.1}C | R_min={:.2} R_mid={:.2} R_max={:.2} ohm @Vin={:.2}V | tau={:.4} ps ({:.3}x TT_sram, {:.3}x LVT_data) |",
                t.cond.corner,
                t.cond.temp,
                t.r_on_min_ohm,
                t.r_on_mid_ohm,
                t.r_on_max_ohm,
                t.v_in_worst_v,
                t.tau_s * 1e12,
                t.tau_s / taus[pick][0].tau_s,
                t.tau_s / stage_data.tau,
            );
        }
    }
    eprintln!(
        "=== #1537 Part 3B deterministic envelope-model sweep (150 runs/corner = 600/pick) ==="
    );
    for pick in 0..2 {
        let tau_sram_tt = taus[pick][0].tau_s;
        let d_sram_tt = design_for_tau(pick, tau_sram_tt);
        let d_lvt_tt = design_for_tau(pick, stage_data.tau);
        eprintln!("--- {} ---", LABELS[pick]);
        let (tt_sram, _) = sweep_corner_model(
            (&d_sram_tt, tau_sram_tt),
            (&d_sram_tt, tau_sram_tt),
            &tt_devs[pick],
            &tt_devs[pick],
            12,
        );
        rp::assert_part3b_tt_base(pick, 0, tt_sram);
        let (tt_lvt, _) = sweep_corner_model(
            (&d_lvt_tt, stage_data.tau),
            (&d_lvt_tt, stage_data.tau),
            &tt_devs[pick],
            &tt_devs[pick],
            12,
        );
        rp::assert_part3b_tt_base(pick, 1, tt_lvt);
        for (tag, s) in [("sramTT-base", tt_sram), ("lvtTT-base", tt_lvt)] {
            eprintln!(
                "  | TT  25.0C | {:<13} | TT: hold={:3}/150 rel={:3}/150 long={:4} min={:4} max_s={:.4} b1={:5} |",
                tag,
                s.hold_ok,
                s.relock_ok,
                s.longest_out,
                s.min_within,
                s.max_share,
                s.band_1st_fails,
            );
        }
        for (ci, &cond) in EXTREME_CORNERS.iter().enumerate() {
            let tau_c = taus[pick][ci + 1].tau_s;
            let d_c = design_for_tau(pick, tau_c);
            let cdev = corner_device(pick, csets[pick][ci]);
            let modes = [
                (
                    "matched",
                    sweep_corner_model((&d_c, tau_c), (&d_c, tau_c), &tt_devs[pick], &cdev, 12),
                ),
                (
                    "sramTT-vs-cor",
                    sweep_corner_model(
                        (&d_sram_tt, tau_sram_tt),
                        (&d_sram_tt, tau_c),
                        &tt_devs[pick],
                        &cdev,
                        12,
                    ),
                ),
                (
                    "lvtTT-vs-cor",
                    sweep_corner_model(
                        (&d_lvt_tt, stage_data.tau),
                        (&d_lvt_tt, tau_c),
                        &tt_devs[pick],
                        &cdev,
                        12,
                    ),
                ),
            ];
            for (mi, (tag, (a, b))) in modes.into_iter().enumerate() {
                rp::assert_part3b_corner(pick, ci, mi, a, b);
                eprintln!(
                    "  | {} {:>5.1}C | {:<13} | TT: hold={:3}/150 rel={:3}/150 long={:4} min={:4} max_s={:.4} b1={:5} | COR: hold={:3}/150 rel={:3}/150 long={:4} min={:4} max_s={:.4} b1={:5} |",
                    cond.corner,
                    cond.temp,
                    tag,
                    a.hold_ok,
                    a.relock_ok,
                    a.longest_out,
                    a.min_within,
                    a.max_share,
                    a.band_1st_fails,
                    b.hold_ok,
                    b.relock_ok,
                    b.longest_out,
                    b.min_within,
                    b.max_share,
                    b.band_1st_fails,
                );
            }
        }
    }
    taus
}

#[cfg(feature = "opt-in")]
fn verify_part3c(
    root: &Path,
    taus: &[[recant_spice::bank_corner_relock::CornerTau; 5]; 2],
    csets: &[[ms::Set; 4]; 2],
) {
    let specs = live_relock_matrix();
    assert_eq!(specs.len(), 32);
    let res = run_live_relock_cases(root, taus, csets, &specs, 4).unwrap();
    rp::assert_part3c_results(&res);
    eprintln!("=== #1537 Part 3C live ngspice 45.2 slow-loop summary (32 runs, 6144 cycles) ===");
    for (idx, r) in res.iter().enumerate() {
        let cond = EXTREME_CORNERS[r.spec.corner_idx];
        eprintln!(
            "  | {:02} | {} | {} {:>5.1}C | {:<11} | {:<17} ff={:+.2} s{} | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={:4}) | COR=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={:4}) |",
            idx,
            LABELS[r.spec.pick],
            cond.corner,
            cond.temp,
            r.spec.mode.tag(),
            r.spec.case.name,
            r.spec.ff_err,
            r.spec.seed_idx,
            r.held,
            r.tt.0,
            r.tt.1,
            r.tt.2,
            r.tt.3,
            r.tt.4,
            r.corner.0,
            r.corner.1,
            r.corner.2,
            r.corner.3,
            r.corner.4,
        );
    }
}

#[test]
fn bank_corner_relock_586_unit_invariants() {
    assert_eq!(EXTREME_CORNERS.len(), 4);
    assert_eq!(BOUNDING_CORNERS.len(), 5);
    assert_eq!(UNSEEN_SEEDS, [15, 16, 17]);
    assert_eq!(bounding_cases().len(), 3);
    assert_eq!(live_relock_matrix().len(), 32);
    assert_eq!(ba::PRIMARY_JOINT_SHARE, 0.15);
    assert_eq!(ba::FROZEN_EVEN_BUDGET, [0.50, 0.45]);
    assert_eq!(mp::PINNED_CORNER_SETS[0].len(), 4);
    assert_eq!(mp::PINNED_CORNER_SETS[1].len(), 4);
    assert_eq!(rp::PINNED_LIVE_RELOCK.len(), 32);
    let stage = Stage::of_data().unwrap();
    assert!(stage.c > 0.9e-15 && stage.c < 1.2e-15);
    assert!(stage.tau > 5e-12 && stage.tau < 15e-12);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_relock_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    let mrows = verify_part1(&root, &ledger);
    let csets = csets_from_rows(&mrows);
    verify_part2(&root, &csets, &ledger);
    let taus = verify_part3ab(&root, &csets);
    verify_part3c(&root, &taus, &csets);
    let (peaks, bad) = check_budget(&ledger);
    assert!(bad.is_empty(), "replay budget violations: {bad:?}");
    assert_eq!(
        peaks.len(),
        0,
        "0-ngspice store replay simulated {} ledger entries",
        peaks.len()
    );
    let calls = ngspice::audit().0 - audit0;
    assert_eq!(
        calls, 0,
        "0-ngspice store replay invoked ngspice {calls} times"
    );
    finish_audit("bank_corner_relock_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1537 Part 1 steady corner harmonic margins)"]
fn corner_steady_harmonic_margins() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    verify_part1(&root, &ledger);
    finish_audit("corner_steady_harmonic_margins", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1537 Part 2 corner 8-phase block admissibility)"]
fn corner_block_admissibility() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let mrows = run_corner_margins(&root, &ledger, true);
    let csets = csets_from_rows(&mrows);
    verify_part2(&root, &csets, &ledger);
    finish_audit("corner_block_admissibility", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1537 Part 3 corner tau and envelope model sweeps)"]
fn corner_tau_and_model_sweeps() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let mrows = run_corner_margins(&root, &ledger, true);
    let csets = csets_from_rows(&mrows);
    verify_part3ab(&root, &csets);
    finish_audit("corner_tau_and_model_sweeps", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1537 Part 3 live ngspice slow-loop validation)"]
fn corner_slow_loop_live_validation() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let mrows = run_corner_margins(&root, &ledger, true);
    let csets = csets_from_rows(&mrows);
    let taus = measure_corner_taus(&root).unwrap();
    rp::assert_part3a_taus(&taus);
    verify_part3c(&root, &taus, &csets);
    finish_audit("corner_slow_loop_live_validation", &ledger, audit0);
}
