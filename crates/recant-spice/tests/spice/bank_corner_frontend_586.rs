//! Issue #1826 (Refs #586): Real ASAP7 BSIM-CMG antipodal track/hold (T/H)
//! front-end physics, live combined derated/even stress & `rel = false`
//! diagnosis, direct `7/7` zero-proxy `CORNER_EVEN_POLICY`, and deduplicated
//! `DC_COMP_AREA` sizing ablation.

#[cfg(feature = "opt-in")]
use crate::bank_anchor_block_586::{finish_audit, store_root_env};
use recant_spice::{
    asap7::Flavor,
    bank::Cx,
    bank_card_key as bck,
    bank_corner_combined::{analyze_relock_span, live_combined_matrix},
    bank_corner_derated_tune::{SCHED_060_DERATED, derated_corner_specs},
    bank_corner_direct_policy::DIRECT_BREACH_SPECS,
    bank_corner_direct_policy_pins::PINNED_DIRECT_EVEN_PHASORS,
    bank_corner_g::BOUNDING_CORNERS,
    bank_corner_hot::design_at,
    bank_corner_real_trap::EXTREME_CORNERS,
    bank_corner_relock::{CornerTau, LOOP, design_for_tau, model_seed, turned_law},
    bank_corner_relock_pins::PINNED_CORNER_TAUS,
    bank_corner_signoff_model::{FastTables, fast_model_run_even_mode},
    bank_corner_th::{
        CH_STAR_FF, CH_STAR_IDX, FrontEndPerturb, TH_CAPS_FF, TH_DUMMY_NFIN, TH_NFIN, ktc_noise_v,
        th_deck_specs, th_key_for_tools,
    },
    bank_corner_th_sweep::{fast_model_run_antipodal_frontend, strobe_ramp_weights},
    bank_cosim as bc, bank_margins as ms,
    bank_relock::tail,
    bank_slow::StrobeMode,
    bank_slow_cost::{COST, FrontEndCost},
    bank_slow_run::{CASES, Plant},
    bank_slow_segment as seg,
    bank_trace::Stage,
    devices::{Device as BareDev, Pair},
    lal2_prefix as px,
    vdd_flavor::Cond,
};
#[cfg(feature = "opt-in")]
use recant_spice::{
    bank_corner_antipodal::worst_even_phasors_pinned,
    bank_corner_antipodal_dc::run_1m_ss40_dc_area_ablation,
    bank_corner_antipodal_pins::{PINNED_ANTIPODAL_MODEL, assert_part1_dc_area_ablation},
    bank_corner_combined::diagnose_derated_relock,
    bank_corner_combined_pins::{assert_part2_live_combined, assert_part2_relock_diag},
    bank_corner_combined_run::run_live_combined_cases,
    bank_corner_direct_policy::{
        evaluate_direct_7of7_policy, extract_direct_even_vectors, run_direct_5_live_even_slow,
    },
    bank_corner_direct_policy_pins::{
        assert_part3_direct_7of7_policy, assert_part3_direct_live5, assert_part3_direct_vectors,
    },
    bank_corner_th::{ThDeckResult, frontend_energy_trades},
    bank_corner_th_pins::{assert_part1_th_decks, assert_part1_th_energy, assert_part1_th_sweeps},
    bank_corner_th_run::run_th_frontend_decks,
    bank_corner_th_sweep::run_th_cap_sweeps,
    ngspice,
    ngspice_budget::{Ledger, check as check_budget},
};
use std::collections::BTreeSet;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::path::PathBuf;

#[cfg(feature = "opt-in")]
const STORE_VAR: &str = "RECANT_CORNER_FRONTEND_STORE";

#[cfg(feature = "opt-in")]
fn store_root() -> PathBuf {
    store_root_env(STORE_VAR)
}

fn pinned_taus() -> [[CornerTau; 5]; 2] {
    let c_stage = Stage::of_data().unwrap().c;
    std::array::from_fn(|pick| {
        std::array::from_fn(|ci| {
            let [rmin, rmid, rmax, vin, tau_ps] = PINNED_CORNER_TAUS[pick][ci];
            CornerTau {
                pick,
                cond: BOUNDING_CORNERS[ci],
                r_on_min_ohm: rmin,
                r_on_mid_ohm: rmid,
                r_on_max_ohm: rmax,
                v_in_worst_v: vin,
                c_stage_f: c_stage,
                tau_s: tau_ps * 1e-12,
            }
        })
    })
}

#[cfg(feature = "opt-in")]
fn run_part1(root: &Path, taus: &[[CornerTau; 5]; 2]) -> [ThDeckResult; 10] {
    let decks = run_th_frontend_decks(root, taus, 6).unwrap();
    assert_part1_th_decks(&decks);
    let energy = frontend_energy_trades(taus, &decks);
    for r in &energy {
        eprintln!(
            "  P1-ENERGY pick={} sig={:.1}mV C={:>3.0}fF | th={:.3}fJ tot=({:.3},{:.3})fJ | de_fe=({:+.6},{:+.6}) de_base=({:+.6},{:+.6})",
            r.pick,
            r.sigma_mv,
            r.cap_ff,
            r.th_fj,
            r.total_fj.0,
            r.total_fj.1,
            r.delta_eta_mode_fe.0,
            r.delta_eta_mode_fe.1,
            r.delta_eta_vs_base.0,
            r.delta_eta_vs_base.1,
        );
    }
    assert_part1_th_energy(&energy);
    let sweeps = run_th_cap_sweeps(taus, &decks, 12);
    assert_part1_th_sweeps(&sweeps);
    decks
}

#[cfg(feature = "opt-in")]
fn run_part2(root: &Path, taus: &[[CornerTau; 5]; 2], decks: &[ThDeckResult; 10]) {
    let diag = diagnose_derated_relock(taus[1][0].tau_s, 12);
    assert_part2_relock_diag(&diag);
    let live = run_live_combined_cases(root, taus, decks, 6).unwrap();
    assert_part2_live_combined(&live);
}

#[cfg(feature = "opt-in")]
fn run_part3(root: &Path, ledger: &Ledger, taus: &[[CornerTau; 5]; 2], decks: &[ThDeckResult; 10]) {
    let dc_ablation = run_1m_ss40_dc_area_ablation(taus, &worst_even_phasors_pinned(), 12);
    assert_part1_dc_area_ablation(&dc_ablation);
    let p1_row = PINNED_ANTIPODAL_MODEL[2].0[1];
    assert_eq!(
        (
            dc_ablation[1].area,
            dc_ablation[1].hold_150,
            dc_ablation[1].b1_150
        ),
        (2, p1_row.0, p1_row.3)
    );
    let vecs = extract_direct_even_vectors(root, ledger).unwrap();
    assert_part3_direct_vectors(&vecs);
    let live5 = run_direct_5_live_even_slow(root, taus, &vecs, 5).unwrap();
    assert_part3_direct_live5(&live5);
    let rows = evaluate_direct_7of7_policy(taus, &vecs, &live5, decks, 12);
    assert_part3_direct_7of7_policy(&rows);
}

#[test]
fn bank_corner_frontend_586_unit_invariants() {
    assert_eq!(TH_CAPS_FF, [10.0, 25.0, 50.0, 100.0]);
    assert_eq!((CH_STAR_IDX, CH_STAR_FF), (1, 25.0));
    assert_eq!((TH_NFIN, TH_DUMMY_NFIN), (2, 1));
    let specs = th_deck_specs();
    assert_eq!(specs.len(), 10);
    assert_eq!(specs.iter().filter(|s| s.has_controls).count(), 1);
    assert!(specs[5].has_controls && specs[5].label == "1M-FF125-060V");
    let (s1, s2, s8) = ktc_noise_v(25.0, 25e-15);
    assert!((s1 / s2 - 2.0f64.sqrt()).abs() < 1e-12);
    assert!((s1 / s8 - 8.0f64.sqrt()).abs() < 1e-12);
    let base = COST.per_cycle_mode(&LOOP, StrobeMode::Antipodal);
    assert_eq!(
        COST.per_cycle_frontend(&LOOP, StrobeMode::Antipodal, FrontEndCost::default()),
        base
    );
    let fe = FrontEndCost {
        e_gate: 0.025e-15,
        e_sample: 21.523e-15,
    };
    let with_fe = COST.per_cycle_frontend(&LOOP, StrobeMode::Antipodal, fe);
    let inc = fe.per_strobed_cycle() / COST.every as f64;
    assert!(((with_fe.0 - base.0) - inc).abs() < 1e-24);
    assert!(((with_fe.1 - base.1) - inc).abs() < 1e-24);
    let comb = live_combined_matrix();
    assert_eq!(comb.len(), 6);
    assert_eq!(comb.iter().filter(|c| c.th_deck_idx.is_none()).count(), 4);
    assert_eq!(comb.iter().filter(|c| c.th_deck_idx.is_some()).count(), 2);
    assert_eq!(DIRECT_BREACH_SPECS.len(), 7);
    assert_eq!(
        DIRECT_BREACH_SPECS
            .iter()
            .filter(|s| s.new_live_idx.is_some())
            .count(),
        5
    );
    let taus = pinned_taus();
    let d1 = design_for_tau(1, taus[1][0].tau_s);
    let tab = FastTables::new(&d1, &d1);
    let rw = strobe_ramp_weights(&d1);
    let law = turned_law(0.25);
    let sd = model_seed("model426", CASES[2].name, 0);
    let cy_id = fast_model_run_even_mode(
        &tab,
        (&d1, taus[1][1].tau_s),
        (&d1, taus[1][1].tau_s),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_DERATED),
        (512, sd),
        None,
        StrobeMode::Antipodal,
    );
    let cy_fe0 = fast_model_run_antipodal_frontend(
        &tab,
        &rw,
        (&d1, taus[1][1].tau_s),
        (&d1, taus[1][1].tau_s),
        &CASES[2],
        (&LOOP, &law, &SCHED_060_DERATED),
        (512, sd),
        None,
        FrontEndPerturb::ZERO,
    );
    assert_eq!(cy_id.len(), cy_fe0.len());
    for (a, b) in cy_id.iter().zip(&cy_fe0) {
        assert_eq!((a.v.as_slice(), a.band), (b.v.as_slice(), b.band));
    }
    let t = tail(&d1, &cy_id, LOOP.m, &ms::SRAM_060);
    let span = analyze_relock_span(&d1, &cy_id, LOOP.m, &ms::SRAM_060, Some(256));
    assert_eq!(span.first_lock, t.lock.map(|x| x.0));
    assert_eq!(span.total_out, t.lock.map_or(0, |x| x.1));
    assert_eq!(span.last_out_cycle, t.lock.and_then(|x| x.2));
    assert_eq!(span.pre_held_out + span.post_held_out, span.total_out);
}

#[test]
fn bank_corner_frontend_586_store_keys_distinct() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("corner-frontend-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tools_for = |c: &str| {
        let card = format!("* stand-in 7nm_{c}_160803.pm\n.model nmos_sram nmos level=72 c={c}\n");
        bck::sample_tools(&dir, c, &card, b"stand-in osdi")
    };
    let (tl_tt, tl_ss, tl_ff) = (tools_for("TT"), tools_for("SS"), tools_for("FF"));
    let tl_for = |c: &str| match c {
        "TT" => &tl_tt,
        "SS" => &tl_ss,
        _ => &tl_ff,
    };
    let pair = Pair {
        nmos: BareDev {
            model: Flavor::Sram.models().0,
            l: 20e-9,
            nfin: TH_NFIN,
        },
        pmos: BareDev {
            model: Flavor::Sram.models().1,
            l: 20e-9,
            nfin: TH_NFIN,
        },
    };
    let taus = pinned_taus();
    let d0 = design_for_tau(0, taus[0][0].tau_s);
    let d1 = design_for_tau(1, taus[1][0].tau_s);
    let mut th_keys = BTreeSet::new();
    let specs = th_deck_specs();
    for sp in &specs {
        let mut s_plain = *sp;
        s_plain.has_controls = false;
        let nom_vdd = if sp.pick == 0 { 0.70 } else { 0.60 };
        let d = if (sp.vdd - nom_vdd).abs() < 1e-9 {
            if sp.pick == 0 { d0.clone() } else { d1.clone() }
        } else {
            design_at(sp.label, sp.hz, sp.vdd, taus[1][0].tau_s)
        };
        let k = th_key_for_tools(tl_for(sp.cond.corner), &s_plain, &pair, &d).unwrap();
        assert!(th_keys.insert(k), "duplicate T/H key for {}", sp.label);
    }
    assert_eq!(th_keys.len(), 10);
    let mut s_ev_alt = specs[0];
    s_ev_alt.even[0] = s_ev_alt.even[0].scale(1.05);
    let k_alt = th_key_for_tools(&tl_tt, &s_ev_alt, &pair, &d0).unwrap();
    assert!(!th_keys.contains(&k_alt));

    let seg_key = |tl: &recant_spice::deck::Tools,
                   cond: Cond,
                   d_plant: &recant_spice::bank::Design,
                   tau_plant: f64,
                   vdd: f64,
                   pick: usize,
                   case: &recant_spice::bank_slow_run::Case,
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
        let dk = seg::segment_deck_with_even(&p, case, drive, None, even);
        seg::card_stored(&p, case, &dk, &model, &dir)
    };
    let mut slow_keys = BTreeSet::new();
    let der = derated_corner_specs();
    for sp in live_combined_matrix() {
        let ds = der[sp.derated_idx];
        let d = if (ds.vdd - 0.60).abs() < 1e-9 {
            d1.clone()
        } else {
            design_at(sp.label, 1e6, ds.vdd, taus[1][0].tau_s)
        };
        let l = turned_law(sp.ff_err);
        let dr = l.start(&d, ds.tau_ps * 1e-12, &sp.case);
        let ev = sp.th_deck_idx.map(|di| specs[di].even);
        let k = seg_key(
            tl_for(ds.cond.corner),
            ds.cond,
            &d,
            ds.tau_ps * 1e-12,
            ds.vdd,
            1,
            &sp.case,
            &dr,
            ev,
        );
        assert!(slow_keys.insert(k), "duplicate Part 2 key for {}", sp.label);
    }
    assert_eq!(slow_keys.len(), 6);
    for &vi in &[1usize, 2, 3, 4, 6] {
        let sp = DIRECT_BREACH_SPECS[vi];
        let cond = EXTREME_CORNERS[sp.corner_idx];
        let d = if sp.pick == 0 { &d0 } else { &d1 };
        let tau_c = taus[sp.pick][sp.corner_idx + 1].tau_s;
        let l = turned_law(0.25);
        let dr = l.start(d, tau_c, &CASES[2]);
        let ev = PINNED_DIRECT_EVEN_PHASORS[vi]
            .2
            .map(|(re, im)| Cx::new(re, im));
        let k = seg_key(
            tl_for(cond.corner),
            cond,
            d,
            tau_c,
            px::PICKS[sp.pick].vdd,
            sp.pick,
            &CASES[2],
            &dr,
            Some(ev),
        );
        assert!(slow_keys.insert(k), "duplicate Part 3 key for {}", sp.label);
    }
    assert_eq!(slow_keys.len(), 11);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: offline store replay"]
fn bank_corner_frontend_586_store_replay() {
    let Some(root) = std::env::var_os(STORE_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    else {
        return;
    };
    let (ledger, audit0) = (Ledger::default(), ngspice::audit().0);
    let taus = pinned_taus();
    let decks = run_part1(&root, &taus);
    run_part2(&root, &taus, &decks);
    run_part3(&root, &ledger, &taus, &decks);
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
    finish_audit("bank_corner_frontend_586_store_replay", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1826 Part 1 BSIM-CMG T/H front-end)"]
fn corner_frontend_part1_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let taus = pinned_taus();
    let _ = run_part1(&root, &taus);
    finish_audit("corner_frontend_part1_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1826 Part 2 combined stress & rel=false)"]
fn corner_frontend_part2_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let taus = pinned_taus();
    let decks = run_th_frontend_decks(&root, &taus, 6).unwrap();
    assert_part1_th_decks(&decks);
    run_part2(&root, &taus, &decks);
    finish_audit("corner_frontend_part2_live", &ledger, audit0);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs the ASAP7 SPICE tools: ngspice 45.2 (issue #1826 Part 3 direct 7/7 policy)"]
fn corner_frontend_part3_live() {
    let (root, ledger, audit0) = (store_root(), Ledger::default(), ngspice::audit().0);
    let taus = pinned_taus();
    let decks = run_th_frontend_decks(&root, &taus, 6).unwrap();
    assert_part1_th_decks(&decks);
    run_part3(&root, &ledger, &taus, &decks);
    finish_audit("corner_frontend_part3_live", &ledger, audit0);
}
