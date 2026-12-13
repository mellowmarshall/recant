//! #732 Stage 1 under recant-energy's model (`recant profile --energy`'s
//! figure, M and η*): the register-resident RFC 8439 ChaCha20 block
//! (`vetted`; recant-core-model's `tests/support/chacha_reg_src.rs`),
//! profiled on Baseline A's two keystream blocks, against the scorecard's
//! lifted `chacha20::block` (two calls, under its entry contract) at the
//! scorecard's own reference: N_CMOS 6688, Baseline A's measured
//! `chacha20` row, an upper bound on the blocks' own count (the row also
//! runs `encrypt`'s XOR, `Vec` and output). The lifted figure is the
//! scorecard's row repriced here from its class counts, which
//! `scorecard.rs` pins; this test checks it reproduces the scorecard's M.

#[path = "../../../recant-core-model/tests/support/chacha_reg_src.rs"]
mod src;

use crate::support::Temp;
use recant_cli::args::{Engine, RunOpts};
use recant_cli::profile::{CLASSES, Class, Level, profile};
use recant_core_model::energy::{Baseline, Tables};
use recant_energy::breakeven::{EtaBreakeven, eta_breakeven_of};
use recant_energy::{Estimate, Params, Range, Reference, default_set, estimate, parse};
use recant_workloads::chacha20::block_words;
use src::Mutant;

/// The 1 MHz pick's parameter set (UNCALIBRATED, gate open).
pub(crate) const STAGE2_1MHZ: &str =
    include_str!("../../../recant-energy/params/stage2_1mhz.params");

/// The scorecard's whole-entry row of the lifted `chacha20::block`, two
/// calls: PISA-T steps (forward/uncompute/memory/control/burn), and its M
/// at η = 0.9836, as `scorecard.rs` pins them.
const SCORECARD_STEPS: &str = "| 4808 (2300/2036/158/314/0) | 0 |";
const SCORECARD_M: &str = "| 6688 | Tier A | 11.54-19.98x |";
/// Those class counts, by `CLASSES`' names.
const LIFTED: [(&str, u64); 7] = [
    ("forward", 2300),
    ("uncompute", 2036),
    ("burn", 0),
    ("park", 0),
    ("memory", 158),
    ("control", 314),
    ("io", 0),
];

/// Baseline A's key and nonce (RFC 8439 §2.4.2) and its two counters.
fn baseline_a() -> ([u8; 32], [u8; 12], [u32; 2]) {
    let key = core::array::from_fn(|i| i as u8);
    (key, [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0], [1, 2])
}

/// The PISA-T levels of `mutant`'s block on Baseline A's two blocks, each
/// run's keystream words, and the R-MIR forward steps of each run.
fn profiled(mutant: Mutant) -> (Vec<Level>, Vec<[u32; 16]>, Vec<u64>) {
    let file = Temp::with("chacha_reg.rc", &src::source(mutant));
    let path = file.path().to_str().expect("a UTF-8 path");
    let (key, nonce, counters) = baseline_a();
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    for counter in counters {
        let o = RunOpts {
            store: Some(src::start(&key, counter, &nonce)),
            backward: false,
            engine: Engine::Mir,
            fuel: 1,
            budget: 1,
            steps: recant_emu::step::DEFAULT_STEPS,
        };
        let (p, _) = profile(path, None, &o, false).expect("profiles");
        assert!(p.rmir.finished() && p.pisa.finished());
        let words = match recant_ast::runs::outcome(&p.pisa.outcome) {
            Ok(recant_ast::runs::Outcome::Ok(ws)) => ws,
            o => panic!("{o:?}"),
        };
        out.1.push(src::keystream(&words));
        out.2.push(p.rmir.get(Class::Forward));
        out.0.push(p.pisa);
    }
    out
}

/// The class counts of `levels`, summed, by `CLASSES`' names.
pub(crate) fn counts(levels: &[Level]) -> Vec<(&'static str, u64)> {
    CLASSES
        .iter()
        .map(|(c, n)| (*n, levels.iter().map(|l| l.get(*c)).sum()))
        .collect()
}

/// The figure of `counts` under `p` at N_CMOS `n` (measured), and η*.
pub(crate) fn figure(p: &Params, counts: &[(&str, u64)], n: u64) -> (Estimate, EtaBreakeven) {
    let e = estimate(p, counts, "forward", Some((n, Reference::Measured))).expect("an estimate");
    let b = eta_breakeven_of(p, &e).expect("a breakeven");
    (e, b)
}

/// M at every η of `e`, low to high.
pub(crate) fn ms(e: &Estimate) -> Vec<(f64, Range)> {
    e.at.iter()
        .map(|a| (a.eta, a.ratio.inverse().expect("a finite ratio")))
        .collect()
}

/// The register-resident block's figure beside the scorecard's lifted
/// `chacha20::block` at N_CMOS 6688, under the 10 MHz set (CALIBRATED)
/// and the 1 MHz set (UNCALIBRATED): M at every η and η*; the profile
/// counts the source's statements (two mutants included: the feedforward
/// left out is 16 R-MIR steps fewer, the wrong rotation as many but other
/// words) and gives RFC 8439's keystream.
#[test]
fn register_resident_chacha20_figure_against_the_scorecards_lifted_block() {
    let scorecard = include_str!("scorecard.rs");
    assert!(scorecard.contains(SCORECARD_STEPS) && scorecard.contains(SCORECARD_M));
    let (key, nonce, counters) = baseline_a();
    let (levels, ks, rmir) = profiled(Mutant::None);
    for (k, c) in ks.iter().zip(counters) {
        assert_eq!(*k, block_words(&key, c, &nonce), "counter {c}");
    }
    assert_eq!(src::STATEMENTS, 32 + 80 * src::QR_STATEMENTS);
    let per_block = src::STATEMENTS as u64;
    assert_eq!(rmir, [per_block; 2]);
    let (_, ks15, r15) = profiled(Mutant::Rot15);
    let (_, _, rnf) = profiled(Mutant::NoFeedforward);
    assert_ne!(ks15, ks);
    assert_eq!((r15, rnf), (rmir.clone(), vec![per_block - 16; 2]));
    assert_eq!(src::X0 + 16, src::VARS);
    let reg = counts(&levels);
    let t = Tables::committed().expect("the committed tables");
    let n = Baseline::of(&t, "chacha20")
        .expect("Baseline A's row")
        .retired as u64;
    assert_eq!(n, 6688);
    let sets = [default_set(), parse(STAGE2_1MHZ).expect("the 1 MHz set")];
    println!(
        "register-resident PISA-T classes (2 blocks): {reg:?}; lifted: {LIFTED:?}; N_CMOS {n}"
    );
    let mut got = Vec::new();
    for p in &sets {
        let c = &p.calibration;
        let word = if c.calibrated {
            "CALIBRATED"
        } else {
            "UNCALIBRATED"
        };
        let (er, br) = figure(p, &reg, n);
        let (el, bl) = figure(p, &LIFTED, n);
        for ((eta, mr), (_, ml)) in ms(&er).into_iter().zip(ms(&el)) {
            println!(
                "| {} | {word} | {eta} | {:.2}-{:.2}x | {:.2}-{:.2}x |",
                c.name, mr.lo, mr.hi, ml.lo, ml.hi
            );
            assert!(mr.lo > ml.lo && mr.hi > ml.hi, "{eta}");
            got.push((mr.lo, mr.hi, ml.lo, ml.hi));
        }
        println!(
            "| {} | η* (all classes) | register-resident {} | lifted {} |",
            c.name,
            br.range_text(),
            bl.range_text()
        );
        got.push((eta_of(br.lo), eta_of(br.hi), eta_of(bl.lo), eta_of(bl.hi)));
    }
    println!("pinned: {got:?}");
    // the scorecard's own M at its highest η, reproduced
    let (el, _) = figure(&sets[0], &LIFTED, n);
    let at = ms(&el).last().copied().expect("an η");
    assert_eq!(format!("{:.2}-{:.2}x", at.1.lo, at.1.hi), "11.54-19.98x");
    assert_eq!(reg, REG);
    assert_eq!(got.len(), PINNED.len());
    for (x, want) in got.iter().zip(PINNED) {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-4 * b.abs().max(1e-9);
        assert!(
            close(x.0, want.0) && close(x.1, want.1) && close(x.2, want.2) && close(x.3, want.3),
            "{got:?}"
        );
    }
}

/// η* as a number: 0 when the program always pays, 1 when it never does.
pub(crate) fn eta_of(b: recant_energy::breakeven::Breakeven) -> f64 {
    b.eta().unwrap_or(1.0)
}

/// The register-resident block's PISA-T classes, two blocks: every word
/// in a register, r29 the constant adds' temporary (#1046; #1042's spilled
/// layout: forward 2,102, memory 36).
pub(crate) const REG: [(&str, u64); 7] = [
    ("forward", 2072),
    ("uncompute", 0),
    ("burn", 0),
    ("park", 0),
    ("memory", 0),
    ("control", 2),
    ("io", 0),
];
/// By set: M at each η (register-resident low, high; lifted low, high),
/// then η* (the same order).
const PINNED: [(f64, f64, f64, f64); 8] = [
    (
        18.880114981526276,
        93.68245899874421,
        6.312641651317948,
        15.570493382997695,
    ),
    (
        40.603111823461475,
        197.05378057071064,
        10.089574944636741,
        19.045457474982864,
    ),
    (
        53.50067826700804,
        256.3112031832736,
        11.53569871420644,
        19.979724056459087,
    ),
    (0.0, 0.0, 0.0, 0.4984515096339104),
    (
        32.31631588506685,
        155.60891986840952,
        7.064387233219385,
        12.184480893834639,
    ),
    (
        46.34022507230029,
        218.62636776970666,
        8.199534853648244,
        12.788498932300707,
    ),
    (
        56.155570587664464,
        261.2380005222675,
        8.766937361713705,
        13.049046582222198,
    ),
    (0.0, 0.0, 0.0, 0.3316078354437968),
];
