//! Issue #1562 (Refs #586): PVT corner closure — Failure Mode 1 (`τ` trim,
//! log-spaced LUT, `10 MHz SS −40 °C` outlier closure), Failure Mode 2 (hot
//! `125 °C` sub-percent `k3` slopes, slow-loop floor/energy trade, `10 MHz`
//! recovery retune, `1 MHz` operating-point derating), and `#1550` modeling
//! disclosures (live corner `C_stage(cond)` + true corner-derived even-trap
//! vectors).

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    asap7::Flavor,
    bank_card_key as bck,
    bank_corner_evens::fixed_stage_metal_f,
    bank_corner_evens_pins as ep,
    bank_corner_g::BOUNDING_CORNERS,
    bank_corner_hot::{
        DERATED_1MHZ_SPECS, K3_SUBPCT_PROBES, LOOP_SIG05, SCHED_070_HOT, design_at, fit_k3_slope,
        live_hot_matrix, loop_energy_trade,
    },
    bank_corner_margins::FINE_STEP,
    bank_corner_real_trap::EXTREME_CORNERS,
    bank_corner_relock::{LOOP, design_for_tau, model_run_mismatched, model_seed, turned_law},
    bank_corner_trim::{LogTauLut, SCHED_070_ON25},
    bank_corner_trim_pins as tp,
    bank_corner_trim_run::live_trim_matrix,
    bank_cosim as bc,
    bank_cosim_deck::{self as deck, Rail},
    bank_cosim_wire as wire,
    bank_margin::{Error, RAMPS},
    bank_settle::{GUARDED_070, Schedule, WEIGHTS_070},
    bank_slow::Slow,
    bank_slow_run::{self as sr, CASES, Plant},
    bank_slow_segment as seg, bank_trap_corners as tco,
    devices::{Device as MosDev, Pair, Tg},
    lal2_prefix as px,
    lal2_sweep::CELL,
    steady_key, steady_margins as sm, tgate_cap,
    vdd_flavor::Cond,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_evens::{measure_corner_c_stage, run_corner_evens},
    bank_corner_hot_pins as hp,
    bank_corner_hot_run::{run_1mhz_derating, run_k3_subpct_slopes, run_live_hot_cases},
    bank_corner_margins_pins::PINNED_CORNER_SETS,
    bank_corner_relock::measure_corner_taus,
    bank_corner_relock_pins::assert_part3a_taus,
    bank_corner_trim_run::run_live_trim_cases,
    ngspice,
    ngspice_budget::{Ledger, check as check_budget},
};
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

#[cfg(feature = "opt-in")]
const STORE_VAR: &str = "RECANT_CORNER_CLOSURE_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

#[cfg(feature = "opt-in")]
fn verify_part1(root: &Path, check_det: bool) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    if check_det {
        tp::verify_part1_deterministic(&taus, 12);
    }
    let specs = live_trim_matrix();
    assert_eq!(specs.len(), 16);
    let res = run_live_trim_cases(root, &taus, &PINNED_CORNER_SETS, &specs, 4).unwrap();
    tp::assert_part1_live(&res);
}

#[cfg(feature = "opt-in")]
fn verify_part2(root: &Path, ledger: &Ledger, check_det: bool) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let slopes = run_k3_subpct_slopes(root).unwrap();
    hp::assert_part2a_slopes(&slopes);
    if check_det {
        hp::verify_part2b_deterministic(&taus, 12);
    }
    let derated = run_1mhz_derating(root, ledger).unwrap();
    hp::assert_part2c_derated(&derated);
    let specs = live_hot_matrix();
    assert_eq!(specs.len(), 10);
    let res = run_live_hot_cases(root, &taus, &PINNED_CORNER_SETS, &derated, &specs, 4).unwrap();
    hp::assert_part2d_live(&res);
}

#[cfg(feature = "opt-in")]
fn verify_part3(root: &Path, ledger: &Ledger) {
    let taus = measure_corner_taus(root).unwrap();
    assert_part3a_taus(&taus);
    let cstage = measure_corner_c_stage(root, &taus).unwrap();
    ep::assert_part3a_c_stage(&cstage);
    let evens = run_corner_evens(root, ledger).unwrap();
    ep::assert_part3b_evens(&evens);
}

#[test]
fn bank_corner_closure_586_unit_invariants() {
    assert_eq!(live_trim_matrix().len(), 16);
    assert_eq!(live_hot_matrix().len(), 10);
    assert_eq!(DERATED_1MHZ_SPECS.len(), 3);
    assert_eq!(K3_SUBPCT_PROBES.len(), 8);
    assert_eq!(tp::RATIO_GRID.len(), 15);
    assert_eq!(ep::PINNED_CORNER_EVENS.len(), 10);
    let lut3 = LogTauLut::new(3, 21.3152e-12, 153.4116e-12);
    assert_eq!(lut3.entries(), 8);
    let (en, ep_b) = lut3.worst_rel_bounds();
    assert!(en < -0.11 && en > -0.12 && ep_b > 0.13 && ep_b < 0.14);
    let (c, _, rel) = lut3.quantize(153.4116e-12);
    assert_eq!(c, 7);
    assert!((rel - en).abs() < 1e-9);
    let pts: Vec<(f64, f64)> = K3_SUBPCT_PROBES
        .into_iter()
        .map(|a| (a, 0.25 * a + 0.04 * a * a))
        .collect();
    let (c1, c2, lr, qr) = fit_k3_slope(&pts);
    assert!((c1 - 0.25).abs() < 1e-12 && (c2 - 0.04).abs() < 1e-12 && qr < 1e-12 && lr > 0.1);
    let d0 = design_for_tau(0, 47.8648e-12);
    let d1 = design_for_tau(1, 192.8237e-12);
    let t10 = loop_energy_trade(&d0, 1.0e-3, 32);
    let t05 = loop_energy_trade(&d0, 0.5e-3, 32);
    let t01 = loop_energy_trade(&d0, 0.1e-3, 32);
    let m01 = loop_energy_trade(&d1, 0.1e-3, 32);
    assert!((t05.comp_fj.0 / t10.comp_fj.0 - 4.0).abs() < 1e-9);
    assert!((t01.comp_fj.0 / t10.comp_fj.0 - 100.0).abs() < 1e-9);
    assert!(((t05.comp_fj.0 - t10.comp_fj.0) - 96.0).abs() < 1e-6);
    assert!(((t05.comp_fj.1 - t10.comp_fj.1) - 240.0).abs() < 1e-6);
    assert!((t05.delta_eta_vs_base.0 - (-0.00490)).abs() < 1e-5);
    assert!((t05.delta_eta_vs_base.1 - (-0.01224)).abs() < 1e-5);
    assert!((m01.comp_fj.0 - 3200.0).abs() < 1e-6 && (m01.comp_fj.1 - 8000.0).abs() < 1e-6);
    assert!((m01.delta_eta_vs_base.0 - (-0.22)).abs() < 1e-4);
    assert!((m01.delta_eta_vs_base.1 - (-0.55)).abs() < 1e-4);
    let cm = fixed_stage_metal_f().unwrap();
    assert!(cm > 0.65e-15 && cm < 0.70e-15);
}

#[test]
fn bank_corner_closure_586_store_keys_distinct() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-closure-keys-{}", std::process::id()));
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
                   drive: &bc::Drive| {
        let model = bck::model_text(tl).unwrap();
        let timing = bc::timing(&px::Pick {
            vdd,
            ..px::PICKS[pick]
        });
        let s = sr::split(tau_plant, CASES[2].offset);
        let plant = d_plant.shifted(CASES[2].drift_ppm);
        let rail = Rail {
            ph: bc::PHASE,
            split: &s,
            drive: deck::sines(&plant, &timing, bc::PHASE, drive),
            even: None,
        };
        let body = format!("Vph{0} ph{0} 0 0\n", bc::PHASE);
        let dk = deck::deck(&body, &plant, &timing, &[rail]).unwrap();
        let p = Plant {
            tools: tl,
            temp: cond.temp,
            design: d_plant,
            timing: &timing,
            ph: bc::PHASE,
            tau: tau_plant,
        };
        seg::card_stored(&p, &CASES[2], &dk, &model, &dir)
    };
    let tl_ss = tools_for("SS");
    let tl_ff = tools_for("FF");
    let law = turned_law(0.25);
    let d_tt0 = design_for_tau(0, 47.86e-12);
    let d_ss0 = design_for_tau(0, 153.41e-12);
    let d_1m_60 = design_for_tau(1, 43.14e-12);
    let d_1m_70 = design_at("1M-070", 1e6, 0.70, 21.32e-12);
    let variants = [
        (
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            law.start(&d_tt0, 153.41e-12, &CASES[2]),
        ),
        (
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_ss0,
            153.41e-12,
            0.70,
            0,
            law.start(&d_ss0, 153.41e-12, &CASES[2]),
        ),
        (
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            law.start(&d_tt0, 135.61e-12, &CASES[2]),
        ),
        (
            &tl_ss,
            EXTREME_CORNERS[0],
            &d_tt0,
            120.00e-12,
            0.70,
            0,
            law.start(&d_tt0, 153.41e-12, &CASES[2]),
        ),
        (
            &tl_ff,
            EXTREME_CORNERS[3],
            &d_tt0,
            153.41e-12,
            0.70,
            0,
            law.start(&d_tt0, 153.41e-12, &CASES[2]),
        ),
        (
            &tl_ff,
            EXTREME_CORNERS[3],
            &d_1m_60,
            43.14e-12,
            0.60,
            1,
            law.start(&d_1m_60, 43.14e-12, &CASES[2]),
        ),
        (
            &tl_ff,
            EXTREME_CORNERS[3],
            &d_1m_70,
            21.32e-12,
            0.70,
            1,
            law.start(&d_1m_70, 21.32e-12, &CASES[2]),
        ),
    ];
    let mut keys = BTreeSet::new();
    for (i, (tl, cond, dp, tp_s, vdd, pk, dr)) in variants.iter().enumerate() {
        assert!(
            keys.insert(seg_key(tl, *cond, dp, *tp_s, *vdd, *pk, dr)),
            "dup {i}"
        );
    }
    let sd0 = model_seed("model453", CASES[2].name, 1);
    let sd1 = model_seed("model453", CASES[2].name, 2);
    let run_m = |sl: &Slow, sc: &Schedule, sd: u64| {
        model_run_mismatched(
            (&d_ss0, 153.41e-12),
            (&d_ss0, 153.41e-12),
            &CASES[2],
            (sl, &law, sc),
            (3072, sd),
        )
    };
    let c_base = run_m(&LOOP, &Schedule::Guarded(GUARDED_070, WEIGHTS_070), sd0);
    let c_on25 = run_m(&LOOP, &SCHED_070_ON25, sd0);
    let c_hot = run_m(&LOOP, &SCHED_070_HOT, sd0);
    let c_sig05 = run_m(&LOOP_SIG05, &SCHED_070_ON25, sd0);
    let c_sd1 = run_m(&LOOP, &SCHED_070_ON25, sd1);
    assert_ne!(c_base, c_on25);
    assert_ne!(c_on25, c_hot);
    assert_ne!(c_on25, c_sig05);
    assert_ne!(c_on25, c_sd1);
    let pair = Pair {
        nmos: MosDev {
            model: "nmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
        pmos: MosDev {
            model: "pmos_sram".into(),
            l: 2.1e-8,
            nfin: 1,
        },
    };
    let tg = Tg::bare(&pair);
    let mut cap_keys = BTreeSet::new();
    for cond in BOUNDING_CORNERS {
        let tl = tools_for(cond.corner);
        for pick in 0..2 {
            let vdd = px::PICKS[pick].vdd;
            let mut sp = String::new();
            for v_in in [0.0, vdd / 2.0, vdd] {
                sp.push_str(
                    &tco::portable_spec(&tl, &tgate_cap::deck(&tl, &tg, vdd, cond.temp, v_in, 1))
                        .unwrap(),
                );
                sp.push('\n');
            }
            let tag = format!("sram-{}-{:.0}c-{:.2}v", cond.corner, cond.temp, vdd);
            assert!(cap_keys.insert(wire::key("corner-tgcap", &tag, &sp)));
        }
    }
    assert_eq!(cap_keys.len(), 10);
    let mut skeys = BTreeSet::new();
    for &(_, corner, temp, vdd) in &DERATED_1MHZ_SPECS {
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
    assert_eq!(
        skeys.len(),
        DERATED_1MHZ_SPECS.len() * K3_SUBPCT_PROBES.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_closure_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    verify_part1(&root, true);
    verify_part2(&root, &ledger, true);
    verify_part3(&root, &ledger);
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
    finish_audit("bank_corner_closure_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1562 Part 1 trim tolerance, LUT, and outlier closure)"]
fn corner_closure_part1_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    verify_part1(&root, true);
    finish_audit("corner_closure_part1_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1562 Part 2 hot 125 C closure and 1 MHz derating)"]
fn corner_closure_part2_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    verify_part2(&root, &ledger, true);
    finish_audit("corner_closure_part2_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1562 Part 3 corner C_stage and true corner evens)"]
fn corner_closure_part3_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    verify_part3(&root, &ledger);
    finish_audit("corner_closure_part3_live", &ledger, audit0);
}
