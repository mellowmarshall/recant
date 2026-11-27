//! The slow loop on the trapped real 8-phase block with a calibrated
//! FinFET-switched ballast in ngspice (issue #729; src/bank_ballast_cal.rs,
//! src/bank_ballast.rs; #724's uncalibrated run and helpers:
//! tests/spice/bank_slow_block_ballast.rs; the pick, loop, law, traps and
//! stores: tests/spice/bank_slow_block.rs). The ballast's draw on the
//! target wave is measured on one rail in ngspice (store
//! `bank-ballast-cal`), each rail's rest gives up the measured `c_eff` and
//! the start drive and even start feed the measured draw; the segments are
//! stored in `bank-slow-block-ballast-cal` (seed `0x729`). The references:
//! #724's uncalibrated ballast (`bank-slow-block-ballast-uncal` if present,
//! else `bank-slow-block-ballast`, seed `0x724`) and #720's trapped run
//! without a ballast (`bank-slow-block-trapped`, seed `0x720`), the same
//! first 32 cycles. Run with
//! `cargo test --release -p recant-spice --test spice bank_slow_block_ballast_cal::the -- --ignored --nocapture`
//! (`RECANT_BALLAST_CYCLES`, a multiple of 32, sets the lock run's length;
//! default 512).
//!
//! **Measured** (ngspice 45.2, 2026-11-23, exact DC + SIN calibration
//! `ballast-cal v2`, DC leakage transient not injected; a replay reads the
//! calibration and both segments in <1 s). The calibration: `c_eff` 8.5155
//! pF vs the swing 8.4562 pF (+0.0593 pF, +0.70 %), `drift_12` 4.70e-8
//! (details in src/bank_ballast_cal.rs). Each rest is 0.0593 pF below
//! #724's; the start drive moves by 0.95–34.3 % per odd harmonic (largest
//! on φ0's fundamental, the rail with the least block load), `Δdc = 0`.
//! Segments 891.1 / 1,496.5 s under concurrent host load (peak 1,926–1,927
//! MiB, 148,653–148,694 points). The `.ic` restart at 16 applies the bank
//! to 5.16e-13 V, the block to 3.54e-13 V, the ballast to 1.11e-16 V; the
//! passive seam is 1.01× (0.0007/0.0007) amp and 1.00× (1.751°/1.754°)
//! phase.
//!
//! | phase | calibrated: worst amp (k) / phase ° (k) / band % / band@31 % | uncalibrated #724 | no ballast #720 |
//! |---|---|---|---|
//! | φ0 | 0.0036 (9) / 0.525 (9) / 0.141 / 0.141 | 0.0122 (5) / 1.707 (3) / 2.313 / 2.313 | 0.0016 (3) / 0.381 (9) / 0.095 / 0.095 |
//! | φ1 | 0.0187 (9) / 0.884 (9) / 1.127 / 1.051 | 0.0232 (9) / 1.637 (3) / 2.117 / 1.660 | 0.0198 (9) / 0.893 (5) / 1.110 / 1.030 |
//! | φ2 | 0.0180 (9) / 0.792 (9) / 1.021 / 0.998 | 0.0271 (9) / 1.382 (3) / 1.930 / 1.862 | 0.0197 (9) / 0.649 (9) / 0.998 / 0.972 |
//! | φ3 | 0.0439 (9) / 2.361 (9) / 1.049 / 0.984 | 0.0519 (9) / 2.030 (9) / 1.499 / 1.140 | 0.0463 (9) / 2.206 (9) / 1.024 / 0.957 |
//! | φ4 | 0.0236 (9) / 1.219 (5) / 1.009 / 1.009 | 0.0236 (5) / 2.901 (5) / 2.580 / 2.580 | 0.0233 (9) / 1.327 (7) / 1.047 / 1.047 |
//! | φ5 | 0.0225 (9) / 1.053 (9) / 0.810 / 0.649 | 0.0316 (5) / 2.449 (5) / 2.339 / 2.339 | 0.0222 (9) / 0.918 (9) / 0.877 / 0.668 |
//! | φ6 | 0.0084 (7) / 1.298 (5) / 1.058 / 1.058 | 0.0175 (5) / 3.286 (5) / 3.050 / 3.050 | 0.0082 (7) / 1.230 (5) / 1.088 / 1.088 |
//! | φ7 | 0.0039 (9) / 0.526 (9) / 0.212 / 0.204 | 0.0146 (7) / 1.791 (5) / 2.345 / 2.345 | 0.0011 (5) / 0.384 (9) / 0.057 / 0.057 |
//!
//! - **The wave.** The calibration removes #724's band climb: 7 of 8 rails
//!   stay within `WAVE_MARGIN` (1.1 %), worst band 0.141–1.127 %
//!   (uncalibrated 1.499–3.050 %, no ballast 0.057–1.110 %). Worst odd
//!   amplitude on φ1–φ6 is at most 0.0003 above the no-ballast run (φ1,
//!   φ2 and φ3 are 0.0011–0.0024 below it). **Residual:** the quiet rails
//!   φ0 and φ7 stay slightly above the no-ballast run (amp 0.0036 / 0.0039
//!   vs 0.0016 / 0.0011, phase 0.53° vs 0.38°, band 0.14 / 0.21 % vs 0.10
//!   / 0.06 %). **Hypothesis (no control run yet):** code-change
//!   transients, off-switch leakage transient (`i[0]` not injected), and
//!   switch non-linearity under coupled-rail ripple, which a steady-state
//!   draw at one fixed code does not hold.
//! - **Margins** (32 cycles, no active update yet): #18's margins 12
//!   exits, 13 out of 256 (3 in 0–15, 10 in 16–31; per phase [0, 1, 0, 8,
//!   1, 2, 0, 0]); the pick's derived margins 1 exit, 1 out of 256 (φ1,
//!   cycles 16–31, matching #720's 1 out of 256). This is not a lock:
//!   `held` is `None` on every phase.
//! - **The balance** closes within Σres/Σdel ≤ 7.9e-5 on every phase
//!   (worst cycle 1.84e-3), as #724 and #720.
//! - **The switched groups** take 2,244.81 fJ and return 2,228.62 fJ per
//!   phase-cycle (16.19 fJ net; #724 15.80 fJ); the gates 2,707.22 fJ over
//!   the run (#724 2,706.83 fJ); quiet-cycle gate energy is the same on
//!   both sides of the restart.
//! - **η** with the loops (low loop energy): 0.97737/0.98899 (#724
//!   0.97742/0.98903, no ballast 0.97747/0.98902).

use crate::bank_slow_block::{
    CM, LAW, LOOP, loop_energy, margin_exits, segments, setup, store, whole,
};
use crate::bank_slow_block_ballast::{fj, harmonics};
use crate::bank_slow_block_symtree_g2_rule::Integrity;
use recant_spice::bank::Design;
use recant_spice::bank_ballast::{self as bb, FinBallast};
use recant_spice::bank_ballast_cal::{self as cal, BallastCal};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx};
use recant_spice::bank_even as be;
use recant_spice::bank_slow_block::{self as sb, Looped, Plant, Progress, worst};
use recant_spice::bank_slow_cost::COST;
use recant_spice::ngspice_budget::{Ledger, check};
use std::io::Write as _;

const PILOT: usize = 32;

/// The calibrated plan over `cycles` cycles and its calibration (and
/// whether it was read from the store).
fn calibrated(cx: &Ctx, cycles: usize) -> (FinBallast, BallastCal, bool) {
    let nmos = cx.bench.setup.pair.nmos.clone();
    let fb = FinBallast::new(&bb::trace(), cycles, &cx.stage, (&nmos, cx.timing.vdd)).unwrap();
    let (c, cached) = cal::measure(cx, &fb, &store().join("bank-ballast-cal")).unwrap();
    eprintln!(
        "### calibration (cached {cached}, {:.1} s): c_eff {:.4} pF vs swing {:.4} pF, parasitic {:+.4} pF ({:+.2} %); cycle 2 in {:.2} fJ / back {:.2} fJ / net {:.3} fJ; drift_12 {:.2e}",
        c.wall,
        c.c_eff * 1e12,
        fb.swing() * 1e12,
        (c.c_eff - fb.swing()) * 1e12,
        (c.c_eff / fb.swing() - 1.0) * 100.0,
        fj(c.delivered),
        fj(c.recovered),
        fj(c.delivered - c.recovered),
        c.drift_12
    );
    let ideal: Vec<String> =
        c.i.iter()
            .enumerate()
            .map(|(k, x)| {
                let rc = recant_spice::bank::Load {
                    c: c.c_eff,
                    tau: cx.stage.tau,
                };
                let y = if k % 2 == 1 {
                    rc.y(cx.design.w(k)) * cx.design.target(k)
                } else {
                    recant_spice::bank::Cx::default()
                };
                format!(
                    "k{k} {:+.4e}{:+.4e}j (ideal R–C {:+.4e}{:+.4e}j)",
                    x.re, x.im, y.re, y.im
                )
            })
            .collect();
    eprintln!("### cal.i A: {}", ideal.join("; "));
    (fb, c, cached)
}

/// One compact status line per segment (stderr, flushed).
pub(crate) fn status(d: &Design, p: &Progress) {
    let band = p
        .all
        .iter()
        .map(|c| worst(d, &c[p.cycles.clone()]).band)
        .fold(0.0, f64::max);
    let held = p.held.iter().filter(|h| h.is_some()).count();
    let m = p.seg.meta;
    eprintln!(
        "### seg {} ({}–{}): {:.1} s, read {}, worst band {:.3} %, held {held}/8, jump {:?}",
        p.index,
        p.cycles.start,
        p.cycles.end - 1,
        m.wall,
        p.seg.cached,
        band * 100.0,
        p.seg.jump.map(|j| (j.bank, j.block, j.ballast))
    );
    let _ = std::io::stderr().flush();
}

/// The trapped plant with `fb` (or none).
fn plant<'a>(cx: &'a Ctx, blocks: &[Block], fb: Option<FinBallast>) -> Plant<'a> {
    let mut p = Plant::new(cx, blocks, Pattern::Random).unwrap();
    p.ballast = fb;
    p
}

/// The failures of a ballasted run's restarts and meters (#724's checks:
/// the ballast's `.ic`, non-negative gate energy, the same quiet-cycle gate
/// energy on both sides of every restart).
pub(crate) fn ballast_checks(r: &Looped, fb: &FinBallast, cycles: usize) -> Vec<String> {
    let mut fails = Vec::new();
    for s in &r.segments {
        if let Some(j) = s.jump.filter(|j| j.ballast > Integrity::MAX_JUMP) {
            fails.push(format!(
                "the ballast's restart at {} jumped {:e}",
                s.first, j.ballast
            ));
        }
    }
    if r.ballast.len() != 8 || r.ballast.iter().any(|c| c.len() != cycles) {
        fails.push("a ballast cycle is missing".into());
    }
    for (ph, cs) in r.ballast.iter().enumerate() {
        let mut quiet = vec![Vec::new(); cycles / 16];
        for (i, y) in cs.iter().enumerate() {
            if !(y.gate.is_finite() && y.gate >= 0.0) {
                fails.push(format!("φ{ph} cycle {i}: gate {:e}", y.gate));
            }
            if fb.toggles(i as i64 + i64::from(ph < 2)) == 0 {
                quiet[i / 16].push(y.gate);
            }
        }
        let means: Vec<f64> = quiet
            .iter()
            .filter(|q| !q.is_empty())
            .map(|q| q.iter().sum::<f64>() / q.len() as f64)
            .collect();
        for w in means.windows(2) {
            let tol = 2.0e-16_f64.max(0.5 * w[0].max(w[1]));
            if (w[1] - w[0]).abs() > tol {
                fails.push(format!(
                    "φ{ph}: quiet gate energy moved across a restart ({:.3} → {:.3} fJ, tol {:.3} fJ)",
                    fj(w[0]),
                    fj(w[1]),
                    fj(tol)
                ));
            }
        }
    }
    fails
}

/// η with the loops at the low loop energy.
fn eta(d: &Design, r: &Looped) -> [f64; 2] {
    let updates: usize = r.drives.iter().map(|x| x.len() - 1).sum();
    sb::energy(d, (&LOOP, &COST), &r.cycles, updates).eta[0]
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_with_traps_and_calibrated_ballast_pilot() {
    let ledger = Ledger::default();
    let (mut cx, blocks) = setup(&ledger);
    cx.design = be::with_traps(&cx.design, CM);
    let (fb, c, cal_cached) = calibrated(&cx, PILOT);
    let d = &cx.design;
    let mut fails = Vec::new();
    if c.drift_12 > 1e-2 {
        fails.push(format!(
            "the calibration is not settled: drift_12 {:e}",
            c.drift_12
        ));
    }
    let fbc = fb.clone().with_cal(c.clone());
    let p = plant(&cx, &blocks, Some(fbc.clone()));
    let start = fbc.rails(d, &p.rails).unwrap();
    for (a, b) in p.rails.iter().zip(&start) {
        let dj: Vec<String> = a
            .drive
            .j
            .iter()
            .zip(&b.drive.j)
            .map(|(x, y)| format!("{:.3e}", (*y - *x).abs() / x.abs()))
            .collect();
        eprintln!(
            "### φ{} start: rest {:.4} pF (uncalibrated {:.4}), |Δj|/|j| per odd k [{}], Δdc {:+.3e} A",
            a.ph,
            b.split.rest.c * 1e12,
            (a.split.rest.c - fb.swing()) * 1e12,
            dj.join(", "),
            b.drive.dc - a.drive.dc
        );
    }
    let clock = std::time::Instant::now();
    let dir = store().join("bank-slow-block-ballast-cal");
    let r = sb::run_progress(&p, (&LOOP, &LAW), (PILOT, 0x729), &dir, |x| status(d, x)).unwrap();
    eprintln!(
        "### {} with traps and the calibrated ballast: {PILOT} cycles ({:.1} s here)",
        d.pick.name,
        clock.elapsed().as_secs_f64()
    );
    fails.extend(segments(d, &r));
    let read = r.segments.iter().all(|s| s.cached);
    eprintln!(
        "### all {} segments read = {read}, cal cached = {cal_cached}",
        r.segments.len()
    );
    // the references
    let uncal = ["bank-slow-block-ballast-uncal", "bank-slow-block-ballast"]
        .map(|n| store().join(n))
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(|| store().join("bank-slow-block-ballast"));
    let r1 = sb::run(
        &plant(&cx, &blocks, Some(fb.clone())),
        (&LOOP, &LAW),
        (PILOT, 0x724),
        &uncal,
    )
    .unwrap();
    let r0 = sb::run(
        &plant(&cx, &blocks, None),
        (&LOOP, &LAW),
        (PILOT, 0x720),
        &store().join("bank-slow-block-trapped"),
    )
    .unwrap();
    let cached = |x: &Looped| x.segments.iter().all(|s| s.cached);
    eprintln!(
        "### references read: uncalibrated ({}) {}, no ballast {}",
        uncal.display(),
        cached(&r1),
        cached(&r0)
    );
    let hs = [harmonics(d, &r), harmonics(d, &r1), harmonics(d, &r0)];
    eprintln!(
        "| phase | calibrated |amp| (k) / |phase| ° (k) / band % / band@31 % | uncalibrated #724 | no ballast #720 | balance worst, Σres/Σdel (cal / uncal / none) |"
    );
    eprintln!("|---|---|---|---|---|");
    let runs = [&r, &r1, &r0];
    for ph in 0..8 {
        let cell = |i: usize| {
            let w = &hs[i][ph].0;
            format!(
                "{:.4} ({}) / {:.3} ({}) / {:.3} / {:.3}",
                w.amp.0,
                w.amp.1,
                w.deg.0,
                w.deg.1,
                w.band * 100.0,
                runs[i].cycles[ph][PILOT - 1].co.band * 100.0
            )
        };
        let bal: Vec<String> = (0..3)
            .map(|i| format!("{:.2e}, {:+.2e}", hs[i][ph].1, hs[i][ph].2))
            .collect();
        eprintln!(
            "| φ{ph} | {} | {} | {} | {} |",
            cell(0),
            cell(1),
            cell(2),
            bal.join(" / ")
        );
    }
    let n = (r.ballast.len() * PILOT) as f64;
    let sum = |x: &Looped, g: &dyn Fn(&recant_spice::bank_ballast_deck::BalCycle) -> f64| -> f64 {
        x.ballast.iter().flatten().map(g).sum()
    };
    for (name, x) in [("calibrated", &r), ("uncalibrated", &r1)] {
        let (del, rec) = (sum(x, &|y| y.delivered), sum(x, &|y| y.recovered));
        eprintln!(
            "### {name} switched groups: {:.2} fJ in / {:.2} fJ back / {:.3} fJ net per phase-cycle; gates {:.2} fJ over the run",
            fj(del / n),
            fj(rec / n),
            fj((del - rec) / n),
            fj(sum(x, &|y| y.gate))
        );
    }
    loop_energy(d, &r);
    let (e, e1, e0) = (eta(d, &r), eta(d, &r1), eta(d, &r0));
    eprintln!(
        "### η with the loops (low): calibrated {:.5}/{:.5}, uncalibrated {:.5}/{:.5}, no ballast {:.5}/{:.5}",
        e[0], e[1], e1[0], e1[1], e0[0], e0[1]
    );
    margin_exits(d, &r, &[0..16, 16..PILOT], PILOT);
    fails.extend(ballast_checks(&r, &fbc, PILOT));
    fails.extend(whole(&r, PILOT));
    let passive: Vec<usize> = r
        .segments
        .iter()
        .map(|s| s.first)
        .filter(|f| *f > 0)
        .collect();
    if passive != [16] {
        fails.push(format!("passive restarts at {passive:?}"));
    }
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// Criterion 3 reporting and integrity harness (configured by
/// `RECANT_BALLAST_CYCLES`, multiple of `M = 32`, default 512). Asserts
/// `.ic` restart continuity, passive seam integrity, energy balance,
/// non-negative/consistent gate meters, and ngspice audit; prints `r.held`
/// and lock-window margin exits without asserting lock unconditionally (a
/// passing exit confirms simulation integrity, not a Criterion 3 lock).
#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_with_traps_and_calibrated_ballast_lock() {
    let cycles: usize = std::env::var("RECANT_BALLAST_CYCLES")
        .ok()
        .filter(|s| !s.is_empty())
        .map_or(512, |s| s.parse().expect("RECANT_BALLAST_CYCLES"));
    assert!(
        cycles > 0 && cycles.is_multiple_of(LOOP.m),
        "RECANT_BALLAST_CYCLES {cycles} is not a multiple of M {}",
        LOOP.m
    );
    let ledger = Ledger::default();
    let (mut cx, blocks) = setup(&ledger);
    cx.design = be::with_traps(&cx.design, CM);
    let (fb, c, _) = calibrated(&cx, cycles);
    let d = &cx.design;
    let fbc = fb.with_cal(c);
    let p = plant(&cx, &blocks, Some(fbc.clone()));
    let clock = std::time::Instant::now();
    let dir = store().join("bank-slow-block-ballast-cal");
    let r = sb::run_progress(&p, (&LOOP, &LAW), (cycles, 0x729), &dir, |x| status(d, x)).unwrap();
    eprintln!(
        "### Criterion 3 lock run: {} with traps and the calibrated ballast, {cycles} cycles, M {} ({:.1} s here)",
        d.pick.name,
        LOOP.m,
        clock.elapsed().as_secs_f64()
    );
    let mut fails = segments(d, &r);
    let windows: Vec<std::ops::Range<usize>> = [512, 1024]
        .into_iter()
        .filter(|w| *w < cycles)
        .map(|w| cycles - w..cycles)
        .collect();
    margin_exits(d, &r, &windows, cycles);
    eprintln!(
        "| phase | held at | worst |amp| (k) / |phase| ° (k) / band % | balance worst, Σres/Σdel |"
    );
    eprintln!("|---|---|---|---|");
    for (ph, h) in harmonics(d, &r).iter().enumerate() {
        let w = &h.0;
        eprintln!(
            "| φ{ph} | {:?} | {:.4} ({}) / {:.3} ({}) / {:.3} | {:.2e}, {:+.2e} |",
            r.held[ph],
            w.amp.0,
            w.amp.1,
            w.deg.0,
            w.deg.1,
            w.band * 100.0,
            h.1,
            h.2
        );
    }
    loop_energy(d, &r);
    let e = eta(d, &r);
    eprintln!("### η with the loops (low): {:.5}/{:.5}", e[0], e[1]);
    fails.extend(ballast_checks(&r, &fbc, cycles));
    fails.extend(whole(&r, cycles));
    fails.extend(check(&ledger).1);
    fails.extend(recant_spice::ngspice::audit().1);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
