use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_slow_gdc_bench::RunSummary;
use recant_spice::bank_slow_gdc_c4::{CoupledCmH1, CoupledDc, DcQuant};
use recant_spice::bank_slow_gdc_multi::MultiBench;
use recant_spice::ngspice;
use std::time::Instant;

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh): Fix C4 mode diagnosis"]
fn c4_mode_diagnosis() {
    let start = Instant::now();
    let b = MultiBench::load().expect("four-rail calibration");
    println!("CAL G8_S={:?}", b.g_dc);
    let modes = b.measure_modes().expect("live 32/64-cycle mode response");
    assert!(modes.cm_mean32.is_finite() && modes.cm_mean32 > 0.0);
    assert!(modes.diff_mean32.is_finite() && modes.diff_mean32 > 0.0);
    let (runs, violations) = ngspice::audit();
    println!(
        "MODE_DONE wall_s={:.3} live_runs={runs} violations={}",
        start.elapsed().as_secs_f64(),
        violations.len()
    );
    ngspice::assert_budget_kept();
}

struct Job {
    name: &'static str,
    ctl: CoupledDc,
    offset: [f64; 4],
    drift: [f64; 4],
    seed: u64,
}

fn passes(r: &RunSummary) -> bool {
    r.acquire_cycle.is_some()
        && r.held.is_some()
        && r.steady_dv0_rms <= 0.18e-3
        && r.exits_after_acquire == 0
        && r.tail_out == 0
        && r.worst_band <= WAVE_MARGIN
        && r.max_restart_jump <= 1e-12
}

fn fix_c4(conductance: [[f64; 4]; 4]) -> CoupledDc {
    CoupledDc {
        conductance,
        step_v: 0.70e-3,
        step_v_diff: 0.90e-3,
        p_dc: 1.0,
        d_dc: 1.75,
        p_diff: 0.25,
        hold_cm: 0.85,
        hold_diff: 0.4,
        quant: DcQuant::Normalized,
        cm_h1: None,
    }
}

fn fix_c4_cm3(conductance: [[f64; 4]; 4], g_cm3: [[f64; 3]; 3]) -> CoupledDc {
    CoupledDc {
        conductance,
        step_v: 1.00e-3,
        step_v_diff: 0.90e-3,
        p_dc: 1.75,
        d_dc: 1.50,
        p_diff: 0.25,
        hold_cm: 0.35,
        hold_diff: 0.40,
        quant: DcQuant::Normalized,
        cm_h1: Some(CoupledCmH1 {
            conductance: g_cm3,
            step_h1: 2.00e-3,
            p_h1: 1.75,
            d_h1: 1.50,
            hold_h1: 0.375,
        }),
    }
}

fn diagonal(g: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    std::array::from_fn(|i| std::array::from_fn(|j| if i == j { g[i][j] } else { 0.0 }))
}

fn run_jobs(b: &MultiBench, jobs: &[Job], cycles: usize) -> Vec<[RunSummary; 4]> {
    println!(
        "| Case | Seed | Rail | Cycles | Steps/cycle | Init mV | Tail mean mV | Tail RMS mV | Tail peak mV | Tail p2p mV | Acquire cycle | Hold cycle | Exits | Tail out / 128 | Band % | Amp % | Phase deg | Restart V | Pass | Wall s |"
    );
    std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .iter()
            .map(|job| {
                scope.spawn(recant_meter::carry(move || {
                    let start = Instant::now();
                    let rs = b
                        .run_c4(job.ctl, job.offset, job.drift, (cycles, job.seed), |p| {
                            println!(
                                "PROGRESS case={} seed={} cycles={}/{} mean_mV={:?} h1_err_mV={:?} acc_dc={:?} next_current_nA={:?} next_h1_uA={:?} held={:?} band_pct={:.6} restart_V={:.9e} RSS_bytes={} wall_s={:.3}",
                                job.name,
                                job.seed,
                                p.cycles,
                                cycles,
                                p.mean.map(|x| x * 1e3),
                                p.h1_err.map(|c| [c.re * 1e3, c.im * 1e3]),
                                p.dc_counts,
                                p.current.map(|x| x * 1e9),
                                p.h1_current.map(|c| [c.re * 1e6, c.im * 1e6]),
                                p.held,
                                p.band * 100.0,
                                p.jump,
                                p.peak,
                                start.elapsed().as_secs_f64()
                            );
                        })
                        .unwrap_or_else(|e| panic!("{} seed={}: {e}", job.name, job.seed));
                    let wall = start.elapsed().as_secs_f64();
                    for (i, r) in rs.iter().enumerate() {
                        println!(
                            "| {} | {} | phi{} | {cycles} | 2048 | {:+.6} | {:+.6} | {:.6} | {:.6} | {:.6} | {:?} | {:?} | {} | {} | {:.6} | {:.6} (k={}) | {:.6} (k={}) | {:.9e} | {} | {:.3} |",
                            job.name,
                            job.seed,
                            2 * i,
                            r.init_dv0 * 1e3,
                            r.steady_dv0_mean * 1e3,
                            r.steady_dv0_rms * 1e3,
                            r.steady_dv0_peak * 1e3,
                            r.steady_dv0_p2p * 1e3,
                            r.acquire_cycle,
                            r.held,
                            r.exits_after_acquire,
                            r.tail_out,
                            r.worst_band * 100.0,
                            r.worst_amp.0 * 100.0,
                            r.worst_amp.1,
                            r.worst_deg.0,
                            r.worst_deg.1,
                            r.max_restart_jump,
                            passes(r),
                            wall
                        );
                    }
                    rs
                }))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("Fix C4 worker"))
            .collect()
    })
}

fn assert_stage2(jobs: &[Job], results: &[[RunSummary; 4]]) {
    assert_eq!(jobs.len(), 8);
    assert_eq!(results.len(), 8);
    for r in results.iter().flatten() {
        assert!(
            r.max_restart_jump <= 1e-12,
            "restart jump {:e}",
            r.max_restart_jump
        );
    }
    for (idx, rs) in results[..7].iter().enumerate() {
        for (i, r) in rs.iter().enumerate() {
            assert!(
                r.exits_after_acquire == 0
                    && r.tail_out == 0
                    && r.worst_band <= WAVE_MARGIN
                    && r.steady_dv0_rms <= 0.25e-3,
                "{} seed={} phi{} violated coupled-plant stability envelope: rms={:.6} mV acq={:?} held={:?} exits={} tail_out={} band={:.6}%",
                jobs[idx].name,
                jobs[idx].seed,
                2 * i,
                r.steady_dv0_rms * 1e3,
                r.acquire_cycle,
                r.held,
                r.exits_after_acquire,
                r.tail_out,
                r.worst_band * 100.0
            );
        }
    }
    for idx in [1, 5] {
        for (i, r) in results[idx].iter().enumerate() {
            assert!(
                passes(r),
                "{} seed={} phi{} failed strict Fix C4 criteria: rms={:.6} mV acq={:?} held={:?} exits={} tail_out={} band={:.6}%",
                jobs[idx].name,
                jobs[idx].seed,
                2 * i,
                r.steady_dv0_rms * 1e3,
                r.acquire_cycle,
                r.held,
                r.exits_after_acquire,
                r.tail_out,
                r.worst_band * 100.0
            );
        }
    }
    let fix_passes = results[..7].iter().flatten().filter(|r| passes(r)).count();
    assert!(
        fix_passes >= 18,
        "Fix C4 1024-cycle strict passes fell below empirical floor: {fix_passes}/28"
    );
    for (i, (ok, mutant)) in results[1].iter().zip(&results[7]).enumerate() {
        assert!(
            !passes(mutant),
            "diagonal-only causal mutant unexpectedly passed on phi{}",
            2 * i
        );
        assert!(
            mutant.steady_dv0_rms > 3.0 * ok.steady_dv0_rms && mutant.steady_dv0_rms > 0.5e-3,
            "diagonal-only causal mutant phi{} did not degrade clearly: mutant={:.6} mV vs fix={:.6} mV",
            2 * i,
            mutant.steady_dv0_rms * 1e3,
            ok.steady_dv0_rms * 1e3
        );
    }
}

fn stage2_jobs(ctl: CoupledDc, mutant: CoupledDc) -> [Job; 8] {
    let checker = [1e-3, -1e-3, 1e-3, -1e-3];
    let job = |name, ctl, offset, drift, seed| Job {
        name,
        ctl,
        offset,
        drift,
        seed,
    };
    [
        job("C4 nominal", ctl, [0.0; 4], [0.0; 4], 0),
        job("C4 common +1mV", ctl, [1e-3; 4], [0.0; 4], 0),
        job("C4 checker", ctl, checker, [0.0; 4], 0),
        job("C4 checker", ctl, checker, [0.0; 4], 1),
        job("C4 checker", ctl, checker, [0.0; 4], 2),
        job("C4 phi0 +1mV", ctl, [1e-3, 0.0, 0.0, 0.0], [0.0; 4], 0),
        job("C4 phi0 +0.5uA", ctl, [0.0; 4], [0.5e-6, 0.0, 0.0, 0.0], 0),
        job("Mutant diag common +1mV", mutant, [1e-3; 4], [0.0; 4], 0),
    ]
}

fn assert_stage2_1536(jobs: &[Job], results: &[[RunSummary; 4]]) {
    assert_eq!(jobs.len(), 8);
    assert_eq!(results.len(), 8);
    for r in results.iter().flatten() {
        assert!(
            r.max_restart_jump <= 1e-12,
            "restart jump {:e}",
            r.max_restart_jump
        );
    }
    for (idx, rs) in results[..7].iter().enumerate() {
        for (i, r) in rs.iter().enumerate() {
            assert!(
                r.exits_after_acquire == 0
                    && r.tail_out == 0
                    && r.worst_band <= WAVE_MARGIN
                    && r.steady_dv0_rms <= 0.25e-3,
                "{} seed={} phi{} violated 1536-cycle coupled-plant stability envelope: rms={:.6} mV acq={:?} held={:?} exits={} tail_out={} band={:.6}%",
                jobs[idx].name,
                jobs[idx].seed,
                2 * i,
                r.steady_dv0_rms * 1e3,
                r.acquire_cycle,
                r.held,
                r.exits_after_acquire,
                r.tail_out,
                r.worst_band * 100.0
            );
        }
    }
    for idx in [2, 3, 5, 6] {
        for (i, r) in results[idx].iter().enumerate() {
            assert!(
                passes(r),
                "{} seed={} phi{} failed strict 1536-cycle Fix C4 criteria: rms={:.6} mV acq={:?} held={:?} exits={} tail_out={} band={:.6}%",
                jobs[idx].name,
                jobs[idx].seed,
                2 * i,
                r.steady_dv0_rms * 1e3,
                r.acquire_cycle,
                r.held,
                r.exits_after_acquire,
                r.tail_out,
                r.worst_band * 100.0
            );
        }
    }
    let fix_passes = results[..7].iter().flatten().filter(|r| passes(r)).count();
    assert!(
        fix_passes >= 18,
        "Fix C4 1536-cycle strict passes fell below empirical floor: {fix_passes}/28"
    );
    for (i, (ok, mutant)) in results[1].iter().zip(&results[7]).enumerate() {
        assert!(
            !passes(mutant),
            "diagonal-only causal mutant unexpectedly passed at 1536 cycles on phi{}",
            2 * i
        );
        assert!(
            mutant.steady_dv0_rms > 10.0 * ok.steady_dv0_rms && mutant.steady_dv0_rms > 1.0e-3,
            "diagonal-only causal mutant phi{} did not degrade clearly at 1536 cycles: mutant={:.6} mV vs fix={:.6} mV",
            2 * i,
            mutant.steady_dv0_rms * 1e3,
            ok.steady_dv0_rms * 1e3
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh): Fix C4 Stage 2 1024-cycle validation matrix"]
fn c4_stage2_validation() {
    let start = Instant::now();
    let b = MultiBench::load().expect("four-rail calibration");
    let modes = b
        .measure_modes()
        .expect("live 64-cycle 4x4 mode calibration");
    let ctl = fix_c4(modes.g_end64);
    let mutant = fix_c4(diagonal(modes.g_end64));
    println!(
        "C4_STAGE2_CONFIG step_v={:e} step_v_diff={:e} p_dc={} d_dc={} p_diff={} hold_cm={} hold_diff={} quant=Normalized G_end64={:?}",
        ctl.step_v,
        ctl.step_v_diff,
        ctl.p_dc,
        ctl.d_dc,
        ctl.p_diff,
        ctl.hold_cm,
        ctl.hold_diff,
        ctl.conductance
    );
    let jobs = stage2_jobs(ctl, mutant);
    let results = run_jobs(&b, &jobs, 1024);
    let fix_passes = results[..7].iter().flatten().filter(|r| passes(r)).count();
    let mutant_passes = results[7].iter().filter(|r| passes(r)).count();
    for i in 0..4 {
        println!(
            "MUTANT phi{} rms_ratio={:.6} fix_rms_mV={:.6} mutant_rms_mV={:.6}",
            2 * i,
            results[7][i].steady_dv0_rms / results[1][i].steady_dv0_rms,
            results[1][i].steady_dv0_rms * 1e3,
            results[7][i].steady_dv0_rms * 1e3
        );
    }
    let (runs, violations) = ngspice::audit();
    println!(
        "STAGE2_DONE fix_passes={fix_passes}/28 mutant_passes={mutant_passes}/4 wall_s={:.3} live_runs={runs} violations={}",
        start.elapsed().as_secs_f64(),
        violations.len()
    );
    ngspice::assert_budget_kept();
    assert_stage2(&jobs, &results);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh): Fix C4 Stage 2 1536-cycle coupled DC+k=1 validation matrix"]
fn c4_stage2_1536_validation() {
    let start = Instant::now();
    let b = MultiBench::load().expect("four-rail calibration");
    let modes = b
        .measure_modes()
        .expect("live 64-cycle 4x4 + 3x3 mode calibration");
    let ctl = fix_c4_cm3(modes.g_end64, modes.g_cm3_end64);
    let mutant = fix_c4(diagonal(modes.g_end64));
    println!(
        "C4_STAGE2_1536_CONFIG step_v={:e} step_v_diff={:e} p_dc={} d_dc={} p_diff={} hold_cm={} hold_diff={} quant=Normalized G_end64={:?} cm_h1={:?}",
        ctl.step_v,
        ctl.step_v_diff,
        ctl.p_dc,
        ctl.d_dc,
        ctl.p_diff,
        ctl.hold_cm,
        ctl.hold_diff,
        ctl.conductance,
        ctl.cm_h1
    );
    let jobs = stage2_jobs(ctl, mutant);
    let results = run_jobs(&b, &jobs, 1536);
    let fix_passes = results[..7].iter().flatten().filter(|r| passes(r)).count();
    let mutant_passes = results[7].iter().filter(|r| passes(r)).count();
    for i in 0..4 {
        println!(
            "MUTANT_1536 phi{} rms_ratio={:.6} fix_rms_mV={:.6} mutant_rms_mV={:.6}",
            2 * i,
            results[7][i].steady_dv0_rms / results[1][i].steady_dv0_rms,
            results[1][i].steady_dv0_rms * 1e3,
            results[7][i].steady_dv0_rms * 1e3
        );
    }
    let (runs, violations) = ngspice::audit();
    println!(
        "STAGE2_1536_DONE fix_passes={fix_passes}/28 mutant_passes={mutant_passes}/4 wall_s={:.3} live_runs={runs} violations={}",
        start.elapsed().as_secs_f64(),
        violations.len()
    );
    ngspice::assert_budget_kept();
    assert_stage2_1536(&jobs, &results);
}
