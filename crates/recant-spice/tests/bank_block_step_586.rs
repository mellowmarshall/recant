//! Issue #586 (slice #618): 8-phase harmonic-bank block-step convergence past
//! `ramp/160` (`ramp/40, 80, 160, 320, 640`, `Pattern::Random`, `after_waves = 1`)
//! and 3-seed confirmation (`Pattern::Seeded(1..=3)` at `ramp/320`, `after_waves = 1`)
//! on both picks (`10 MHz SRAM 0.70 V` and `1 MHz SRAM 0.60 V`).
//!
//! **Provenance & zero-env-var store staging:**
//! Stages A–D generated the 20 new runs (`4` at `ramp/320`, `4` at `ramp/640`,
//! `12` seeded at `ramp/320`) with a temporary scratch harness writing to
//! `bank-store-586` while reading the 12 cached `ramp/40..160` baselines via
//! `Ctx::ro_store` from read-only `bank-store-524/bank-cosim`. This file is
//! the committed pin and zero-env-var replay test. To replay with `0` new
//! simulations, stage the cached stores into `CARGO_TARGET_TMPDIR/bank-cosim`
//! (e.g., symlink or copy `bank-store-524/bank-cosim/*.bin`,
//! `bank-store-586/*.bin`, and `bench.tsv` into `<target>/tmp/bank-cosim`),
//! then run:
//! `cargo test --release -p recant-spice --test bank_block_step_586 -- --ignored --nocapture`

use recant_spice::asap7;
use recant_spice::bank_card_key::model_text;
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Ctx, block_body, block_bytes, block_chain};
use recant_spice::bank_cosim_run::BLOCK_WAVES;
use recant_spice::bank_steady::not_periodic;
use recant_spice::bank_step::{MOVE, converged_at, extrapolate, kept_card, order};
use recant_spice::bank_trap_rails as rl;
use recant_spice::clocks::Shape;
use recant_spice::devices::{Device, Pair};
use recant_spice::lal2_prefix as px;
use recant_spice::ngspice_budget::{Ledger, check as check_budget, recording};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// One step row (`Pattern::Random`, `after_waves = 1`, `threads = 1`):
/// `(steps_per_ramp, bank kept/d0, trap kept/d0, (bank - trap)/d0)` where
/// `d0` is the pick's `bank` delivered energy at `ramp/40` (fractions of `d0`).
#[derive(Debug, Clone, Copy)]
struct StepPin(u32, f64, f64, f64);

/// Measured #586 block-step convergence on 10 MHz SRAM 0.70 V
/// (`d0 = 10.589562 fJ` at `ramp/40`, MSIGaming 2026-11-19).
/// Individual waves are ~1st-order (`p ≈ 1.08–1.12`, move `0.017–0.019 pt` at
/// `ramp/320 -> 640`); `(bank - trap)/d0` converges at `ramp/320`
/// (`+0.018736 -> +0.020806 pt`, move `+0.002069 pt <= MOVE = 0.005 pt`,
/// order `1.4414`, Richardson extrap `+0.022011 pt`).
const BLOCK_STEP_586_TEN: [StepPin; 5] = [
    StepPin(40, 0.01396128, 0.01392611, 0.00003516),
    StepPin(80, 0.01237286, 0.01253696, -0.00016410),
    StepPin(160, 0.01174061, 0.01160944, 0.00013117),
    StepPin(320, 0.01137677, 0.01118941, 0.00018736),
    StepPin(640, 0.01120427, 0.01099622, 0.00020806),
];

/// Measured #586 block-step convergence on 1 MHz SRAM 0.60 V
/// (`d0 = 7.730612 fJ` at `ramp/40`, MSIGaming 2026-11-19).
/// Individual waves are ~1st-order (`p ≈ 1.09–1.11`, move `0.023–0.025 pt` at
/// `ramp/320 -> 640`); `(bank - trap)/d0` converges at `ramp/320`
/// (`+0.010506 -> +0.013381 pt`, move `+0.002875 pt <= MOVE = 0.005 pt`,
/// order `1.2724`, Richardson extrap `+0.015412 pt`).
const BLOCK_STEP_586_ONE: [StepPin; 5] = [
    StepPin(40, 0.04477730, 0.04559267, -0.00081537),
    StepPin(80, 0.04279373, 0.04321602, -0.00042229),
    StepPin(160, 0.04209809, 0.04206247, 0.00003562),
    StepPin(320, 0.04161881, 0.04151375, 0.00010506),
    StepPin(640, 0.04139318, 0.04125937, 0.00013381),
];

/// One pattern's measured #586 confirmation at `ramp/320`, `after_waves = 1`:
/// `(pattern, bank/del_b, trap/del_b, (bank - trap)/del_b, (bank - trap)/d0)`.
#[derive(Debug, Clone, Copy)]
struct SeedPin(Pattern, f64, f64, f64, f64);

/// Measured #586 3-seed confirmation (+ `Random`) at `ramp/320` on
/// 10 MHz SRAM 0.70 V (`d0 = 10.589562 fJ`, MSIGaming 2026-11-19).
/// 3-seed `(bank - trap)/del_b` spread: `0.000983 pt` (`+0.017245..+0.018227 pt`).
const SEEDED_320_586_TEN: [SeedPin; 4] = [
    SeedPin(
        Pattern::Seeded(1),
        0.01154940,
        0.01136713,
        0.00018227,
        0.00018137,
    ),
    SeedPin(
        Pattern::Seeded(2),
        0.01129139,
        0.01111894,
        0.00017245,
        0.00017143,
    ),
    SeedPin(
        Pattern::Seeded(3),
        0.01149402,
        0.01131450,
        0.00017952,
        0.00017931,
    ),
    SeedPin(
        Pattern::Random,
        0.01139132,
        0.01120372,
        0.00018760,
        0.00018736,
    ),
];

/// Measured #586 3-seed confirmation (+ `Random`) at `ramp/320` on
/// 1 MHz SRAM 0.60 V (`d0 = 7.730612 fJ`, MSIGaming 2026-11-19).
/// 3-seed `(bank - trap)/del_b` spread: `0.001415 pt` (`+0.007889..+0.009304 pt`).
const SEEDED_320_586_ONE: [SeedPin; 4] = [
    SeedPin(
        Pattern::Seeded(1),
        0.04203537,
        0.04194721,
        0.00008816,
        0.00008775,
    ),
    SeedPin(
        Pattern::Seeded(2),
        0.04187816,
        0.04179926,
        0.00007889,
        0.00007845,
    ),
    SeedPin(
        Pattern::Seeded(3),
        0.04178977,
        0.04169673,
        0.00009304,
        0.00009292,
    ),
    SeedPin(
        Pattern::Random,
        0.04168246,
        0.04157724,
        0.00010522,
        0.00010506,
    ),
];

fn step_opt(st: u32) -> Option<f64> {
    if st == 40 { None } else { Some(st as f64) }
}

fn ctx(pick: usize, steps: Option<f64>) -> Ctx {
    let mut c = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    kept_card(&model_text(c.bench.tools()).unwrap()).unwrap();
    c.after_waves = 1;
    c.steps_per_ramp = steps;
    c.threads = 1;
    c
}

fn check_step_series(label: &str, rows: &[StepPin; 5], exp_diff_ord: f64, exp_diff_extrap: f64) {
    let bank_s: Vec<(u32, f64)> = rows.iter().map(|r| (r.0, r.1)).collect();
    let trap_s: Vec<(u32, f64)> = rows.iter().map(|r| (r.0, r.2)).collect();
    let diff_s: Vec<(u32, f64)> = rows.iter().map(|r| (r.0, r.3)).collect();
    assert_eq!(converged_at(&bank_s, MOVE), None, "{label} bank");
    assert_eq!(converged_at(&trap_s, MOVE), None, "{label} trap");
    assert_eq!(converged_at(&diff_s, MOVE), Some(320), "{label} bank-trap");
    let b_ord = order(bank_s[2].1, bank_s[3].1, bank_s[4].1).unwrap();
    let t_ord = order(trap_s[2].1, trap_s[3].1, trap_s[4].1).unwrap();
    let d_ord = order(diff_s[2].1, diff_s[3].1, diff_s[4].1).unwrap();
    let d_extrap = extrapolate(diff_s[3].1, diff_s[4].1, d_ord);
    assert!(
        (b_ord - 1.08).abs() < 0.03 && (t_ord - 1.115).abs() < 0.02,
        "{label}: unexpected individual orders b={b_ord:.4} t={t_ord:.4}"
    );
    assert!(
        (d_ord - exp_diff_ord).abs() < 5e-3,
        "{label}: diff order {d_ord:.4} vs {exp_diff_ord:.4}"
    );
    assert!(
        (d_extrap - exp_diff_extrap).abs() < 2e-6,
        "{label}: diff extrap {d_extrap:.7} vs {exp_diff_extrap:.7}"
    );
}

#[test]
fn block_step_586_pinned_convergence_and_seed_invariants() {
    check_step_series("10 MHz", &BLOCK_STEP_586_TEN, 1.4414, 0.00022011);
    check_step_series("1 MHz", &BLOCK_STEP_586_ONE, 1.2724, 0.00015412);

    for (label, pins, max_spread) in [
        ("10 MHz", &SEEDED_320_586_TEN, 1.1e-5),
        ("1 MHz", &SEEDED_320_586_ONE, 1.5e-5),
    ] {
        let seeds = &pins[..3];
        assert!(
            pins.iter().all(|p| p.3 > 0.0 && p.4 > 0.0),
            "{label}: every seed and Random must have bank > trap at ramp/320"
        );
        let lo = seeds.iter().map(|p| p.3).fold(f64::INFINITY, f64::min);
        let hi = seeds.iter().map(|p| p.3).fold(f64::NEG_INFINITY, f64::max);
        assert!(
            hi - lo < max_spread,
            "{label}: 3-seed spread {:.6} pt exceeded limit",
            100.0 * (hi - lo)
        );
    }

    let mib = 1u64 << 20;
    let bank_shape = recant_spice::bank_cosim::timing(&px::PICKS[0]).shape;
    let trap_shape = Shape::Trapezoid;
    // Pin actual MSIGaming #586 live VmHWM across ramp/40..640 (bank & trap)
    // inside `ngspice_budget::check`'s [measured, 2 * measured] window.
    let vmhwm_pins: [(&Shape, Option<f64>, u64, u64); 10] = [
        (&trap_shape, None, 72 * mib, 60_628_992),
        (&bank_shape, None, 189 * mib, 172_986_368),
        (&trap_shape, Some(80.0), 108 * mib, 91_156_480),
        (&bank_shape, Some(80.0), 225 * mib, 204_427_264),
        (&trap_shape, Some(160.0), 180 * mib, 153_653_248),
        (&bank_shape, Some(160.0), 297 * mib, 262_737_920),
        (&trap_shape, Some(320.0), 324 * mib, 279_576_576),
        (&bank_shape, Some(320.0), 441 * mib, 387_014_656),
        (&trap_shape, Some(640.0), 612 * mib, 527_958_016),
        (&bank_shape, Some(640.0), 729 * mib, 635_412_480),
    ];
    for (shape, steps, exp_est, measured) in vmhwm_pins {
        let est = block_bytes(18, shape, steps);
        assert_eq!(est, exp_est, "shape={shape:?} steps={steps:?}");
        assert!(
            measured <= est && est <= 2 * measured,
            "shape={shape:?} steps={steps:?}: measured={measured}, est={est}"
        );
    }

    let dev = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let pair = Pair {
        nmos: dev("nmos_sram"),
        pmos: dev("pmos_sram"),
    };
    for pick in [0usize, 1] {
        let bank = recant_spice::bank_cosim::timing(&px::PICKS[pick]);
        let trap = bank.with_shape(Shape::Trapezoid);
        let chain = block_chain(Pattern::Seeded(1), false, 1);
        let w = (
            BLOCK_WAVES as f64 * bank.cycle(),
            (BLOCK_WAVES + 1) as f64 * bank.cycle(),
        );
        for st in [320.0, 640.0] {
            for r in [&bank, &trap] {
                let body = block_body((&chain, &pair, None), (r, None), Some(st));
                assert!(body.ends_with(&format!("* step ramp/{st}\n")));
                let bad: Vec<String> =
                    not_periodic(&body, w, r.tick() / 40.0, recant_spice::cell_steady::SLACK)
                        .into_iter()
                        .filter(|n| n.starts_with("Vph") || n.starts_with("Vcl"))
                        .collect();
                assert!(bad.is_empty(), "pick {pick} ramp/{st}: {bad:?}");
            }
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (issue #586 ramp/40..640 convergence replay)"]
fn block_step_convergence_586() {
    let ledger = Ledger::default();
    let specs: [(usize, &str, &[StepPin; 5], f64, f64); 2] = [
        (
            0,
            "10 MHz SRAM 0.70 V",
            &BLOCK_STEP_586_TEN,
            1.4414,
            0.00022011,
        ),
        (
            1,
            "1 MHz SRAM 0.60 V",
            &BLOCK_STEP_586_ONE,
            1.2724,
            0.00015412,
        ),
    ];
    for (pick, label, pins, exp_ord, exp_extrap) in specs {
        let base = ctx(pick, None);
        let (bank, trap) = (base.timing, base.timing.with_shape(Shape::Trapezoid));
        let mut d0 = 0.0;
        let mut got = Vec::new();
        eprintln!("=== {label} #586 block-step convergence (Random, after_waves=1) ===");
        for pin in pins {
            let cx = ctx(pick, step_opt(pin.0));
            let blks = recording(&ledger, || {
                cx.blocks_at(COSIM.as_ref(), Pattern::Random, &[bank, trap])
            })
            .unwrap();
            assert!(blks[0].outcome.functional() && blks[1].outcome.functional());
            let (eb, et) = (rl::block_energy(&blks[0]), rl::block_energy(&blks[1]));
            if pin.0 == 40 {
                d0 = eb.0;
            }
            let row = StepPin(pin.0, eb.1 / d0, et.1 / d0, (eb.1 - et.1) / d0);
            eprintln!(
                "  | ramp/{:<3} | bank={:.6} pt (del={:.6} fJ) | trap={:.6} pt | bank-trap={:+.6} pt |",
                row.0,
                100.0 * row.1,
                eb.0 * 1e15,
                100.0 * row.2,
                100.0 * row.3,
            );
            assert!(
                (row.1 - pin.1).abs() < 1e-6
                    && (row.2 - pin.2).abs() < 1e-6
                    && (row.3 - pin.3).abs() < 1e-6,
                "{label} ramp/{}: got {row:?}, pinned {pin:?}",
                pin.0
            );
            got.push(row);
        }
        let arr: [StepPin; 5] = got.try_into().unwrap();
        check_step_series(label, &arr, exp_ord, exp_extrap);
    }
    let (peaks, bad) = check_budget(&ledger);
    assert!(bad.is_empty(), "budget check failed: {bad:?}");
    eprintln!(
        "  block_step_convergence_586: simulated={} runs",
        peaks.len()
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (issue #586 3-seed confirmation at ramp/320)"]
fn block_step_seeded_confirm_586() {
    let ledger = Ledger::default();
    let seeds = [Pattern::Seeded(1), Pattern::Seeded(2), Pattern::Seeded(3)];
    // Run 1 seed at a time across both picks concurrently -> 4 jobs (4 threads <= 6).
    for &seed in &seeds {
        let (r0, r1) = std::thread::scope(|s| {
            let l0 = ledger.clone();
            let h0 = s.spawn(recant_meter::carry(move || {
                let cx = ctx(0, step_opt(320));
                let (bank, trap) = (cx.timing, cx.timing.with_shape(Shape::Trapezoid));
                recording(&l0, || cx.blocks_at(COSIM.as_ref(), seed, &[bank, trap])).unwrap()
            }));
            let l1 = ledger.clone();
            let h1 = s.spawn(recant_meter::carry(move || {
                let cx = ctx(1, step_opt(320));
                let (bank, trap) = (cx.timing, cx.timing.with_shape(Shape::Trapezoid));
                recording(&l1, || cx.blocks_at(COSIM.as_ref(), seed, &[bank, trap])).unwrap()
            }));
            (h0.join().unwrap(), h1.join().unwrap())
        });
        assert!(r0[0].outcome.functional() && r0[1].outcome.functional());
        assert!(r1[0].outcome.functional() && r1[1].outcome.functional());
    }

    for (pick, label, pins) in [
        (0usize, "10 MHz SRAM 0.70 V", &SEEDED_320_586_TEN),
        (1, "1 MHz SRAM 0.60 V", &SEEDED_320_586_ONE),
    ] {
        let base = ctx(pick, None);
        let (bank, trap) = (base.timing, base.timing.with_shape(Shape::Trapezoid));
        let d0 = rl::block_energy(
            &recording(&ledger, || {
                base.blocks_at(COSIM.as_ref(), Pattern::Random, &[bank])
            })
            .unwrap()[0],
        )
        .0;
        let cx = ctx(pick, step_opt(320));
        eprintln!("=== {label} #586 3-seed confirmation at ramp/320 ===");
        for pin in pins {
            let blks = recording(&ledger, || {
                cx.blocks_at(COSIM.as_ref(), pin.0, &[bank, trap])
            })
            .unwrap();
            assert!(blks[0].outcome.functional() && blks[1].outcome.functional());
            let (eb, et) = (rl::block_energy(&blks[0]), rl::block_energy(&blks[1]));
            let got = SeedPin(
                pin.0,
                eb.1 / eb.0,
                et.1 / eb.0,
                (eb.1 - et.1) / eb.0,
                (eb.1 - et.1) / d0,
            );
            eprintln!(
                "  | {:<10} | bank/del={:.6} pt | trap/del_b={:.6} pt | (b-t)/del_b={:+.6} pt | (b-t)/d0={:+.6} pt |",
                format!("{:?}", got.0),
                100.0 * got.1,
                100.0 * got.2,
                100.0 * got.3,
                100.0 * got.4,
            );
            assert!(
                (got.1 - pin.1).abs() < 1e-6
                    && (got.2 - pin.2).abs() < 1e-6
                    && (got.3 - pin.3).abs() < 1e-6
                    && (got.4 - pin.4).abs() < 1e-6,
                "{label} {:?}: got {got:?}, pinned {pin:?}",
                pin.0
            );
        }
    }
    let (peaks, bad) = check_budget(&ledger);
    assert!(bad.is_empty(), "budget check failed: {bad:?}");
    eprintln!(
        "  block_step_seeded_confirm_586: simulated={} runs",
        peaks.len()
    );
}
