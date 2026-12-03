use recant_spice::bank_slow_gdc::c_dc;
use recant_spice::bank_slow_gdc_deck::CLOSED_STEPS;
use recant_spice::bank_slow_gdc_full::state_jump;
use recant_spice::bank_slow_gdc_multi::MultiBench;
use recant_spice::ngspice;
use std::time::Instant;

fn calibration(b: &MultiBench) {
    println!(
        "CAL devices=304 NMOS=184 PMOS=120 banked_rails=4 block_nodes={} C_DC_pF={:.9}",
        b.block_nodes,
        c_dc(&b.design) * 1e12
    );
    for i in 0..4 {
        println!(
            "CAL phi{} G_dc_mS={:?} G_fast_mS={:.9} tau_cycles={:.9} R={} C_block_fF={:.9}",
            2 * i,
            b.g_dc[i].map(|v| v * 1e3),
            b.g_fast[i] * 1e3,
            b.tau[i],
            b.splits[i].replicas,
            b.splits[i].c_block * 1e15
        );
        assert!(b.g_dc[i][i] > 0.7e-3 && b.g_dc[i][i] < 1.2e-3);
    }
    let diag = std::array::from_fn::<_, 4, _>(|i| b.g_dc[i][i]);
    let spread = (diag.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - diag.iter().copied().fold(f64::INFINITY, f64::min))
        / (diag.iter().sum::<f64>() / 4.0);
    println!("CAL diagonal_spread_fraction={spread:.9}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh): ngspice 45.2 four-rail pilot"]
fn multi_rail_pilot() {
    let clock = Instant::now();
    let b = MultiBench::load().expect("live four-rail calibration");
    calibration(&b);
    let a = b
        .segment(&b.eq, [0.0; 4], (32, 0, CLOSED_STEPS), None, [0.0; 4])
        .unwrap();
    println!(
        "PILOT cycles=32 steps={CLOSED_STEPS} RSS_bytes={} wall_s={:.6} matrix_serial_s={:.3} matrix_10_workers_s={:.3}",
        a.peak,
        a.wall,
        a.wall * 32.0 * 10.0,
        a.wall * 32.0
    );
    assert!(a.peak > 0);
    let (c, long) = std::thread::scope(|scope| {
        let restart = scope.spawn(recant_meter::carry(|| {
            let s = b
                .segment(
                    &b.eq,
                    [0.0; 4],
                    (32, 32, CLOSED_STEPS),
                    Some(&a.end),
                    [0.0; 4],
                )
                .unwrap();
            println!("PILOT restart_32 wall_s={:.6} RSS_bytes={}", s.wall, s.peak);
            s
        }));
        let continuous = scope.spawn(recant_meter::carry(|| {
            let s = b
                .segment(&b.eq, [0.0; 4], (64, 0, CLOSED_STEPS), None, [0.0; 4])
                .unwrap();
            println!(
                "PILOT continuous_64 wall_s={:.6} RSS_bytes={}",
                s.wall, s.peak
            );
            s
        }));
        (restart.join().unwrap(), continuous.join().unwrap())
    });
    let jump = state_jump(&a.end, &c.start).unwrap();
    let end = state_jump(&long.end, &c.end).unwrap();
    for i in 0..4 {
        let dc = long.cycles[i]
            .iter()
            .zip(a.cycles[i].iter().chain(&c.cycles[i]))
            .map(|(a, b)| (a.v[0].re - b.v[0].re).abs())
            .fold(0.0, f64::max);
        println!(
            "CONTINUITY phi{} nodes={} jump_V={jump:e} end_V={end:e} max_cycle_DC_difference_V={dc:e}",
            i * 2,
            a.end.len()
        );
        assert!(dc <= 1e-6, "phi{} DC discontinuity {dc:e}", i * 2);
    }
    println!("PILOT complete wall_s={:.3}", clock.elapsed().as_secs_f64());
    assert!(jump <= 1e-12, "restart jump {jump:e}");
    assert!(end <= 2.5e-5, "end error {end:e}");
    let (runs, violations) = ngspice::audit();
    println!("BUDGET live_runs={runs} violations={}", violations.len());
    ngspice::assert_budget_kept();
}

use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_slow_gdc::{DcController, GdcConfig};
use recant_spice::bank_slow_gdc_bench::RunSummary;

struct Job {
    name: &'static str,
    controllers: [DcController; 4],
    offsets: [f64; 4],
    drift: [f64; 4],
    seed: u64,
}

fn acquired(r: &RunSummary) -> bool {
    r.acquire_cycle.is_some()
        && r.held.is_some()
        && r.steady_dv0_rms < 0.18e-3
        && r.exits_after_acquire == 0
        && r.tail_out == 0
        && r.worst_band <= WAVE_MARGIN
        && r.max_restart_jump <= 1e-12
}

fn assert_breakdown(results: &[[RunSummary; 4]]) {
    assert_eq!(results.len(), 10);
    let passes: Vec<_> = results.iter().map(|rs| rs.map(|r| acquired(&r))).collect();
    let fixed = [0, 2, 3, 4, 5, 6, 7];
    let count = fixed
        .iter()
        .flat_map(|&i| passes[i])
        .filter(|&pass| pass)
        .count();
    assert_eq!(count, 0, "independent Fix C3 acquisition passes / 28");
    for r in results.iter().flatten() {
        assert!(r.max_restart_jump <= 1e-12);
    }
    for i in [0, 3, 4, 5] {
        for r in &results[i] {
            assert!(r.steady_dv0_rms > 1e-3 && r.worst_band > WAVE_MARGIN);
        }
    }
    for r in &results[7][1..] {
        assert!(r.steady_dv0_rms > 1e-3 && r.tail_out > 0);
    }
    for i in 0..4 {
        let frozen = &results[1][i];
        assert!(frozen.tail_out == 0 && frozen.worst_band < WAVE_MARGIN);
        assert!(frozen.steady_dv0_rms > 0.18e-3);
        assert!(results[0][i].steady_dv0_rms > 20.0 * frozen.steady_dv0_rms);
        assert!(!passes[8][i] && results[8][i].steady_dv0_rms > 0.5e-3);
        let (base, mutant) = (&results[3][i], &results[9][i]);
        assert!(!passes[9][i] && mutant.steady_dv0_rms > 1e-3);
        assert!(mutant.steady_dv0_p2p > 1.3 * base.steady_dv0_p2p);
    }
    assert!(results[9].iter().any(|r| r.worst_band > WAVE_MARGIN));
}

fn row(job: &Job, i: usize, r: &RunSummary, wall: f64) {
    println!(
        "| {} | {} | phi{} | 1024 | 2048 | {:+.6} | {:+.6} | {:.6} | {:.6} | {:.6} | {:?} | {:?} | {} | {} | {:.6} | {:.6} (k={}) | {:.6} (k={}) | {:.9e} | {:.3} |",
        job.name,
        job.seed,
        i * 2,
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

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh): ngspice 45.2 four-rail acquisition matrix"]
fn multi_rail_acquisition_matrix() {
    let clock = Instant::now();
    let b = MultiBench::load().expect("four-rail calibration");
    calibration(&b);
    let fix = std::array::from_fn(|i| DcController::Gdc(GdcConfig::new(b.g_dc[i][i])));
    let mutant =
        std::array::from_fn(|i| DcController::Gdc(GdcConfig::with_p_dc(b.g_dc[i][i], 2.0)));
    let checker = [1e-3, -1e-3, 1e-3, -1e-3];
    let job = |name, controllers, offsets, drift, seed| Job {
        name,
        controllers,
        offsets,
        drift,
        seed,
    };
    let jobs = [
        job("Fix C3 nominal", fix, [0.0; 4], [0.0; 4], 0),
        job(
            "Frozen nominal",
            [DcController::Frozen; 4],
            [0.0; 4],
            [0.0; 4],
            0,
        ),
        job("Fix C3 common +1mV", fix, [1e-3; 4], [0.0; 4], 0),
        job("Fix C3 checker", fix, checker, [0.0; 4], 0),
        job("Fix C3 checker", fix, checker, [0.0; 4], 1),
        job("Fix C3 checker", fix, checker, [0.0; 4], 2),
        job("Fix C3 phi0 +1mV", fix, [1e-3, 0.0, 0.0, 0.0], [0.0; 4], 0),
        job(
            "Fix C3 phi0 +0.5uA",
            fix,
            [0.0; 4],
            [0.5e-6, 0.0, 0.0, 0.0],
            0,
        ),
        job(
            "Frozen checker",
            [DcController::Frozen; 4],
            checker,
            [0.0; 4],
            0,
        ),
        job("p_dc=2 checker", mutant, checker, [0.0; 4], 0),
    ];
    println!(
        "| Case | Seed | Rail | Cycles | Steps/cycle | Init mV | Tail mean mV | Tail RMS mV | Tail peak mV | Tail p2p mV | Acquire cycle | Hold cycle | Exits | Tail out / 128 | Band % | Amp % | Phase deg | Restart V | Case wall s |"
    );
    let results: Vec<_> = std::thread::scope(|scope| {
        let hs: Vec<_> = jobs.iter().map(|job| { let b = &b; scope.spawn(recant_meter::carry(move || {
            let start = Instant::now();
            let result = b.run_closed_loop(job.controllers, job.offsets, job.drift, (1024, job.seed), |done, held, mean, band| {
                println!("PROGRESS {} seed={} cycles={done}/1024 held={held:?} mean_mV=[{:+.6},{:+.6},{:+.6},{:+.6}] worst_band_pct={:.6} wall_s={:.3}", job.name, job.seed, mean[0]*1e3, mean[1]*1e3, mean[2]*1e3, mean[3]*1e3, band*100.0, start.elapsed().as_secs_f64());
            }).unwrap_or_else(|e| panic!("{} seed={}: {e}", job.name, job.seed));
            for (i,r) in result.iter().enumerate() { row(job, i, r, start.elapsed().as_secs_f64()); }
            result
        })) }).collect();
        hs.into_iter()
            .map(|h| h.join().expect("multi-rail matrix worker"))
            .collect()
    });
    println!(
        "MATRIX complete cases=10 rail_runs=40 cycles_per_rail=1024 wall_s={:.3}",
        clock.elapsed().as_secs_f64()
    );
    for i in 0..4 {
        println!(
            "MUTANT phi{} RMS_ratio={:.9} p2p_ratio={:.9}",
            i * 2,
            results[9][i].steady_dv0_rms / results[3][i].steady_dv0_rms,
            results[9][i].steady_dv0_p2p / results[3][i].steady_dv0_p2p
        );
    }
    let (runs, violations) = ngspice::audit();
    println!("BUDGET live_runs={runs} violations={}", violations.len());
    ngspice::assert_budget_kept();
    assert_breakdown(&results);
}
