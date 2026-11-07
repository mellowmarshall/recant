//! The harmonic bank driving a transistor-level 2LAL load in ngspice
//! (issue #295; src/bank_cosim.rs, src/bank_cosim_run.rs) at both #290
//! picks, TT 25 °C, SRAM devices, the median #17 wire. Run with
//! `cargo test --release -p recant-spice --test bank_cosim -- --ignored --nocapture`.
//! The ngspice runs go through a run store in cargo's test scratch
//! directory ([`STORE`]), keyed by each deck's fingerprint: a stopped test
//! resumes. The store keeps waveform columns; every analysis runs again.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_run::{
    self as run, COSIM_WAVES, Eta, PickRun, alternating_base, clock_ratio, feed, measure,
    open_loop, per_cycle_c, rail_ratio,
};
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};

/// The smallest data dependence the test accepts: the spread of the
/// block's per-cycle load over every pattern's cycles, fraction of its
/// mean (measured 2026-11-07, see the PR).
const MIN_SPREAD: f64 = 0.005;

/// The run store.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The largest distance of the rail's mean from `Vdd/2` the locked drives
/// may show, fraction of `Vdd` (the sustainer's DC term holds it; without
/// it the block's net charge moves the mean by about 3% per cycle).
const DC_TOL: f64 = 0.005;

/// Pattern waves of the longer constant-data run.
const LONG_WAVES: usize = 20;

fn run_pick(i: usize, cosims: &[(Pattern, bool)], waves: usize) -> PickRun {
    measure(&asap7::tools_dir(), STORE.as_ref(), i, cosims, waves).unwrap()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// The block's per-cycle loads of every pattern, the random mean, and
/// their spread over all cycles (fraction of the random mean).
fn loads(r: &PickRun) -> (Vec<(Pattern, Vec<f64>)>, f64, f64) {
    let per: Vec<(Pattern, Vec<f64>)> = r
        .blocks
        .iter()
        .map(|b| (b.pattern, per_cycle_c(&r.design, &b.cycles)))
        .collect();
    let rnd = per
        .iter()
        .find(|p| p.0 == Pattern::Random)
        .map(|p| mean(&p.1));
    let rnd = rnd.expect("a random run");
    let all: Vec<f64> = per.iter().flat_map(|p| p.1.iter().copied()).collect();
    let (lo, hi) = all
        .iter()
        .fold((f64::MAX, f64::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
    (per, rnd, (hi - lo) / rnd)
}

fn print_blocks(r: &PickRun) {
    let d = &r.design;
    eprintln!(
        "## {} — the block on the target wave (cycles 1–{})",
        d.pick.name,
        r.blocks[0].cycles.len()
    );
    eprintln!(
        "| pattern | functional | tolerance used | C_blk per cycle, fF (mean, min–max) | delivered / recovered per cycle, fJ | net charge per cycle, fC | net / delivered: φ3, all eight clocks |"
    );
    eprintln!("|---|---|---|---|---|---|---|");
    for b in &r.blocks {
        let c = per_cycle_c(d, &b.cycles);
        let (lo, hi) = c
            .iter()
            .fold((f64::MAX, f64::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
        let del = mean(&b.cycles.iter().map(|x| x.delivered).collect::<Vec<_>>());
        let rec = mean(&b.cycles.iter().map(|x| x.recovered).collect::<Vec<_>>());
        let q = mean(&b.cycles.iter().map(|x| x.i[0].re).collect::<Vec<_>>()) / d.pick.f;
        eprintln!(
            "| {} | {} | {:.3} | {:.4} ({:.4}–{:.4}) | {:.4} / {:.4} | {:+.5} | {:.4}, {:.4} |",
            b.pattern.name(),
            b.outcome.functional(),
            b.outcome.used(),
            mean(&c) * 1e15,
            lo * 1e15,
            hi * 1e15,
            del * 1e15,
            rec * 1e15,
            q * 1e15,
            1.0 - rec / del,
            clock_ratio(&b.outcome)
        );
    }
    let s = r.split;
    eprintln!(
        "split: C_blk {:.4} fF, {} replicas ({:.2} pF real), rest {:.2} pF R–C (τ {:.2} ps); #18 stage {:.4} fF, {} stages per phase",
        s.c_block * 1e15,
        s.replicas,
        s.replicas as f64 * s.c_block * 1e12,
        s.rest.c * 1e12,
        s.rest.tau * 1e12,
        r.stage.c * 1e15,
        r.stage.count()
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_block_is_functional_and_its_data_dependent_load_keeps_lock() {
    for i in 0..2 {
        let r = run_pick(i, &[], COSIM_WAVES);
        print_blocks(&r);
        for b in &r.blocks {
            assert!(
                b.outcome.functional(),
                "{}: {:?}",
                b.pattern.name(),
                b.outcome
            );
        }
        let (per, c_ref, spread) = loads(&r);
        eprintln!(
            "data dependence: spread of the per-cycle load over all patterns {:.3}% of the random mean",
            100.0 * spread
        );
        assert!(
            spread > MIN_SPREAD,
            "the patterns load the rail alike: {spread}"
        );
        let ol = open_loop(&r.design, &r.split, &bc::mean_current(&r.blocks[3].cycles));
        eprintln!(
            "open loop (#18's feed-forward on the measured random load), per harmonic: (k, amplitude error, phase error °, |ΔJ|/|J| of the locked drive)"
        );
        for x in &ol {
            eprintln!("  {} {:+.4} {:+.3} {:.4}", x.0, x.1, x.2, x.3);
        }
        let alt = alternating_base(&r.stage).unwrap();
        eprintln!(
            "| pattern | base | locked cycles | first unlock | worst wave | last window | last window locked |"
        );
        eprintln!("|---|---|---|---|---|---|---|");
        // every block on the rail with the same data (correlated), and the
        // random pattern with independent data per block
        let blocks = C_REF / r.split.c_block;
        let mut cases: Vec<(String, &Vec<f64>, f64)> = per
            .iter()
            .map(|(p, c)| (format!("{}, correlated", p.name()), c, 1.0))
            .collect();
        let rnd = &per
            .iter()
            .find(|p| p.0 == Pattern::Random)
            .expect("random")
            .1;
        cases.push((
            "random, independent per block".into(),
            rnd,
            1.0 / blocks.sqrt(),
        ));
        for (p, c, scale) in &cases {
            for (name, base) in [
                ("constant C_REF", vec![C_REF]),
                ("#18 alternating classes + ballast", alt.clone()),
            ] {
                let f = feed(i, &r.stage, &base, c, c_ref, *scale);
                eprintln!(
                    "| {p} | {name} | {}/{} | {:?} | {:.5} | {:.5} | {} |",
                    f.locked, f.cycles, f.first_unlock, f.wave, f.last, f.settled
                );
                // independent random data keeps lock on every cycle
                if *scale < 1.0 {
                    assert!(f.first_unlock.is_none(), "{p} {name}: {f:?}");
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_bank_drives_the_real_block_in_lock() {
    let cosims = [
        (Pattern::Random, false),
        (Pattern::Zeros, false),
        (Pattern::Ones, false),
        (Pattern::Random, true),
    ];
    for i in 0..2 {
        let r = run_pick(i, &cosims, COSIM_WAVES);
        print_blocks(&r);
        let d = &r.design;
        let (m, m_wave, m_worst) = run::model(d, &r.stage, 64);
        eprintln!(
            "| run | functional | used | worst wave | worst |amp| error | worst |phase| error ° | balance residual / motional | η (#142 basis, eff 0.5–0.8) | clock loss / delivered | delivered / recovered per cycle, fJ |"
        );
        eprintln!("|---|---|---|---|---|---|---|---|---|---|");
        let row = |name: &str,
                   f: String,
                   wave: f64,
                   worst: &[(usize, f64, f64)],
                   bal: String,
                   e: &Eta| {
            let a = worst.iter().map(|x| x.1.abs()).fold(0.0, f64::max);
            let p = worst.iter().map(|x| x.2.abs()).fold(0.0, f64::max);
            eprintln!(
                "| {name} | {f} | {wave:.5} | {a:.5} | {p:.4} | {bal} | {:.5}–{:.5} | {:.4}–{:.4} | {:.4} / {:.4} |",
                e.eta[0],
                e.eta[1],
                e.per_delivered[1],
                e.per_delivered[0],
                e.delivered * 1e15,
                e.recovered * 1e15
            );
        };
        row(
            "#18 model, R–C rail",
            "—".into(),
            m_wave,
            &m_worst,
            "—".into(),
            &m,
        );
        for c in &r.cosims {
            let worst: Vec<(usize, f64, f64)> =
                c.cycles.iter().flat_map(|y| bc::errors(d, &y.v)).collect();
            let wave = c.cycles.iter().map(|y| y.wave).fold(0.0, f64::max);
            let res: f64 = c.cycles.iter().map(|y| y.res).sum();
            let resid: f64 = c.cycles.iter().map(|y| y.residual()).sum();
            let e = Eta::of_cosim(d, &c.cycles);
            let name = format!(
                "co-sim {}{}",
                c.pattern.name(),
                if c.model_drive {
                    ", #18 feed-forward"
                } else {
                    ", locked drive"
                }
            );
            let f = format!("{} ({:.3})", c.outcome.functional(), c.outcome.used());
            row(&name, f, wave, &worst, format!("{:+.2e}", resid / res), &e);
            let (all, rail) = (clock_ratio(&c.outcome), rail_ratio(&c.cycles));
            let b = Eta::balanced(d, &c.cycles, all);
            eprintln!(
                "    net / delivered: φ3 {:.4}, all eight clocks {:.4}; η balanced-rail {:.5}–{:.5} (one-phase {:.5}–{:.5}); clock loss / delivered balanced {:.4}–{:.4}",
                rail,
                all,
                b.eta[0],
                b.eta[1],
                e.eta[0],
                e.eta[1],
                b.per_delivered[1],
                b.per_delivered[0]
            );
            let dc = c
                .cycles
                .iter()
                .map(|y| (y.v[0].re / d.pick.vdd - 0.5).abs())
                .fold(0.0, f64::max);
            if !c.model_drive {
                assert!(dc <= DC_TOL, "{name}: the rail's mean is off by {dc}");
            }
            for (n, y) in c.cycles.iter().enumerate() {
                let e = bc::errors(d, &y.v);
                let s: Vec<String> = e
                    .iter()
                    .map(|x| format!("{}:{:+.4}/{:+.3}°", x.0, x.1, x.2))
                    .collect();
                eprintln!(
                    "    cycle {}: wave {:.5} band {:.5} dc {:.4} V {}",
                    n + 1,
                    y.wave,
                    y.band,
                    y.v[0].re,
                    s.join(" ")
                );
            }
            // #18's feed-forward on the real load is reported: it is the
            // case without the controller's correction
            if !c.model_drive {
                assert!(c.outcome.functional(), "{name}: {:?}", c.outcome);
            }
            assert!(
                resid.abs() < 0.02 * res,
                "{name}: balance {resid:e} of {res:e}"
            );
            // constant data: the locked drive holds every margin; random
            // data on every replica at once (correlated) is reported
            if !c.model_drive && c.pattern != Pattern::Random {
                let band = c.cycles.iter().map(|y| y.band).fold(0.0, f64::max);
                eprintln!("    in-band wave error {band:.5} (total {wave:.5})");
                assert!(band <= WAVE_MARGIN, "{name}: in-band wave {band}");
                for (k, a, p) in &worst {
                    assert!(
                        a.abs() <= AMP_MARGIN && p.abs() <= PHASE_MARGIN_DEG,
                        "{name}: {k} {a} {p}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_settled_drive_with_constant_data_over_more_cycles() {
    // 10 MHz, all-0, the locked drive, LONG_WAVES cycles: whether the
    // harmonics' slow movement levels off (reported)
    let r = run_pick(0, &[(Pattern::Zeros, false)], LONG_WAVES);
    let d = &r.design;
    let c = &r.cosims[0];
    eprintln!(
        "{}: all-0, locked drive, {} cycles, functional {} ({:.3})",
        d.pick.name,
        c.cycles.len(),
        c.outcome.functional(),
        c.outcome.used()
    );
    for (n, y) in c.cycles.iter().enumerate() {
        let s: Vec<String> = bc::errors(d, &y.v)
            .iter()
            .map(|x| format!("{}:{:+.4}/{:+.3}°", x.0, x.1, x.2))
            .collect();
        eprintln!(
            "    cycle {}: wave {:.5} band {:.5} {}",
            n + 1,
            y.wave,
            y.band,
            s.join(" ")
        );
    }
    assert!(c.outcome.functional(), "{:?}", c.outcome);
}
