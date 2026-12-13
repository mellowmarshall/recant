//! #1056 under recant-energy's model (`recant profile --energy`'s figure,
//! M and η*): ARX-256, the **research-only** permutation of
//! `recant_engine::arx256` (NOT independently analysed, never for
//! production security), profiled on Baseline A's 114-byte message as
//! four CTR blocks, beside the `vetted` register-resident RFC 8439
//! ChaCha20 (#1047, two blocks; `chacha_reg.rs` pins its classes) at the
//! same reference: N_CMOS 6688, Baseline A's measured `chacha20` row.

use crate::chacha_reg::{REG, STAGE2_1MHZ, counts, eta_of, figure, ms};
use crate::support::Temp;
use recant_cli::args::{Engine, RunOpts};
use recant_cli::profile::{Class, profile};
use recant_core_model::energy::{Baseline, Tables};
use recant_energy::{default_set, parse};
use recant_engine::arx256::{self, Mutant, ROUNDS, STATUS, WORDS};
use recant_engine::cases_baseline::{CHACHA20_COUNTER, CHACHA20_KEY, CHACHA20_NONCE, SUNSCREEN};
use recant_engine::cipher::CipherStatus;

/// ARX-256 on Baseline A's message, four blocks, profiled: the class
/// counts summed, and the R-MIR forward steps of each block.
fn profiled() -> (Vec<(&'static str, u64)>, Vec<u64>) {
    let file = Temp::with("arx256.rc", &arx256::source(ROUNDS, Mutant::None));
    let path = file.path().to_str().expect("a UTF-8 path");
    let k: [u32; WORDS] = arx256::words(&CHACHA20_KEY);
    let (mut levels, mut rmir) = (Vec::new(), Vec::new());
    for j in 0..SUNSCREEN.len().div_ceil(arx256::BLOCK_BYTES) as u32 {
        let x = arx256::ctr_block(CHACHA20_COUNTER + j, &CHACHA20_NONCE);
        let o = RunOpts {
            store: Some(arx256::store(&x, &k)),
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
        assert_eq!(
            arx256::block(&words),
            arx256::encrypt_block(x, &k),
            "block {j}"
        );
        rmir.push(p.rmir.get(Class::Forward));
        levels.push(p.pisa);
    }
    (counts(&levels), rmir)
}

/// ARX-256's figure beside the register-resident ChaCha20's at N_CMOS
/// 6688, under the 10 MHz set (CALIBRATED) and the 1 MHz set
/// (UNCALIBRATED): M at every η and η*; ARX-256's is higher at every η.
#[test]
fn research_only_arx256_figure_against_register_resident_chacha20() {
    assert_eq!(STATUS, CipherStatus::ResearchOnly);
    let (arx, rmir) = profiled();
    assert_eq!(rmir, [392; 4], "one R-MIR step per statement");
    let t = Tables::committed().expect("the committed tables");
    let n = Baseline::of(&t, "chacha20")
        .expect("Baseline A's row")
        .retired as u64;
    assert_eq!(n, 6688);
    let sets = [default_set(), parse(STAGE2_1MHZ).expect("the 1 MHz set")];
    println!("{}", STATUS.warning().expect("research-only"));
    println!(
        "ARX-256 PISA-T classes (4 blocks): {arx:?}; register-resident ChaCha20 (2 blocks): {REG:?}; N_CMOS {n}"
    );
    let mut got = Vec::new();
    for p in &sets {
        let c = &p.calibration;
        let word = if c.calibrated {
            "CALIBRATED"
        } else {
            "UNCALIBRATED"
        };
        let (ea, ba) = figure(p, &arx, n);
        let (er, br) = figure(p, &REG, n);
        for ((eta, ma), (_, mr)) in ms(&ea).into_iter().zip(ms(&er)) {
            println!(
                "| {} | {word} | {eta} | ARX-256 {:.2}-{:.2}x | ChaCha20 {:.2}-{:.2}x |",
                c.name, ma.lo, ma.hi, mr.lo, mr.hi
            );
            assert!(ma.lo > mr.lo && ma.hi > mr.hi, "{eta}");
            got.push((ma.lo, ma.hi, mr.lo, mr.hi));
        }
        println!(
            "| {} | η* (all classes) | ARX-256 {} | ChaCha20 {} |",
            c.name,
            ba.range_text(),
            br.range_text()
        );
        got.push((eta_of(ba.lo), eta_of(ba.hi), eta_of(br.lo), eta_of(br.hi)));
    }
    println!("pinned: {got:?}");
    assert_eq!(arx, ARX);
    assert_eq!(got.len(), PINNED.len());
    for (x, want) in got.iter().zip(PINNED) {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-4 * b.abs().max(1e-9);
        assert!(
            close(x.0, want.0) && close(x.1, want.1) && close(x.2, want.2) && close(x.3, want.3),
            "{got:?}"
        );
    }
}

/// ARX-256's PISA-T classes, four blocks: 392 forward instructions and
/// the `HALT` (control) per block, nothing else.
const ARX: [(&str, u64); 7] = [
    ("forward", 1568),
    ("uncompute", 0),
    ("burn", 0),
    ("park", 0),
    ("memory", 0),
    ("control", 4),
    ("io", 0),
];
/// By set: M at each η (ARX-256 low, high; register-resident ChaCha20
/// low, high), then η* (the same order).
const PINNED: [(f64, f64, f64, f64); 8] = [
    (
        24.719437781580194,
        118.87077574746903,
        18.880114981526276,
        93.68245899874421,
    ),
    (
        52.60476786963194,
        239.52317331118644,
        40.603111823461475,
        197.05378057071064,
    ),
    (
        68.88670112636555,
        304.21981529973715,
        53.50067826700804,
        256.3112031832736,
    ),
    (0.0, 0.0, 0.0, 0.0),
    (
        42.03631268052689,
        192.38903385305437,
        32.31631588506685,
        155.60891986840952,
    ),
    (
        59.87223071166529,
        263.4337578446918,
        46.34022507230029,
        218.62636776970666,
    ),
    (
        72.21332593205487,
        309.46199475476453,
        56.155570587664464,
        261.2380005222675,
    ),
    (0.0, 0.0, 0.0, 0.0),
];
