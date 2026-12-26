//! Issue #1601 (Refs #586): PVT corner sign-off — Part 1 (corner even-trap
//! 8-phase cancellation physics, multi-seed block admissibility, slow-loop
//! even-ripple immunity, non-breaking `CornerEvenPolicy`), Part 2 (real-`C_stage`
//! + `±15%` BEOL `τ` LUT closure), and Part 3 (`125 °C` hot closure completion).

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    asap7::Flavor,
    bank::Cx,
    bank_anchor as ba, bank_card_key as bck,
    bank_corner_beol_lut::{BeolState, LutSpec},
    bank_corner_beol_lut_run::live_beol_matrix,
    bank_corner_even_policy::{CORNER_EVEN_POLICY, antipodal_odd_sample, scale_phasors},
    bank_corner_even_signoff::MULTI_SEED_EVEN_SPECS,
    bank_corner_even_signoff_pins::pinned_worst_even_cx,
    bank_corner_even_slow_run::live_even_slow_matrix,
    bank_corner_hot::{K3_SUBPCT_PROBES, LOOP_SIG05, SCHED_060_HOT, design_at},
    bank_corner_hot_signoff::{DERATED_SS_SPECS, OFFSET_GRID_V, SIGMA_ABL_V, true_k3_corner_sets},
    bank_corner_hot_signoff_run::live_hot_signoff_matrix,
    bank_corner_margins::FINE_STEP,
    bank_corner_real_trap::EXTREME_CORNERS,
    bank_corner_relock::{LOOP, design_for_tau, model_seed, turned_law},
    bank_corner_signoff_model::{FastTables, fast_model_run_even},
    bank_corner_trim::LogTauLut,
    bank_cosim as bc,
    bank_margin::{Error, RAMPS},
    bank_slow::Slow,
    bank_slow_run::{CASES, Plant},
    bank_slow_segment as seg, lal2_prefix as px,
    lal2_sweep::CELL,
    steady_key, steady_margins as sm,
    vdd_flavor::Cond,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_beol_lut_pins::{assert_part2_live_beol, verify_part2_deterministic},
    bank_corner_beol_lut_run::run_live_beol_cases,
    bank_corner_even_policy::{CornerEvenEvidence, check_corner_even_admissible},
    bank_corner_even_signoff::{extract_worst_even_phasors, run_even_cancellation_and_multiseed},
    bank_corner_even_signoff_pins::{
        assert_part1_cancel, assert_part1_live_even_slow, assert_part1_multiseed,
        assert_part1_ripple_model,
    },
    bank_corner_even_slow_run::{run_even_ripple_model_sweeps, run_live_even_slow_cases},
    bank_corner_evens::measure_corner_c_stage,
    bank_corner_evens_pins::assert_part3a_c_stage,
    bank_corner_hot_signoff_pins::{
        assert_part3_live_hot, assert_part3_ss_derated, verify_part3_deterministic,
    },
    bank_corner_hot_signoff_run::{run_live_hot_signoff_cases, run_ss_1mhz_derating},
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
const STORE_VAR: &str = "RECANT_CORNER_SIGNOFF_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

#[cfg(feature = "opt-in")]
fn run_part1(root: &Path, ledger: &Ledger) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let (cancels, mseeds) = run_even_cancellation_and_multiseed(root, ledger).unwrap();
    assert_part1_cancel(&cancels);
    assert_part1_multiseed(&mseeds);
    let worst_ev = extract_worst_even_phasors(&cancels);
    let true_sets = true_k3_corner_sets();
    let specs = live_even_slow_matrix();
    assert_eq!(specs.len(), 6);
    let live = run_live_even_slow_cases(root, &taus, &true_sets, &worst_ev, &specs, 6).unwrap();
    assert_part1_live_even_slow(&live);
    let mod_rows = run_even_ripple_model_sweeps(&taus, &true_sets, &worst_ev, 12);
    assert_part1_ripple_model(&mod_rows);
    for m in &mseeds {
        let seeds: Vec<(bool, [[f64; 2]; 2])> =
            m.seeds.iter().map(|s| (s.functional, s.g_rel)).collect();
        // Conservative bounding-corner proxy: pair cold vectors (SS/FF -40 C)
        // with bounding cold SS -40 C trimmed Code(169) slow-loop ripple and hot
        // vectors (SS/FF 125 C, including leaky Code(0)) with bounding hot
        // FF 125 C trimmed Code(169) ripple, plus pick-max 1x steady-tail error.
        let bound_ci = if m.corner_idx.is_multiple_of(2) { 0 } else { 3 };
        let mr = mod_rows
            .iter()
            .find(|r| r.pick == m.pick && r.corner_idx == bound_ci)
            .unwrap();
        let max_trk = live
            .iter()
            .filter(|r| r.spec.pick == m.pick && (r.spec.scale - 1.0).abs() < 1e-9)
            .flat_map(|r| r.tail_track_err)
            .fold(0.0f64, f64::max);
        let ev = CornerEvenEvidence {
            block_seeds: &seeds,
            slow_hold_0x: mr.tt[0].hold_ok,
            slow_hold_1x: mr.tt[1].hold_ok,
            slow_b1_1x: mr.tt[1].band_1st_fails,
            live_ripple_track_err: max_trk,
        };
        let v = check_corner_even_admissible(&CORNER_EVEN_POLICY, &ev);
        assert!(
            v.block_g_ok && v.ripple_fidelity_ok && !v.slow_loop_immune && !v.admissible,
            "unexpected Part 1 policy verdict: {v:?}"
        );
    }
}

#[cfg(feature = "opt-in")]
fn run_part2(root: &Path) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let cstage = measure_corner_c_stage(root, &taus).unwrap();
    assert_part3a_c_stage(&cstage);
    let specs = live_beol_matrix();
    assert_eq!(specs.len(), 9);
    let live = run_live_beol_cases(root, &taus, &cstage, &PINNED_CORNER_SETS, &specs, 6).unwrap();
    assert_part2_live_beol(&live);
    verify_part2_deterministic(&taus, &cstage, 12);
}

#[cfg(feature = "opt-in")]
fn run_part3(root: &Path, ledger: &Ledger) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let cstage = measure_corner_c_stage(root, &taus).unwrap();
    assert_part3a_c_stage(&cstage);
    let ss_der = run_ss_1mhz_derating(root, &taus, ledger).unwrap();
    assert_part3_ss_derated(&ss_der);
    let specs = live_hot_signoff_matrix();
    assert_eq!(specs.len(), 15);
    let live = run_live_hot_signoff_cases(root, &taus, &ss_der, &specs, 6).unwrap();
    assert_part3_live_hot(&live);
    verify_part3_deterministic(&taus, &cstage, 12);
}

#[test]
fn bank_corner_signoff_586_unit_invariants() {
    assert_eq!(MULTI_SEED_EVEN_SPECS.len(), 7);
    assert_eq!(live_even_slow_matrix().len(), 6);
    assert_eq!(live_beol_matrix().len(), 9);
    assert_eq!(live_hot_signoff_matrix().len(), 15);
    assert_eq!(DERATED_SS_SPECS.len(), 2);
    assert_eq!(OFFSET_GRID_V.len(), 5);
    assert_eq!(SIGMA_ABL_V.len(), 4);
    assert_eq!(
        CORNER_EVEN_POLICY.tt_frozen_cell_budget,
        ba::FROZEN_EVEN_BUDGET
    );
    let even = pinned_worst_even_cx()[0][0];
    let eval_wave = |th: f64, ev: &[Cx; 3]| -> f64 {
        let odd = 0.35 * th.cos() + 0.01 * (3.0 * th).cos() - 0.005 * (3.0 * th).sin();
        let ev_sum: f64 = ev
            .iter()
            .enumerate()
            .map(|(q, c)| {
                let k = (2 * (q + 1)) as f64;
                c.re * (k * th).cos() - c.im * (k * th).sin()
            })
            .sum();
        odd + ev_sum
    };
    let z3 = [Cx::new(0.0, 0.0); 3];
    for step in 0..8 {
        let th = std::f64::consts::TAU * (step as f64) / 8.0;
        let th_pi = th + std::f64::consts::PI;
        let clean = antipodal_odd_sample(eval_wave(th, &z3), eval_wave(th_pi, &z3));
        let dirty = antipodal_odd_sample(eval_wave(th, &even), eval_wave(th_pi, &even));
        assert!((clean - dirty).abs() < 1e-12);
    }
    let true_sets = true_k3_corner_sets();
    assert!((true_sets[0][1][0].2 - 0.007).abs() < 1e-12);
    assert!((true_sets[0][3][0].2 - 0.009).abs() < 1e-12);
    assert!((true_sets[1][1][0].2 - 0.002).abs() < 1e-12);
    assert!((true_sets[1][3][0].2 - 0.003).abs() < 1e-12);
    let lut3 = LogTauLut::new(3, 41.2e-12, 232.0e-12);
    let lut4 = LogTauLut::new(4, 41.2e-12, 232.0e-12);
    assert_eq!((lut3.entries(), lut4.entries()), (8, 16));
    assert!(lut4.worst_rel_bounds().1 < lut3.worst_rel_bounds().1);
    assert_eq!((BeolState::ALL.len(), LutSpec::ALL.len()), (3, 3));
}

#[test]
fn bank_corner_signoff_586_store_keys_distinct() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-signoff-keys-{}", std::process::id()));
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
                   even: Option<[Cx; 3]>| {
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
    let law = turned_law(0.25);
    let d_tt0 = design_for_tau(0, 47.86e-12);
    let d_tt1 = design_for_tau(1, 192.82e-12);
    let ev10_ss = pinned_worst_even_cx()[0][0];
    let ev10_ff = pinned_worst_even_cx()[0][1];
    let dr_ss = law.start(&d_tt0, 153.41e-12, &CASES[2]);
    let dr_ff = law.start(&d_tt0, 21.32e-12, &CASES[2]);
    let mut keys = BTreeSet::new();
    // Part 1: None vs 1x vs 2x even injection and SS vs FF produce distinct segment keys.
    for (i, k) in [
        seg_key(
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            &dr_ss,
            None,
        ),
        seg_key(
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            &dr_ss,
            Some(ev10_ss),
        ),
        seg_key(
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            &dr_ss,
            Some(scale_phasors(ev10_ss, 2.0)),
        ),
        seg_key(
            &tl_ff,
            EXTREME_CORNERS[3],
            &d_tt0,
            21.32e-12,
            0.70,
            0,
            &dr_ff,
            Some(ev10_ff),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(keys.insert(k), "dup even key {i}");
    }
    // Part 2: BEOL states × LUT tau_est produce distinct segment keys.
    for (bi, scale) in [0.90, 1.00, 1.10].into_iter().enumerate() {
        let tau_p = 43.14e-12 * scale;
        for (li, bits) in [(0usize, 3u32), (1, 3), (2, 4)] {
            let lo = if li == 0 { 43.14e-12 } else { 41.20e-12 };
            let hi = if li == 0 { 242.75e-12 } else { 232.00e-12 };
            let l = LogTauLut::new(bits, lo, hi);
            let (_, tau_e, _) = l.quantize(lo);
            let dr = law.start(&d_tt1, tau_e, &CASES[2]);
            assert!(
                keys.insert(seg_key(
                    &tl_ff,
                    EXTREME_CORNERS[3],
                    &d_tt1,
                    tau_p,
                    0.60,
                    1,
                    &dr,
                    None
                )),
                "dup beol key {bi} {li}"
            );
        }
    }
    // Part 3: SS derated operating points produce distinct steady_key entries.
    let mut skeys = BTreeSet::new();
    for &(_, corner, temp, vdd) in &DERATED_SS_SPECS {
        let tl = tools_for(corner);
        let b = bck::sample_bench(
            &dir,
            corner,
            Flavor::Sram,
            (corner, temp),
            (0.0003, -0.0081),
            &tl,
        );
        let bk = steady_key::bench_key(&b);
        let mdl = bck::model_text(b.tools()).unwrap();
        for &e in &K3_SUBPCT_PROBES {
            let t = sm::timing(vdd, (RAMPS[1], Some(Error::Amp(3, e))));
            assert!(skeys.insert(steady_key::key(
                &bk,
                (CELL, true),
                (&t, &t),
                FINE_STEP,
                &mdl
            )));
        }
    }
    assert_eq!(skeys.len(), DERATED_SS_SPECS.len() * K3_SUBPCT_PROBES.len());
    // Fast model runner distinguishes 0x vs 1x even ripple and offset=0 vs offset=1mV.
    let d_hot = design_at("1M-FF125", 1e6, 0.60, 192.82e-12);
    let tab = FastTables::new(&d_hot, &d_hot);
    let sd = model_seed("model453", CASES[2].name, 1);
    let sl0 = Slow {
        offset: 0.0,
        ..LOOP_SIG05
    };
    let r0 = fast_model_run_even(
        &tab,
        (&d_hot, 43.14e-12),
        (&d_hot, 43.14e-12),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_HOT),
        (3072, sd),
        None,
    );
    let r1 = fast_model_run_even(
        &tab,
        (&d_hot, 43.14e-12),
        (&d_hot, 43.14e-12),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_HOT),
        (3072, sd),
        Some(pinned_worst_even_cx()[1][1]),
    );
    let r2 = fast_model_run_even(
        &tab,
        (&d_hot, 43.14e-12),
        (&d_hot, 43.14e-12),
        &CASES[2],
        (&sl0, &law, &SCHED_060_HOT),
        (3072, sd),
        None,
    );
    assert_ne!(r0, r1);
    assert_ne!(r0, r2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_signoff_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    run_part1(&root, &ledger);
    run_part2(&root);
    run_part3(&root, &ledger);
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
    finish_audit("bank_corner_signoff_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1601 Part 1 corner even cancellation, multi-seed block, and slow-loop ripple)"]
fn corner_signoff_part1_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part1(&root, &ledger);
    finish_audit("corner_signoff_part1_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1601 Part 2 real-C_stage BEOL tau LUT closure)"]
fn corner_signoff_part2_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part2(&root);
    finish_audit("corner_signoff_part2_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1601 Part 3 hot 125 C true-k3, deadband ablation, and SS/FF 1 MHz derating)"]
fn corner_signoff_part3_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    run_part3(&root, &ledger);
    finish_audit("corner_signoff_part3_live", &ledger, audit0);
}
