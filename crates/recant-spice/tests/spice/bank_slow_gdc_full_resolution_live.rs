use super::FINE_CYCLES;
use recant_spice::bank::Design;
use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_slow::Acc;
use recant_spice::bank_slow_gdc::{DcController, GdcConfig};
use recant_spice::bank_slow_gdc_bench::ACQUIRE_BAND;
use recant_spice::bank_slow_gdc_bench::{LOOP, Stimulus};
use recant_spice::bank_slow_gdc_deck::CLOSED_STEPS;
use recant_spice::bank_slow_gdc_full::{FullBench, FullRun};
use recant_spice::ngspice;
use std::time::Instant;

fn counters(d: &Design, run: &FullRun) -> Vec<Acc> {
    run.cycles
        .chunks(LOOP.m)
        .enumerate()
        .map(|(segment, part)| {
            let mut acc = Acc::default();
            for (i, cycle) in part.iter().enumerate() {
                let n = segment * LOOP.m + i;
                for (j, v) in cycle.strobed.iter().enumerate() {
                    LOOP.count(d, &mut acc, n, j, LOOP.decide(d, 0, n, j, *v));
                }
            }
            acc
        })
        .collect()
}

fn dc_difference(coarse: &FullRun, fine: &FullRun, len: usize) -> (f64, f64) {
    let diffs: Vec<_> = coarse.cycles[..len]
        .iter()
        .zip(&fine.cycles[..len])
        .map(|(a, b)| (a.v[0].re - b.v[0].re).abs())
        .collect();
    (
        diffs.iter().copied().fold(0.0, f64::max),
        (diffs.iter().map(|x| x * x).sum::<f64>() / len as f64).sqrt(),
    )
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn full_chain_resolution_decision_audit() {
    let start = Instant::now();
    let bench = FullBench::load().expect("full-chain calibration");
    let cfg = GdcConfig::new(bench.plant.g_dc);
    let runs = std::thread::scope(|scope| {
        let handles: Vec<_> = [CLOSED_STEPS, 2 * CLOSED_STEPS]
            .into_iter()
            .map(|steps| {
                let bench = &bench;
                scope.spawn(recant_meter::carry(move || {
                    let clock = Instant::now();
                    let run = bench
                        .run_closed_loop(
                            DcController::Gdc(cfg),
                            Stimulus { dv0_init: 1e-3, ..Stimulus::default() },
                            (128, 0, steps),
                            |done, _, dc| println!("AUDIT_PROGRESS steps={steps} cycles={done}/128 mean_mV={:+.9} wall_s={:.3}", dc * 1e3, clock.elapsed().as_secs_f64()),
                        )
                        .expect("live resolution audit");
                    println!("AUDIT_RUN steps={steps} wall_s={:.3} restart_V={:.9e}", clock.elapsed().as_secs_f64(), run.summary.max_restart_jump);
                    run
                }))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    let d = &bench.plant.design;
    let (a, b) = (counters(d, &runs[0]), counters(d, &runs[1]));
    println!(
        "| Update boundary | 2048 DC count | 4096 DC count | 2048 harmonic counts | 4096 harmonic counts |"
    );
    println!("|---|---|---|---|---|");
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        println!(
            "| {} | {} | {} | {:?} | {:?} |",
            (i + 1) * LOOP.m,
            x.dc,
            y.dc,
            x.k,
            y.k
        );
    }
    let first = a
        .iter()
        .zip(&b)
        .position(|(a, b)| a.dc.signum() != b.dc.signum())
        .map(|n| (n + 1) * LOOP.m);
    println!(
        "AUDIT first_DC_sign_split={first:?} d0_nA={:.9} static_quantum_mV={:.9}",
        cfg.d0(d, &LOOP) * 1e9,
        cfg.d0(d, &LOOP) / cfg.g_dc * 1e3
    );
    for len in [32, 64, 96, 128] {
        let (max, rms) = dc_difference(&runs[0], &runs[1], len);
        println!(
            "AUDIT_PREFIX cycles={len} max_DC_mV={:.9} rms_DC_mV={:.9}",
            max * 1e3,
            rms * 1e3
        );
    }
    println!("AUDIT wall_s={:.3}", start.elapsed().as_secs_f64());
    ngspice::assert_budget_kept();
    let (max, rms) = dc_difference(&runs[0], &runs[1], 64);
    assert!(
        max < 0.025e-3 && rms < 0.01e-3,
        "pre-flip DC: {max:e}, {rms:e}"
    );
    assert!(runs.iter().all(|r| r.summary.max_restart_jump < 1e-12));
}

pub(super) fn compare(coarse: &FullRun, fine: &FullRun, design: &recant_spice::bank::Design) {
    let vhalf = 0.5 * design.pick.vdd;
    let low = &coarse.cycles[..FINE_CYCLES];
    let high = &fine.cycles;
    let max_dc = low
        .iter()
        .zip(high)
        .map(|(a, b)| (a.v[0].re - b.v[0].re).abs())
        .fold(0.0, f64::max);
    let rms_dc = (low
        .iter()
        .zip(high)
        .map(|(a, b)| (a.v[0].re - b.v[0].re).powi(2))
        .sum::<f64>()
        / FINE_CYCLES as f64)
        .sqrt();
    println!(
        "RESOLUTION cycles={FINE_CYCLES} max_DC_difference_mV={:.9} RMS_DC_difference_mV={:.9}",
        max_dc * 1e3,
        rms_dc * 1e3
    );
    println!(
        "| Transient cycles | 1x mean dV0 mV | 2x mean dV0 mV | 1x worst band % | 2x worst band % |"
    );
    println!("|---|---|---|---|---|");
    for first in (0..FINE_CYCLES).step_by(32) {
        let values = |run: &[recant_spice::bank_slow_run::Cycle]| {
            let part = &run[first..first + 32];
            (
                part.iter().map(|y| y.v[0].re - vhalf).sum::<f64>() / 32.0,
                part.iter().map(|y| y.band).fold(0.0, f64::max),
            )
        };
        let (a, b) = (values(low), values(high));
        println!(
            "| {first}..{} | {:+.6} | {:+.6} | {:.6} | {:.6} |",
            first + 32,
            a.0 * 1e3,
            b.0 * 1e3,
            a.1 * 100.0,
            b.1 * 100.0
        );
    }
    let acq = |run: &[recant_spice::bank_slow_run::Cycle]| match run
        .iter()
        .rposition(|y| (y.v[0].re - vhalf).abs() > ACQUIRE_BAND)
    {
        None => Some(0),
        Some(n) if n + 1 < run.len() => Some(n + 1),
        Some(_) => None,
    };
    println!(
        "RESOLUTION prefix_acquire_1x={:?} prefix_acquire_2x={:?}",
        acq(low),
        acq(high)
    );
    println!("| Common-prefix metric (192 cycles) | 2048 steps/cycle | 4096 steps/cycle |");
    println!("|---|---|---|");
    let metrics = |run: &[recant_spice::bank_slow_run::Cycle]| {
        let rms = (run.iter().map(|y| (y.v[0].re - vhalf).powi(2)).sum::<f64>() / run.len() as f64)
            .sqrt();
        let band = run.iter().map(|y| y.band).fold(0.0, f64::max);
        let mut amp = 0.0_f64;
        let mut phase = 0.0_f64;
        for y in run {
            for (_, a, p) in recant_spice::bank_cosim::errors(design, &y.v) {
                amp = amp.max(a.abs());
                phase = phase.max(p.abs());
            }
        }
        [rms * 1e3, band * 100.0, amp * 100.0, phase]
    };
    let (a, b) = (metrics(low), metrics(high));
    for (i, name) in [
        "DC RMS (mV)",
        "Worst band (%)",
        "Worst amplitude (%)",
        "Worst phase (deg)",
    ]
    .iter()
    .enumerate()
    {
        println!("| {name} | {:.9} | {:.9} |", a[i], b[i]);
    }
    let (pre_max, pre_rms) = dc_difference(coarse, fine, 64);
    let (a, b) = (counters(design, coarse), counters(design, fine));
    let first = a
        .iter()
        .zip(&b)
        .position(|(a, b)| a.dc.signum() != b.dc.signum())
        .map(|n| (n + 1) * LOOP.m);
    println!(
        "RESOLUTION pre_64_max_mV={:.9} pre_64_rms_mV={:.9} first_DC_sign_split={first:?}",
        pre_max * 1e3,
        pre_rms * 1e3
    );
    assert!(
        pre_max < 0.025e-3 && pre_rms < 0.01e-3,
        "pre-flip DC: {pre_max:e}, {pre_rms:e}"
    );
    assert_eq!(first, Some(64), "measured discrete DC decision sensitivity");
    assert!(
        fine.summary.worst_band < WAVE_MARGIN,
        "fine transient margin"
    );
    assert!(fine.summary.max_restart_jump < 1e-12);
}
