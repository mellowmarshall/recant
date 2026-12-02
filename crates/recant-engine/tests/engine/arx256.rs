//! #1056: the research-only ARX-256 permutation (`recant_engine::arx256`)
//! in CTR mode on the array, Baseline A's 114-byte message on the four
//! corner PEs, staggered for a constant rail load, beside the vetted RFC
//! 8439 ChaCha20 kernel on the same message. The ciphertext is the
//! reference's; the run goes back to its initial state; every register
//! of every PE ends 0. The unmodified `tank_trace` and `Ballast::plan`
//! measure both runs, whole and over ARX-256's rounds window; the ledger
//! prices both against Baseline A's `chacha20` and `aes128` rows.

use recant_engine::arx256::{self, STATUS};
use recant_engine::baseline::Baseline;
use recant_engine::cases_baseline::{CHACHA20_COUNTER, CHACHA20_KEY, CHACHA20_NONCE, SUNSCREEN};
use recant_engine::cipher::{CHACHA20, CipherStatus, RESEARCH_ONLY_WARNING};
use recant_engine::kernels::arx256::{ADDS_PER_ROUND, MAX_DATA, Mapped, encrypt, unload};
use recant_engine::kernels::{Run, chacha};
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::prices::{Prices, Tables};
use recant_engine::tank_trace::{self, Trace};
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};

/// ARX-256's run of `data` on the array (the reference's ciphertext).
fn arx(data: &[u8]) -> (Run, Mapped) {
    let (ct, run, m) =
        encrypt(&CHACHA20_KEY, CHACHA20_COUNTER, &CHACHA20_NONCE, data).expect("ARX-256 runs");
    let want = arx256::encrypt(&CHACHA20_KEY, CHACHA20_COUNTER, &CHACHA20_NONCE, data);
    assert_eq!(ct, want, "the reference's ciphertext");
    (run, m)
}

/// ChaCha20's run of Baseline A's message (RFC 8439 §2.4.2).
fn chacha20() -> Run {
    let (ct, run) = chacha::encrypt(&CHACHA20_KEY, CHACHA20_COUNTER, &CHACHA20_NONCE, SUNSCREEN)
        .expect("ChaCha20 runs");
    let want = recant_workloads::chacha20::encrypt(
        &CHACHA20_KEY,
        CHACHA20_COUNTER,
        &CHACHA20_NONCE,
        SUNSCREEN,
    );
    assert_eq!(ct, want);
    run
}

/// Baseline A's message zero-padded to four whole blocks.
fn padded() -> Vec<u8> {
    let mut d = SUNSCREEN.to_vec();
    d.resize(MAX_DATA, 0);
    d
}

/// The rounds window of a run of four blocks: from the cycle every PE
/// has issued round 2's first addition to the cycle after the first PE
/// issues its last one (rounds 0 and 1 are the PEs' ramp from their
/// loads: in round 1 one cycle still has no addition).
fn rounds_window(m: &Mapped) -> (u64, u64) {
    let a = m
        .adds
        .iter()
        .map(|c| c[2 * ADDS_PER_ROUND])
        .max()
        .expect("blocks");
    let b = m
        .adds
        .iter()
        .map(|c| c.last().expect("adds") + 1)
        .min()
        .expect("blocks");
    (a, b)
}

/// The Gated trace's data loads over cycles `[a, b)`, and their plan's
/// ballast bits.
fn window(t: &Trace, a: u64, b: u64) -> (Vec<f64>, u32) {
    let d: Vec<f64> = t.rows[a as usize..b as usize]
        .iter()
        .map(|r| r.data_f)
        .collect();
    let plan = Ballast::plan(Some(BALLAST), &d, &t.stage, t.vdd);
    (d, plan.bits)
}

/// What the trace says of one run: cycles, Gated peak and mean (pF),
/// ballast bits, enable (pJ), cycles below the peak.
fn measure(r: &Run) -> (usize, f64, f64, u32, f64, usize) {
    let t = tank_trace::rows(r.engine.array().config(), Mode::Gated).expect("trace");
    let short = t
        .rows
        .iter()
        .filter(|x| x.data_f < t.peak_f() - 1e-18)
        .count();
    (
        t.rows.len(),
        t.peak_f() * 1e12,
        t.mean_f() * 1e12,
        t.bits,
        t.enable_j() * 1e12,
        short,
    )
}

/// The provenance labels: ChaCha20 vetted, ARX-256 research-only with
/// its warning.
#[test]
fn arx256_is_research_only_and_chacha20_vetted() {
    assert_eq!(
        (CHACHA20, STATUS),
        (CipherStatus::Vetted, CipherStatus::ResearchOnly)
    );
    assert_eq!(
        (CHACHA20.label(), STATUS.label()),
        ("vetted", "research-only")
    );
    assert_eq!(CHACHA20.warning(), None);
    assert_eq!(STATUS.warning(), Some(RESEARCH_ONLY_WARNING));
    assert!(RESEARCH_ONLY_WARNING.contains("NOT undergone independent cryptanalysis"));
}

/// The reference: decryption inverts encryption, and CTR is its own
/// inverse.
#[test]
fn the_reference_inverts_and_ctr_round_trips() {
    let k: [u32; 8] = arx256::words(&CHACHA20_KEY);
    for c in 0..64u32 {
        let x = arx256::ctr_block(c, &CHACHA20_NONCE);
        let y = arx256::encrypt_block(x, &k);
        assert_ne!(y, x);
        assert_eq!(arx256::decrypt_block(y, &k), x);
    }
    let ct = arx256::encrypt(&CHACHA20_KEY, 1, &CHACHA20_NONCE, SUNSCREEN);
    assert_eq!(
        arx256::encrypt(&CHACHA20_KEY, 1, &CHACHA20_NONCE, &ct),
        SUNSCREEN
    );
}

/// Baseline A's message on the array: the reference's ciphertext and
/// keystream blocks, the key returned, every register 0 at the end; then
/// backward to the initial state.
#[test]
fn arx256_ctr_runs_on_the_array_and_back_with_every_register_zero() {
    let (mut run, m) = arx(SUNSCREEN);
    let k: [u32; 8] = arx256::words(&CHACHA20_KEY);
    for (j, u) in unload(&run, &m).iter().enumerate() {
        let x = arx256::ctr_block(CHACHA20_COUNTER + j as u32, &CHACHA20_NONCE);
        assert_eq!(u.stream, arx256::encrypt_block(x, &k), "block {j}");
        assert_eq!(u.key, k, "block {j}: the key returned");
    }
    let st = run.engine.state();
    assert!(
        st.regs.iter().flatten().all(|&w| w == 0),
        "every register 0"
    );
    assert!(st.inputs.iter().all(|i| i.is_empty()), "every input taken");
    let cycles = run.engine.counters().cycles;
    assert_eq!(run.engine.run(cycles, true).expect("backward"), cycles);
    assert_eq!(run.engine.state(), &run.initial, "the initial state again");
}

/// The tank load under the unmodified `tank_trace` and `Ballast::plan`:
/// ARX-256 on Baseline A's 114 bytes and on four whole blocks (128
/// bytes), and ChaCha20 on the 114 bytes, Gated, whole run; ARX-256 over
/// its rounds window; Clocked, flat by construction for both. Over the
/// window every cycle loads alike: no ballast bit. The whole run has
/// cycles with no addition in them (every cycle before the first one,
/// and the data and output moves at the end), each 40 stages short of the
/// peak: 6 bits, the least four PEs can have; Baseline A's last block has
/// 5 data words, so its PE ends 9 cycles early, 72 stages short: 7 bits.
#[test]
fn arx256_rail_load_is_flat_over_the_rounds_and_flatter_than_chacha20() {
    let (run, m) = arx(SUNSCREEN);
    let (full, fm) = arx(&padded());
    let chacha = chacha20();
    let got = [measure(&run), measure(&full), measure(&chacha)];
    for (name, g) in ["ARX-256 114 B", "ARX-256 128 B", "ChaCha20 114 B"]
        .iter()
        .zip(&got)
    {
        println!(
            "| {name} | Gated | {} | {:.4} | {:.4} | {:.5} | {} | {:.4} | {} |",
            g.0,
            g.1,
            g.2,
            g.1 / g.2,
            g.3,
            g.4,
            g.5
        );
    }
    let mut windows = Vec::new();
    for (r, mm) in [(&run, &m), (&full, &fm)] {
        let t = tank_trace::rows(r.engine.array().config(), Mode::Gated).expect("trace");
        let (a, b) = rounds_window(mm);
        let (d, bits) = window(&t, a, b);
        let lo = d.iter().copied().fold(f64::MAX, f64::min);
        let hi = d.iter().copied().fold(0.0, f64::max);
        println!(
            "rounds window {a}..{b}: {} cycles, {:.4}..{:.4} pF, {bits} ballast bits",
            b - a,
            lo * 1e12,
            hi * 1e12
        );
        assert_eq!((hi - lo, bits), (0.0, 0), "flat over the rounds");
        assert_eq!(hi, t.peak_f(), "the window is at the peak");
        windows.push((a, b));
    }
    for r in [&run, &full, &chacha] {
        let t = tank_trace::rows(r.engine.array().config(), Mode::Clocked).expect("trace");
        assert!(
            (t.peak_f() / t.mean_f() - 1.0).abs() < 1e-12 && t.bits == 0,
            "Clocked is flat"
        );
    }
    println!("pinned: {got:?} {windows:?}");
    assert_eq!(windows, WINDOWS);
    for (g, want) in got.iter().zip(TANK) {
        assert_eq!((g.0, g.3, g.5), (want.0, want.3, want.5), "{got:?}");
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1e-9);
        assert!(
            close(g.1, want.1) && close(g.2, want.2) && close(g.4, want.4),
            "{got:?}"
        );
    }
    assert!(got[0].4 * 100.0 < got[2].4, "ballast enable");
    assert!(got[0].1 / got[0].2 < got[2].1 / got[2].2, "peak / mean");
}

/// Both ciphers on Baseline A's 114 bytes, priced by the ledger at every
/// pick, η and mode against Baseline A's measured `chacha20` row (the
/// same message) and `aes128` row (a block of AES-128).
#[test]
fn arx256_and_chacha20_on_the_array_against_baseline_a() {
    let (run, _) = arx(SUNSCREEN);
    let chacha = chacha20();
    let t = Tables::committed().expect("tables");
    let a = Baseline::row(recant_energy::BASELINE_A_TSV, "chacha20").expect("row");
    let s = Baseline::row(recant_energy::BASELINE_A_TSV, "aes128").expect("row");
    println!(
        "Baseline A: chacha20 {:.3} nJ, aes128 {:.3} nJ",
        a.energy * 1e9,
        s.energy * 1e9
    );
    println!(
        "| pick | label | η | mode | ARX-256 (nJ) | ChaCha20 (nJ) | M chacha20 ARX-256 | M chacha20 ChaCha20 | M aes128 ARX-256 | ChaCha20 / ARX-256 |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    let mut got = Vec::new();
    for p in Prices::all(&t).expect("prices") {
        for &eta in p.etas() {
            for mode in Mode::ALL {
                let e = |r: &Run| {
                    let k = r.engine.counters();
                    Ledger::of(k, &Shape::of(r.engine.array().config()), &p, eta, mode).total()
                };
                let (x, y) = (e(&run), e(&chacha));
                println!(
                    "| {} | {} | {eta} | {} | {:.3}..{:.3} | {:.3}..{:.3} | {:.2}..{:.2} | {:.2}..{:.2} | {:.1}..{:.1} | {:.3}..{:.3} |",
                    p.name,
                    p.label(),
                    mode.name(),
                    x.0 * 1e9,
                    x.1 * 1e9,
                    y.0 * 1e9,
                    y.1 * 1e9,
                    a.energy / x.1,
                    a.energy / x.0,
                    a.energy / y.1,
                    a.energy / y.0,
                    s.energy / x.1,
                    s.energy / x.0,
                    y.0 / x.0,
                    y.1 / x.1
                );
                assert!(
                    x.0 < y.0 && x.1 < y.1,
                    "{} {eta} {}: ARX-256 is cheaper",
                    p.name,
                    mode.name()
                );
                got.push((x.0 * 1e9, x.1 * 1e9, y.0 * 1e9, y.1 * 1e9));
            }
        }
    }
    println!("pinned: {got:?}");
    assert_eq!((a.energy * 1e9 * 1e3).round(), 105_185.0);
    assert_eq!((s.energy * 1e9 * 1e3).round(), 5_957_828.0);
    assert_eq!(got.len(), LEDGER.len());
    for (g, w) in got.iter().zip(LEDGER) {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs();
        assert!(
            close(g.0, w.0) && close(g.1, w.1) && close(g.2, w.2) && close(g.3, w.3),
            "{got:?}"
        );
    }
}

/// The rounds windows (114 B, 128 B).
const WINDOWS: [(u64, u64); 2] = [(85, 399); 2];
/// Per run (ARX-256 114 B, 128 B, ChaCha20 114 B): cycles, Gated peak and
/// mean (pF), ballast bits, enable (pJ), cycles below the peak.
const TANK: [(usize, f64, f64, u32, f64, usize); 3] = [
    (
        448,
        4.020828067474988,
        4.014240186436621,
        7,
        0.04223106747999999,
        64,
    ),
    (
        448,
        4.020828067474988,
        4.014906376653984,
        6,
        0.0346672942,
        64,
    ),
    (
        460,
        4.576282666486996,
        4.241135563202548,
        10,
        14.227457539680064,
        376,
    ),
];
/// The ledger totals (nJ): ARX-256 low, high; ChaCha20 low, high; by
/// pick, η and mode.
const LEDGER: [(f64, f64, f64, f64); 12] = [
    (
        38.66213623089334,
        51.2292227905471,
        39.6977291656494,
        52.60143411529389,
    ),
    (
        2.073307919162275,
        2.2577376188487603,
        2.2862404242060275,
        2.5208685240755644,
    ),
    (
        17.516372175140674,
        23.60694669779287,
        17.985560715546228,
        24.239275627198044,
    ),
    (
        1.0762738171588258,
        1.1577267917483127,
        1.1726911650050529,
        1.2781024347815855,
    ),
    (
        13.085831134887698,
        17.819422183120516,
        13.436344468857905,
        18.296728134454103,
    ),
    (
        0.8673714338819111,
        0.9272483327367885,
        0.9393760821248467,
        1.0177133494057018,
    ),
    (
        22.653574502075784,
        28.614633696667514,
        23.26036667623853,
        29.381097099256824,
    ),
    (
        1.2774056900965185,
        1.3678735788815612,
        1.402826786610255,
        1.5172450813264522,
    ),
    (
        15.609903279723119,
        19.420378701392014,
        16.028025689001417,
        19.940567416607873,
    ),
    (
        0.9481744470990596,
        1.004603968428979,
        1.0349187404111324,
        1.1065926856605004,
    ),
    (
        12.772869037386608,
        15.71713710607269,
        13.11499945803089,
        16.13813184998535,
    ),
    (
        0.8155674186695268,
        0.858287041996688,
        0.8867335551364849,
        0.9411910262950465,
    ),
];
