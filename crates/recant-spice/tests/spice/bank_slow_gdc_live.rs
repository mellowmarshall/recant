//! Live `ngspice 45.2` validation of issue #1139 (#586 Fix C3): `G_dc`-aware DC
//! acquisition and exact `C_DC` envelope admittance on real ASAP7 SRAM `0.70 V`
//! 2LAL `SymTree` silicon coupled to the trapped `#18` BVD harmonic bank.
//!
//! Run with:
//! `cargo test --release -p recant-spice --test spice bank_slow_gdc_live -- --ignored --nocapture --test-threads=1`

use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_slow_block::BLOCK;
use recant_spice::bank_slow_gdc::{
    DcController, GdcConfig, c_dc, c_dc_ratio, c_dc_static, h_dc, tau_dc_cycles,
};
use recant_spice::bank_slow_gdc_bench::{LAW, LOOP, RunSummary, Stimulus, SymtreeBench};
use recant_spice::bank_slow_gdc_deck::TARGET_G_DC;
use recant_spice::ngspice;

/// Closed-loop horizon, cycles (`32` updates at `M = 32`).
const CYCLES: usize = 1024;

/// Deterministic comparator noise seeds per condition.
const SEEDS: [u64; 3] = [0, 1, 2];

/// Parallel ngspice worker threads (each deck runs `num_threads=1`).
const WORKERS: usize = 8;

fn opt_cyc(c: Option<usize>) -> String {
    c.map_or_else(|| "never".into(), |n| n.to_string())
}

fn run_batch(
    bench: &SymtreeBench,
    jobs: &[(String, DcController, Stimulus, u64)],
) -> Vec<RunSummary> {
    jobs.chunks(WORKERS)
        .flat_map(|chunk| {
            std::thread::scope(|s| {
                let hs: Vec<_> = chunk
                    .iter()
                    .map(|(label, ctl, stim, seed)| {
                        let ctl = *ctl;
                        let stim = *stim;
                        let seed = *seed;
                        let label = label.clone();
                        s.spawn(recant_meter::carry(move || {
                            bench
                                .run_closed_loop(ctl, stim, (CYCLES, seed))
                                .unwrap_or_else(|e| panic!("{label} seed {seed}: {e}"))
                        }))
                    })
                    .collect();
                hs.into_iter()
                    .map(|h| h.join().expect("live closed-loop worker"))
                    .collect::<Vec<_>>()
            })
        })
        .collect()
}

fn print_header() {
    println!(
        "| Case | Controller | Seed | Init dV0 (mV) | Steady dV0 mean (mV) | Steady dV0 RMS (mV) | Steady dV0 peak (mV) | Steady p2p (mV) | Acquire cyc | Held cyc | Exits post-acq | Worst band (%) | Worst amp (%) | Worst deg (°) | Max .ic jump (V) |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
}

fn print_row(case: &str, ctl: &str, seed: u64, r: &RunSummary) {
    println!(
        "| {case} | {ctl} | {seed} | {:+.3} | {:+.4} | {:.4} | {:.4} | {:.4} | {} | {} | {} | {:.3} | {:.3} (k={}) | {:.3} (k={}) | {:.2e} |",
        r.init_dv0 * 1e3,
        r.steady_dv0_mean * 1e3,
        r.steady_dv0_rms * 1e3,
        r.steady_dv0_peak * 1e3,
        r.steady_dv0_p2p * 1e3,
        opt_cyc(r.acquire_cycle),
        opt_cyc(r.held),
        r.exits_after_acquire,
        r.worst_band * 100.0,
        r.worst_amp.0 * 100.0,
        r.worst_amp.1,
        r.worst_deg.0,
        r.worst_deg.1,
        r.max_restart_jump,
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn gdc_live_plant_measurement_and_capacitive_mutant() {
    let m = SymtreeBench::measure_full_symtree().expect("measure full 2-stage SymTree chain");
    let bench = SymtreeBench::load_shunt(m.g_dc).expect("load compact BSIM-CMG SymTree shunt");
    let d = &bench.design;
    let cfg = GdcConfig::new(m.g_dc);
    let (d0_old, _) = LAW.steps(&LOOP, d, bench.stage.tau, &BLOCK);
    let d0_new = cfg.d0(d, &LOOP);
    let tau_analytic = tau_dc_cycles(d, m.g_dc);

    println!("### Live ngspice 45.2 SymTree DC Plant Measurement");
    println!("| Quantity | Measured / Exact | Reference / Legacy | Ratio / Note |");
    println!("|---|---|---|---|");
    println!(
        "| Full 2-stage SymTree replicas R (c_block) | {} ({:.3} fF) | SYMTREE_SHARE = 0.235 of 20 pF | 152 BSIM-CMG FinFETs (92 NMOS + 60 PMOS) |",
        m.replicas,
        m.c_block * 1e15
    );
    println!(
        "| Exact C_DC = C_0 + C_REF + Σ C_m | {:.4} pF | legacy C_0 + C_REF = {:.4} pF | {:.4}× |",
        c_dc(d) * 1e12,
        c_dc_static(d) * 1e12,
        c_dc_ratio(d)
    );
    println!(
        "| Live C_DC (capacitive G_dc = 0 step) | {:.4} pF | exact {:.4} pF | {:+.3}% |",
        m.c_dc_capacitive * 1e12,
        m.c_dc_exact * 1e12,
        (m.c_dc_capacitive / m.c_dc_exact - 1.0) * 100.0
    );
    println!(
        "| Live G_dc (full 2-stage BSIM-CMG SymTree) | {:.4} mS | Gate 3 ref 0.880–0.953 mS | R_dc = {:.1} Ω |",
        m.g_dc * 1e3,
        1.0 / m.g_dc
    );
    println!(
        "| Live G_dc (DC-fitted compact BSIM-CMG shunt) | {:.4} mS | target full SymTree {:.4} mS | {:+.2}% fit |",
        bench.g_dc * 1e3,
        m.g_dc * 1e3,
        (bench.g_dc / m.g_dc - 1.0) * 100.0
    );
    println!(
        "| Live G_fast (Gate 3b V_L step) & τ_dc (cyc 0) | {:.4} mS, {:.4} cyc | analytic τ_dc = {:.4} cyc | << M = {} |",
        m.g_fast * 1e3,
        m.tau_dc_cyc0,
        tau_analytic,
        LOOP.m
    );
    println!(
        "| Live C_DC (SymTree cycle-0 RC inversion) | {:.4} pF | exact {:.4} pF | {:+.2}% |",
        m.c_dc_symtree_cyc0 * 1e12,
        m.c_dc_exact * 1e12,
        (m.c_dc_symtree_cyc0 / m.c_dc_exact - 1.0) * 100.0
    );
    println!(
        "| DC step d0 (M = {}, step = {}) | {:.3} nA (Fix C3) | {:.3} nA (Frozen) | {:.2}× stronger |",
        LOOP.m,
        LOOP.step,
        d0_new * 1e9,
        d0_old * 1e9,
        d0_new / d0_old
    );

    assert!(
        (m.c_dc_capacitive / m.c_dc_exact - 1.0).abs() < 5e-3,
        "live C_DC {:.4} pF vs exact {:.4} pF",
        m.c_dc_capacitive * 1e12,
        m.c_dc_exact * 1e12
    );
    assert!(
        m.g_dc > 0.70e-3 && m.g_dc < 1.20e-3,
        "full SymTree G_dc {:.4} mS outside [0.70, 1.20] mS",
        m.g_dc * 1e3
    );
    assert!(
        (bench.g_dc / m.g_dc - 1.0).abs() < 0.05,
        "compact shunt G_dc {:.4} mS vs full {:.4} mS",
        bench.g_dc * 1e3,
        m.g_dc * 1e3
    );
    assert!(
        tau_analytic < 1.5 && cfg.is_resistive(d, &LOOP) && cfg.p_dc(d, &LOOP) == 0.0,
        "tau_dc={tau_analytic}"
    );
    assert!(
        (m.c_dc_symtree_cyc0 / m.c_dc_exact - 1.0).abs() < 0.25,
        "SymTree cycle-0 RC C_DC {:.2} pF vs {:.2} pF",
        m.c_dc_symtree_cyc0 * 1e12,
        m.c_dc_exact * 1e12
    );

    // Mutant 1 (G_dc = 0 smooth limit): analytic convergence + live capacitive bank acquisition.
    let lim = (LOOP.m as f64 / d.pick.f) / m.c_dc_exact;
    for &g in &[1e-6, 1e-9, 1e-12, 1e-15, 0.0] {
        let h = h_dc(d, LOOP.m, g);
        assert!(h.is_finite() && h > 0.0 && h <= lim);
    }
    assert!((h_dc(d, LOOP.m, 1e-12) / lim - 1.0).abs() < 1e-6);
    assert_eq!(h_dc(d, LOOP.m, 0.0), lim);

    let cap_ctl = DcController::Gdc(GdcConfig::capacitive());
    let cap_stim = Stimulus {
        dv0_init: 1.0e-3,
        i_drift: 0.0,
        capacitive: true,
    };
    println!("\n### Mutant 1: Live G_dc = 0 Capacitive Limit (+1.0 mV initial offset)");
    print_header();
    let jobs: Vec<_> = SEEDS
        .iter()
        .map(|&sd| ("G_dc=0 +1.0 mV".into(), cap_ctl, cap_stim, sd))
        .collect();
    let res = run_batch(&bench, &jobs);
    for (sd, r) in SEEDS.iter().zip(&res) {
        print_row("G_dc=0 +1.0 mV", &cap_ctl.label(), *sd, r);
        assert!(
            r.held.is_some(),
            "Mutant 1 seed {sd} failed to enter GUARDED_070 hold: {r:?}"
        );
        assert_eq!(r.tail_out, 0, "Mutant 1 seed {sd} tail out: {r:?}");
        assert!(
            r.worst_band <= WAVE_MARGIN,
            "Mutant 1 seed {sd} worst band {:.4}",
            r.worst_band
        );
        assert!(
            r.steady_dv0_peak < WAVE_MARGIN * d.pick.vdd,
            "Mutant 1 seed {sd} steady peak {:.4} mV exceeds WAVE_MARGIN",
            r.steady_dv0_peak * 1e3
        );
        assert!(r.max_restart_jump < 1e-6, "jump {:e}", r.max_restart_jump);
    }
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn gdc_live_offset_and_drift_acquisition_comparison() {
    let bench = SymtreeBench::load_shunt(TARGET_G_DC).expect("load BSIM-CMG SymTree shunt bench");
    let fix_ctl = DcController::Gdc(GdcConfig::new(bench.g_dc));
    let frozen_ctl = DcController::Frozen;

    let cases: [(&str, Stimulus, bool); 7] = [
        ("offset 0 mV", Stimulus::default(), false),
        (
            "offset +0.38 mV",
            Stimulus {
                dv0_init: 0.38e-3,
                ..Stimulus::default()
            },
            true,
        ),
        (
            "offset -0.38 mV",
            Stimulus {
                dv0_init: -0.38e-3,
                ..Stimulus::default()
            },
            true,
        ),
        (
            "offset +1.00 mV",
            Stimulus {
                dv0_init: 1.00e-3,
                ..Stimulus::default()
            },
            true,
        ),
        (
            "drift +0.25 uA",
            Stimulus {
                i_drift: 0.25e-6,
                ..Stimulus::default()
            },
            true,
        ),
        (
            "drift -0.25 uA",
            Stimulus {
                i_drift: -0.25e-6,
                ..Stimulus::default()
            },
            true,
        ),
        (
            "drift +0.50 uA",
            Stimulus {
                i_drift: 0.50e-6,
                ..Stimulus::default()
            },
            true,
        ),
    ];

    println!(
        "### Live ngspice 45.2 Closed-Loop Acquisition: Frozen GUARDED_070 vs Fix C3 (G_dc={:.4} mS, {CYCLES} cycles)",
        bench.g_dc * 1e3
    );
    print_header();

    for (name, stim, frozen_must_fail) in &cases {
        let mut jobs = Vec::new();
        for &ctl in &[frozen_ctl, fix_ctl] {
            for &sd in &SEEDS {
                jobs.push((format!("{name} {}", ctl.label()), ctl, *stim, sd));
            }
        }
        let slice = run_batch(&bench, &jobs);
        let (frz, fix) = (&slice[..SEEDS.len()], &slice[SEEDS.len()..]);
        for (sd, r) in SEEDS.iter().zip(frz) {
            print_row(name, &frozen_ctl.label(), *sd, r);
        }
        for (sd, r) in SEEDS.iter().zip(fix) {
            print_row(name, &fix_ctl.label(), *sd, r);
        }

        for (sd, r) in SEEDS.iter().zip(fix) {
            assert!(
                r.acquire_cycle.is_some(),
                "Fix C3 {name} seed {sd} did not acquire: {r:?}"
            );
            assert!(
                r.held.is_some(),
                "Fix C3 {name} seed {sd} did not enter GUARDED_070 hold: {r:?}"
            );
            assert!(
                r.steady_dv0_rms < 0.18e-3,
                "Fix C3 {name} seed {sd} steady RMS {:.4} mV",
                r.steady_dv0_rms * 1e3
            );
            assert_eq!(
                r.exits_after_acquire, 0,
                "Fix C3 {name} seed {sd} had margin exits after acquire: {r:?}"
            );
            assert_eq!(r.tail_out, 0, "Fix C3 {name} seed {sd} tail out: {r:?}");
            assert!(
                r.worst_band <= WAVE_MARGIN,
                "Fix C3 {name} seed {sd} worst band {:.4}",
                r.worst_band
            );
            assert!(r.max_restart_jump < 1e-6, "jump {:e}", r.max_restart_jump);
        }

        // Mutant 3 (Frozen GUARDED_070 failure baseline): fails to enter hold
        // across all seeds and leaves substantially larger residual DC error on
        // every >= 0.38 mV offset or >= 0.25 uA drift case.
        if *frozen_must_fail {
            let unheld = frz.iter().filter(|r| r.held.is_none()).count();
            let frz_mean_rms =
                frz.iter().map(|r| r.steady_dv0_rms).sum::<f64>() / SEEDS.len() as f64;
            let fix_mean_rms =
                fix.iter().map(|r| r.steady_dv0_rms).sum::<f64>() / SEEDS.len() as f64;
            assert_eq!(
                unheld,
                SEEDS.len(),
                "Mutant 3 {name}: expected Frozen GUARDED_070 to fail hold on all seeds: {frz:?}"
            );
            assert!(
                frz_mean_rms > 1.5 * fix_mean_rms,
                "Mutant 3 {name}: expected Frozen RMS ({:.4} mV) > 1.5x Fix C3 RMS ({:.4} mV)",
                frz_mean_rms * 1e3,
                fix_mean_rms * 1e3
            );
        }
    }
    ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn gdc_live_proportional_limit_cycle_mutant() {
    let bench = SymtreeBench::load_shunt(TARGET_G_DC).expect("load BSIM-CMG SymTree shunt bench");
    let g_dc = bench.g_dc;
    let p0_ctl = DcController::Gdc(GdcConfig::new(g_dc));
    let p2_ctl = DcController::Gdc(GdcConfig::with_p_dc(g_dc, 2.0));

    let stims = [
        ("offset 0 mV", Stimulus::default()),
        (
            "offset +0.38 mV",
            Stimulus {
                dv0_init: 0.38e-3,
                ..Stimulus::default()
            },
        ),
    ];

    println!(
        "### Mutant 2: Resistive Proportional Limit-Cycle Mutant (p_dc = 0.0 vs p_dc = 2.0, G_dc={:.4} mS)",
        g_dc * 1e3
    );
    print_header();

    for (name, stim) in &stims {
        let mut jobs = Vec::new();
        for &ctl in &[p0_ctl, p2_ctl] {
            for &sd in &SEEDS {
                jobs.push((format!("{name} {}", ctl.label()), ctl, *stim, sd));
            }
        }
        let slice = run_batch(&bench, &jobs);
        let (p0, p2) = (&slice[..SEEDS.len()], &slice[SEEDS.len()..]);
        for (sd, r) in SEEDS.iter().zip(p0) {
            print_row(name, &p0_ctl.label(), *sd, r);
        }
        for (sd, r) in SEEDS.iter().zip(p2) {
            print_row(name, &p2_ctl.label(), *sd, r);
        }
        for (sd, (a, b)) in SEEDS.iter().zip(p0.iter().zip(p2)) {
            assert!(
                a.acquire_cycle.is_some(),
                "Mutant 2 {name} seed {sd}: p_dc=0 did not acquire: {a:?}"
            );
            assert!(
                b.steady_dv0_p2p > 1.5 * a.steady_dv0_p2p,
                "Mutant 2 {name} seed {sd}: p_dc=2.0 p2p ({:.4} mV) not > 1.5x p_dc=0 ({:.4} mV)",
                b.steady_dv0_p2p * 1e3,
                a.steady_dv0_p2p * 1e3
            );
            assert!(
                b.steady_dv0_rms > a.steady_dv0_rms,
                "Mutant 2 {name} seed {sd}: p_dc=2.0 RMS ({:.4} mV) not > p_dc=0 ({:.4} mV)",
                b.steady_dv0_rms * 1e3,
                a.steady_dv0_rms * 1e3
            );
        }
        let n = SEEDS.len() as f64;
        let mean_p2p_0 = p0.iter().map(|r| r.steady_dv0_p2p).sum::<f64>() / n;
        let mean_p2p_2 = p2.iter().map(|r| r.steady_dv0_p2p).sum::<f64>() / n;
        let mean_rms_0 = p0.iter().map(|r| r.steady_dv0_rms).sum::<f64>() / n;
        let mean_rms_2 = p2.iter().map(|r| r.steady_dv0_rms).sum::<f64>() / n;
        assert!(
            mean_p2p_2 > 1.75 * mean_p2p_0,
            "Mutant 2 {name}: mean p2p p_dc=2.0 ({:.4} mV) not > 1.75x p_dc=0 ({:.4} mV)",
            mean_p2p_2 * 1e3,
            mean_p2p_0 * 1e3
        );
        assert!(
            mean_rms_2 > 1.75 * mean_rms_0,
            "Mutant 2 {name}: mean RMS p_dc=2.0 ({:.4} mV) not > 1.75x p_dc=0 ({:.4} mV)",
            mean_rms_2 * 1e3,
            mean_rms_0 * 1e3
        );
    }
    ngspice::assert_budget_kept();
}
