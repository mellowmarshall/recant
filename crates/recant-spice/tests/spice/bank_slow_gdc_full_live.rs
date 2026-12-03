use recant_spice::bank_slow_gdc_deck::{CAL_STEPS, CLOSED_STEPS};
use recant_spice::bank_slow_gdc_full::{FullBench, state_jump};
use recant_spice::ngspice;
use std::time::Instant;

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn full_chain_segment_timing_and_continuity() {
    let begin = Instant::now();
    let bench = FullBench::load().expect("full-chain calibration");
    let p = &bench.plant;
    println!(
        "CAL R={} C_block_fF={:.9} G_dc_mS={:.9} G_fast_mS={:.9} tau_cycles={:.9} block_nodes={} wall_s={:.3}",
        p.split.replicas,
        p.split.c_block * 1e15,
        p.g_dc * 1e3,
        bench.g_fast * 1e3,
        bench.tau_dc_cyc0,
        bench.block_nodes,
        begin.elapsed().as_secs_f64()
    );
    let clock = Instant::now();
    let a = bench
        .segment(&p.eq_drive, 0.0, (32, 0, CLOSED_STEPS), None)
        .unwrap();
    println!(
        "PILOT cycles=32 steps={CLOSED_STEPS} wall_s={:.3}",
        clock.elapsed().as_secs_f64()
    );
    let b = bench
        .segment(
            &p.eq_drive,
            0.0,
            (32, 32, CLOSED_STEPS),
            Some((&a.end, 0.0)),
        )
        .unwrap();
    let long = bench
        .segment(&p.eq_drive, 0.0, (64, 0, CLOSED_STEPS), None)
        .unwrap();
    let jump = state_jump(&a.end, &b.start).unwrap();
    let end = state_jump(&long.end, &b.end).unwrap();
    let dc = long
        .cycles
        .iter()
        .zip(a.cycles.iter().chain(&b.cycles))
        .map(|(a, b)| (a.v[0].re - b.v[0].re).abs())
        .fold(0.0, f64::max);
    println!(
        "CONTINUITY nodes={} restart_jump_V={jump:e} single_vs_split_end_V={end:e} max_dc_difference_V={dc:e} wall_s={:.3}",
        a.end.len(),
        begin.elapsed().as_secs_f64()
    );
    assert!(jump < 1e-6, "restart {jump:e}");
    assert!(end < 1e-5, "end difference {end:e}");
    assert!(dc < 1e-6, "DC difference {dc:e}");
    ngspice::assert_budget_kept();
}

use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_slow_gdc::{DcController, GdcConfig, c_dc};
use recant_spice::bank_slow_gdc_bench::{RunSummary, Stimulus, SymtreeBench};
use recant_spice::bank_slow_gdc_full::FullRun;

const MATRIX_WORKERS: usize = 8;
const CHECK_WORKERS: usize = 4;
const CYCLES: usize = 1024;
const FINE_CYCLES: usize = 192;

struct Job {
    name: &'static str,
    label: &'static str,
    ctl: DcController,
    stim: Stimulus,
    seed: u64,
    cycles: usize,
    steps: usize,
}

fn row(job: &Job, r: &RunSummary, wall: f64) {
    println!(
        "| {} | {} | {} | {} | {} | {:+.6} | {:+.6} | {:.6} | {:.6} | {:.6} | {:?} | {:?} | {} | {} | {:.6} | {:.6} (k={}) | {:.6} (k={}) | {:.9e} | {:.3} |",
        job.name,
        job.label,
        job.seed,
        job.cycles,
        job.steps,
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
        wall
    );
}

fn batch(bench: &FullBench, jobs: &[Job], workers: usize) -> Vec<FullRun> {
    jobs.chunks(workers)
        .flat_map(|chunk| {
            std::thread::scope(|scope| {
                let workers: Vec<_> = chunk
                    .iter()
                    .map(|job| {
                        scope.spawn(recant_meter::carry(move || {
                            let clock = Instant::now();
                            let result = bench
                                .run_closed_loop(
                                    job.ctl,
                                    job.stim,
                                    (job.cycles, job.seed, job.steps),
                                    |done, held, dc| println!("PROGRESS {} / {} seed={} cycles={done}/{} held={held:?} segment_mean_mV={:+.6} wall_s={:.3}", job.name, job.label, job.seed, job.cycles, dc*1e3, clock.elapsed().as_secs_f64()),
                                )
                                .unwrap_or_else(|e| {
                                    panic!("{}/{}/{}: {e}", job.name, job.label, job.seed)
                                });
                            row(job, &result.summary, clock.elapsed().as_secs_f64());
                            result
                        }))
                    })
                    .collect();
                workers
                    .into_iter()
                    .map(|h| h.join().expect("full-chain loop worker"))
                    .collect::<Vec<_>>()
            })
        })
        .collect()
}

fn acquired(r: &RunSummary) -> bool {
    r.acquire_cycle.is_some()
        && r.held.is_some()
        && r.steady_dv0_rms < 0.18e-3
        && r.exits_after_acquire == 0
        && r.tail_out == 0
        && r.worst_band <= WAVE_MARGIN
        && r.max_restart_jump < 1e-6
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn full_chain_acquisition_mutant_and_resolution() {
    let start = Instant::now();
    let bench = FullBench::load().expect("full-chain calibration");
    let g = bench.plant.g_dc;
    let cfg = GdcConfig::new(g);
    assert!(g > 0.70e-3 && g < 1.20e-3);
    assert_eq!(
        cfg.p_dc(
            &bench.plant.design,
            &recant_spice::bank_slow_gdc_bench::LOOP
        ),
        0.0
    );
    let fix = DcController::Gdc(cfg);
    let mutant = DcController::Gdc(GdcConfig::with_p_dc(g, 2.0));
    println!(
        "FULL PLANT G_dc_mS={:.9} G_fast_mS={:.9} tau_cycles={:.9} C_DC_pF={:.9} R={} block_nodes={}",
        g * 1e3,
        bench.g_fast * 1e3,
        bench.tau_dc_cyc0,
        c_dc(&bench.plant.design) * 1e12,
        bench.plant.split.replicas,
        bench.block_nodes
    );
    println!(
        "| Case | Controller | Seed | Cycles | Steps/cycle | Init mV | Tail mean mV | Tail RMS mV | Tail peak mV | Tail p2p mV | Acquire cycle | Held cycle | Exits | Tail out / 128 | Band % | Amp % | Phase deg | Restart V | Wall s |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let cases = [
        ("offset 0 mV", Stimulus::default()),
        (
            "offset +0.38 mV",
            Stimulus {
                dv0_init: 0.38e-3,
                ..Stimulus::default()
            },
        ),
        (
            "offset +1.00 mV",
            Stimulus {
                dv0_init: 1e-3,
                ..Stimulus::default()
            },
        ),
        (
            "drift +0.50 uA",
            Stimulus {
                i_drift: 0.5e-6,
                ..Stimulus::default()
            },
        ),
    ];
    let mut jobs = Vec::new();
    for (name, stim) in cases {
        for (label, ctl) in [("Frozen", DcController::Frozen), ("Fix C3", fix)] {
            jobs.push(Job {
                name,
                label,
                ctl,
                stim,
                seed: 0,
                cycles: CYCLES,
                steps: CLOSED_STEPS,
            });
        }
    }
    let (name, stim) = cases[2];
    for seed in [1, 2] {
        jobs.push(Job {
            name,
            label: "Fix C3",
            ctl: fix,
            stim,
            seed,
            cycles: CYCLES,
            steps: CLOSED_STEPS,
        });
    }
    jobs.push(Job {
        name,
        label: "p_dc=2",
        ctl: mutant,
        stim,
        seed: 0,
        cycles: CYCLES,
        steps: CLOSED_STEPS,
    });
    jobs.push(Job {
        name,
        label: "Fix C3 2x steps",
        ctl: fix,
        stim,
        seed: 0,
        cycles: FINE_CYCLES,
        steps: CLOSED_STEPS * 2,
    });
    let mut results = batch(&bench, &jobs[..8], MATRIX_WORKERS);
    results.extend(batch(&bench, &jobs[8..], CHECK_WORKERS));
    let compact = SymtreeBench::load_shunt(g).expect("compact comparison plant");
    println!(
        "COMPACT G_dc_mS={:.9} R={}",
        compact.g_dc * 1e3,
        compact.split.replicas
    );
    let clock = Instant::now();
    let shunt = compact
        .run_closed_loop(
            DcController::Gdc(GdcConfig::new(compact.g_dc)),
            stim,
            (CYCLES, 0),
        )
        .unwrap();
    let comparison = Job {
        name,
        label: "compact Fix C3 (2048)",
        ctl: fix,
        stim,
        seed: 0,
        cycles: CYCLES,
        steps: CLOSED_STEPS,
    };
    row(&comparison, &shunt, clock.elapsed().as_secs_f64());
    println!("BATCH wall_s={:.3}", start.elapsed().as_secs_f64());
    ngspice::assert_budget_kept();
    resolution_audit::compare(&results[5], &results[11], &bench.plant.design);
    let failures: Vec<_> = jobs
        .iter()
        .zip(&results)
        .filter(|(job, r)| job.label == "Fix C3" && !acquired(&r.summary))
        .map(|(j, r)| (j.name, j.seed, r.summary))
        .collect();
    assert!(
        failures.is_empty(),
        "full-chain acquisition failures: {failures:?}"
    );
    for (job, r) in jobs.iter().zip(&results) {
        assert!(
            r.summary.max_restart_jump < 1e-6,
            "{}: {:?}",
            job.name,
            r.summary
        );
    }
    for i in [0, 4, 6] {
        let (frozen, fixed) = (&results[i].summary, &results[i + 1].summary);
        assert!(
            frozen.acquire_cycle.is_none()
                && frozen.held.is_none()
                && frozen.steady_dv0_rms > 4.0 * fixed.steady_dv0_rms,
            "control frozen={frozen:?}, fixed={fixed:?}"
        );
    }
    let cancellation = &results[2].summary;
    assert!(
        acquired(cancellation)
            && results[0].summary.steady_dv0_mean < 0.0
            && cancellation.steady_dv0_mean.abs() < results[0].summary.steady_dv0_mean.abs(),
        "measured +0.38 mV frozen counterexample: {cancellation:?}"
    );
    let (base, mutated) = (&results[5].summary, &results[10].summary);
    assert!(
        mutated.steady_dv0_p2p > 1.5 * base.steady_dv0_p2p
            && mutated.steady_dv0_rms > base.steady_dv0_rms,
        "mutant: base={base:?}, mutant={mutated:?}"
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn full_chain_step_pilot() {
    let bench = FullBench::load().unwrap();
    let p = &bench.plant;
    let mut drive = p.eq_drive.clone();
    drive.dc += p.g_dc * 1e-3;
    let runs = std::thread::scope(|scope| {
        let hs: Vec<_> = [CAL_STEPS, CLOSED_STEPS]
            .into_iter()
            .map(|steps| {
                let (b, d) = (&bench, &drive);
                scope.spawn(recant_meter::carry(move || {
                    let clock = Instant::now();
                    let run = b
                        .segment(d, 0.0, (32, 0, steps), Some((&[], 1e-3)))
                        .unwrap();
                    println!(
                        "STEP PILOT steps={steps} cycles=32 wall_s={:.3}",
                        clock.elapsed().as_secs_f64()
                    );
                    run
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (a, b) = (&runs[0], &runs[1]);
    let dc = a
        .cycles
        .iter()
        .zip(&b.cycles)
        .map(|(x, y)| (x.v[0].re - y.v[0].re).abs())
        .fold(0.0, f64::max);
    let rms = (a
        .cycles
        .iter()
        .zip(&b.cycles)
        .map(|(x, y)| (x.v[0].re - y.v[0].re).powi(2))
        .sum::<f64>()
        / 32.0)
        .sqrt();
    let harmonic = a
        .cycles
        .iter()
        .zip(&b.cycles)
        .flat_map(|(x, y)| x.v.iter().zip(&y.v).map(|(x, y)| (*x - *y).abs()))
        .fold(0.0, f64::max);
    for (steps, r) in [CAL_STEPS, CLOSED_STEPS].iter().zip(&runs) {
        let mean = r
            .cycles
            .iter()
            .map(|y| y.v[0].re - 0.5 * p.design.pick.vdd)
            .sum::<f64>()
            / 32.0;
        let band = r.cycles.iter().map(|y| y.band).fold(0.0, f64::max);
        println!(
            "STEP PILOT steps={steps} mean_DC_mV={:.9} worst_band_pct={:.9}",
            mean * 1e3,
            band * 100.0
        );
    }
    println!(
        "STEP PARITY max_DC_mV={:.9} RMS_DC_mV={:.9} max_harmonic_mV={:.9} end_state_difference_V={:.9e}",
        dc * 1e3,
        rms * 1e3,
        harmonic * 1e3,
        state_jump(&a.end, &b.end).unwrap()
    );
    assert!(dc < 0.1e-3 && rms < 0.05e-3);
    ngspice::assert_budget_kept();
}

#[path = "bank_slow_gdc_full_resolution_live.rs"]
mod resolution_audit;
