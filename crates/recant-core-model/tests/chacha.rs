//! ChaCha20 as the second Baseline A workload (#401): Baseline A's
//! `chacha20` (RFC 8439 §2.4.2's 114 bytes in two blocks from counter 1)
//! on the core, each block the lifted rounds (#360, #361) and then the
//! finish written in Recant (`support::chacha`), equal to
//! `chacha20::block_words` and `encrypt` forward and back to the start
//! backward; and its energy against Baseline A's measured `chacha20` row
//! at every pick and η, core only and with the data banks' words held,
//! priced and kept apart as #392 kept crc32's input.

mod support;

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_workloads::chacha20::{block_words, initial_state, rounds as golden_rounds};
use support::chacha::{
    Block, baseline_a, blocks, emitted, emu, finish, finish_end, finish_start, rounds, rounds_end,
    rounds_start,
};
use support::configs::{CONFIGS, banks_held, f, m_plus, rows};

/// The RFC 8439 blocks: §2.3.2 (key 00..1f, counter 1, nonce
/// 000000090000004a00000000) and A.1's five (zero key, counters 0 and 1;
/// key ..01, counter 1; key 00ff.., counter 2; zero key, counter 0, nonce
/// ..02), each with a full 64-byte chunk of zeros, so its ciphertext is its
/// keystream.
fn rfc_blocks() -> Vec<Block> {
    let mut k1 = [0u8; 32];
    k1[31] = 1;
    let mut kff = [0u8; 32];
    kff[1] = 0xff;
    let mut n2 = [0u8; 12];
    n2[11] = 2;
    let n232 = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let k = core::array::from_fn(|i| i as u8);
    [
        (k, 1, n232),
        ([0; 32], 0, [0; 12]),
        ([0; 32], 1, [0; 12]),
        (k1, 1, [0; 12]),
        (kff, 2, [0; 12]),
        ([0; 32], 0, n2),
    ]
    .into_iter()
    .map(|(key, counter, nonce)| Block {
        key,
        counter,
        nonce,
        chunk: vec![0; 64],
    })
    .collect()
}

/// Baseline A's two blocks, then the RFC blocks, then chunks of every tail
/// length the finish masks (1 to 3 bytes past a word, and a word).
fn all_blocks() -> Vec<Block> {
    let (key, counter, nonce, data) = baseline_a();
    let mut out = blocks(key, counter, nonce, data);
    out.extend(rfc_blocks());
    for n in [1, 2, 3, 4, 49, 63] {
        let chunk: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
        out.extend(blocks(key, 7, nonce, &chunk));
    }
    out
}

/// Each block's two programs on R-MIR and the emulator: the rounds give
/// `chacha20::rounds` with the start words kept, the finish gives
/// `block_words` and the chunk's ciphertext; backward each gives its start
/// back. Baseline A's blocks give the words Baseline A emits.
#[test]
fn each_block_equals_block_words_and_runs_back_to_its_start() {
    let (l, rc) = rounds();
    let w = l.memory.as_ref().expect("memory");
    let rmir = recant_mir::wf::check(&w.module).expect("checked");
    recant_mir::park::check(&rmir).expect("no SParked possible");
    let fuel = recant_lift::wrap::FUEL;
    let (key, counter, nonce, data) = baseline_a();
    let mut out = Vec::new();
    for (j, b) in all_blocks().iter().enumerate() {
        let start = rounds_start(b);
        let end = emu(rc, &start, EmuDir::Forward);
        let (state, kept) = rounds_end(&end);
        let init = initial_state(&b.key, b.counter, &b.nonce);
        let mut want = init;
        golden_rounds(&mut want);
        assert_eq!((state, kept), (want, init), "block {j}'s rounds");
        assert_eq!(emu(rc, &end, EmuDir::Backward), start, "block {j} back");
        assert_eq!(
            interp::run(&rmir, Dir::Forward, fuel, 64, &start),
            Ok(end.clone())
        );
        assert_eq!(interp::run(&rmir, Dir::Backward, fuel, 64, &end), Ok(start));
        let (fm, fc) = finish(b.chunk.len());
        let c = recant_mir::wf::check(&fm).expect("checked");
        recant_mir::park::check(&c).expect("no SParked possible");
        let s2 = finish_start(&fm, b, &end);
        let e2 = emu(&fc, &s2, EmuDir::Forward);
        assert_eq!(e2, finish_end(&fm, b), "block {j}'s finish");
        let v = fm.vars.len();
        assert_eq!(e2[v..v + 16], block_words(&b.key, b.counter, &b.nonce));
        assert_eq!(
            emu(&fc, &e2, EmuDir::Backward),
            s2,
            "block {j}'s finish back"
        );
        assert_eq!(interp::run(&c, Dir::Forward, 1, 1, &s2), Ok(e2.clone()));
        assert_eq!(interp::run(&c, Dir::Backward, 1, 1, &e2), Ok(s2));
        if j < 2 {
            out.extend(support::chacha::ciphertext(&fm, b, &e2));
        }
    }
    assert_eq!(out, emitted(key, counter, nonce, data));
    assert_eq!(out.len(), data.len().div_ceil(4));
}

/// Baseline A's two blocks on the core, each a thread of its own, in
/// lockstep with the emulator there and back (`support::chacha::on_core`):
/// the words Baseline A emits.
#[test]
fn baseline_a_runs_on_the_core_in_lockstep() {
    let (key, counter, nonce, data) = baseline_a();
    let r = support::chacha::on_core(&blocks(key, counter, nonce, data));
    assert_eq!(r.out, emitted(key, counter, nonce, data));
    println!(
        "retired {:?} {}, touched {:?}",
        r.retired, r.events.retired, r.touched
    );
}

/// Baseline A's `chacha20` row on the core (#401): the two blocks, each a
/// thread of its own, the lifted rounds then the finish; against the
/// measured row on the whole run (the only basis the row gives: no
/// per-loop count of its RV32 run exists), at every pick and η, as run,
/// idle stopped and with a full barrel: core only; with the 16 state words
/// per block held in the data banks; with every word the run holds there
/// (the state, the kept start words, the chunk's words). The banks are
/// priced [I] and kept apart, held as each configuration holds its
/// contexts (`support::configs::banks_held`, #392's treatment).
#[test]
#[ignore = "tier2"]
fn tier2_chacha20_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
    let (key, counter, nonce, data) = baseline_a();
    let bl = blocks(key, counter, nonce, data);
    let r = support::chacha::on_core(&bl);
    assert_eq!(r.out, emitted(key, counter, nonce, data));
    let ev = &r.events;
    let t = Tables::committed().expect("the committed tables");
    let prices = Prices::all(&t).expect("prices at every pick");
    let tb = Baseline::of(&t, "chacha20").expect("Baseline A's chacha20 row");
    let w = Workload {
        name: "ChaCha20, Recant: the lifted rounds and the finish (#401)",
        how: "one run: each block a thread of its own, the lifted rounds then the finish on its data bank",
        runs: 1.0,
        units: (data.len() as f64, "byte"),
        events: ev,
        bits: r.bits,
    };
    let text = markdown(&w, &tb, &prices);
    println!("{text}");
    assert!(text.contains("UNCALIBRATED"));
    println!("{}", assumptions(&prices));
    let rounds: u64 = r.retired.iter().map(|x| x[0]).sum();
    let finish: u64 = r.retired.iter().map(|x| x[1]).sum();
    // like for like: Recant's whole run against RV32's whole run
    let ratio = ev.retired as f64 / tb.retired;
    println!(
        "ChaCha20 on the core: {} PISA-T per run ({:?} by block: rounds, finish), {rounds} of them the lifted \
         rounds and {finish} the finish; {} MEM accesses ({:?} by stage: rounds, finish); data-bank words by thread {:?}. Baseline A's chacha20: \
         {} RV32 per run, as run (its call, initial state, serialisation, byte XOR, Vec and emit included). \
         Code ratio, whole run against whole run: {ratio:.2}×",
        ev.retired, r.retired, ev.mem_accesses, r.mem, r.touched, tb.retired,
    );
    let state = vec![support::chacha::STATE_WORDS; bl.len()];
    let all = r.touched[..bl.len()].to_vec();
    println!(
        "\nApart from the core, nJ per run, clocked: the MEM accesses at the [I] `memory` class (an upper bound); \
         the data banks [I] held every cycle (`Ledger::hold_mem` for every word): the 16 state words per block, \
         and every word the run holds ({} words).\n\n\
         | pick | η | core: as run | idle stopped | full barrel | MEM [I], {} accesses | state banks held [I] | \
         all banks held [I] |\n|---|---|---|---|---|---|---|---|",
        all.iter().sum::<usize>(),
        ev.mem_accesses,
    );
    let mut got = Vec::new();
    for pr in &prices {
        for &eta in pr.etas() {
            let l = Ledger::of(ev, &w.bits, pr, eta, Gating::Clocked, Hold::All);
            let rw = rows(&w, &tb, pr, eta);
            let n = w.bits.contexts;
            assert!(near(banks_held(ev, &all, n, pr, eta, 0), l.hold_mem));
            println!(
                "| {} | {eta} | {} | {} | {} | {} | {} | {} |",
                pr.name,
                f(rw[0].run, 1e9, 2),
                f(rw[1].run, 1e9, 2),
                f(rw[2].run, 1e9, 2),
                f(l.memory, 1e9, 2),
                f(banks_held(ev, &state, n, pr, eta, 0), 1e9, 2),
                f(l.hold_mem, 1e9, 2),
            );
            let mut row = vec![nj(rw[0].run), nj(l.memory)];
            for (i, x) in rw.iter().enumerate() {
                let s = banks_held(ev, &state, n, pr, eta, i);
                let a = banks_held(ev, &all, n, pr, eta, i);
                row.extend([
                    x.m_run,
                    nj(s),
                    m_plus(&tb, x.run, s),
                    nj(a),
                    m_plus(&tb, x.run, a),
                ]);
            }
            got.push((pr.name.clone(), eta, row));
        }
    }
    println!(
        "\nM against Baseline A's measured chacha20 row, whole run against whole run. UNCALIBRATED, core only, \
         plus as stated: with the 16 state words per block held in the data banks [I]; with every word the run \
         holds there [I] (the state, the kept start words, the chunk's words). The banks are held as each \
         configuration holds its contexts: as run, every cycle; idle stopped, each thread's bank until its \
         context is released (its stop charge left out); full barrel, N banks of the run's mean size per \
         thread, one cycle per instruction.\n\n\
         | pick | η | configuration | core only | state banks held [I], nJ | + state banks [I] | all banks \
         held [I], nJ | + all banks [I] |\n|---|---|---|---|---|---|---|---|"
    );
    for (name, eta, row) in &got {
        for (i, cfg) in CONFIGS.iter().enumerate() {
            let c = &row[2 + 5 * i..7 + 5 * i];
            println!(
                "| {name} | {eta} | {cfg} | {} | {} | {} | {} | {} |",
                f(c[0], 1.0, 3),
                f(c[1], 1.0, 2),
                f(c[2], 1.0, 3),
                f(c[3], 1.0, 2),
                f(c[4], 1.0, 3),
            );
        }
    }
    let rows: Vec<&Vec<(f64, f64)>> = got.iter().map(|g| &g.2).collect();
    println!("pinned: {rows:?}");
    assert_eq!((ev.retired, rounds, finish), RETIRED);
    assert_eq!(r.retired, BY_BLOCK);
    assert_eq!(all, TOUCHED);
    assert_eq!(r.mem, MEM);
    assert_eq!(r.mem.iter().sum::<u64>(), ev.mem_accesses);
    assert!((ratio - RATIO).abs() < 1e-4, "{ratio}");
    assert_eq!(rows.len(), PINNED.len());
    for (x, want) in rows.iter().zip(PINNED) {
        assert_eq!(x.len(), want.len());
        for (a, b) in x.iter().zip(want) {
            assert!(near(*a, b), "{rows:?}");
        }
    }
    // where it wins at its low end: core only, with a full barrel at each
    // pick's top η and nowhere else; with the state's banks held, nowhere
    let wins = |i: usize| PINNED.map(|r| r[i].0 > 1.0);
    let top = [false, false, true, false, false, true];
    let core_only = [wins(2), wins(7), wins(12)];
    assert_eq!(core_only, [[false; 6], [false; 6], top]);
    for i in [4, 6, 9, 11, 14, 16] {
        assert_eq!(wins(i), [false; 6], "{i}");
    }
}

/// `x` joules as nJ.
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// `x` is `want` within one part in 10^4, at both ends.
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// PISA-T retired per run: all, the lifted rounds', the finish's.
const RETIRED: (u64, u64, u64) = (35_475, 34_858, 617);
/// By block: the rounds, the finish.
const BY_BLOCK: [[u64; 2]; 2] = [[17_429, 318], [17_429, 299]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 46];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [13_624, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 5.3043;
/// By pick and η: core nJ per run (clocked); MEM [I] nJ; then for each
/// configuration (as run, idle stopped, full barrel): M core only, the
/// state banks nJ, M with them, all banks nJ, M with them.
const PINNED: [[(f64, f64); 17]; 6] = [
    // stage2-10MHz, η 0.9457
    [
        (647.877, 688.49),
        (238.355, 698.344),
        (0.152827, 0.162407),
        (93.9718, 98.7103),
        (0.133664, 0.141835),
        (276.042, 289.962),
        (0.107537, 0.113884),
        (0.288198, 0.30945),
        (93.921, 98.6569),
        (0.226888, 0.242474),
        (275.896, 289.808),
        (0.160665, 0.170834),
        (0.382341, 0.406309),
        (93.9046, 98.6397),
        (0.281458, 0.298184),
        (275.845, 289.754),
        (0.186246, 0.196743),
    ],
    // stage2-10MHz, η 0.9779
    [
        (292.012, 309.222),
        (238.355, 698.344),
        (0.340273, 0.360327),
        (42.4142, 44.3428),
        (0.297597, 0.314628),
        (124.592, 130.257),
        (0.23942, 0.252566),
        (0.641092, 0.68663),
        (42.3913, 44.3188),
        (0.504785, 0.537845),
        (124.526, 130.188),
        (0.357509, 0.378807),
        (0.851292, 0.901463),
        (42.3838, 44.311),
        (0.62664, 0.661323),
        (124.503, 130.164),
        (0.414637, 0.436192),
    ],
    // stage2-10MHz, η 0.9858
    [
        (204.704, 216.172),
        (238.355, 698.344),
        (0.486742, 0.514011),
        (29.765, 31.0041),
        (0.425689, 0.448759),
        (87.4346, 91.0747),
        (0.342461, 0.360172),
        (0.91639, 0.979556),
        (29.7489, 30.9874),
        (0.721637, 0.767106),
        (87.3883, 91.0265),
        (0.511157, 0.540132),
        (1.21773, 1.28595),
        (29.7437, 30.982),
        (0.896337, 0.943113),
        (87.372, 91.0095),
        (0.593068, 0.621886),
    ],
    // stage2-1MHz, η 0.9631
    [
        (380.098, 399.77),
        (238.355, 698.344),
        (0.263202, 0.276823),
        (55.1708, 57.4946),
        (0.230108, 0.241736),
        (162.064, 168.89),
        (0.185031, 0.194075),
        (0.495623, 0.525449),
        (55.1409, 57.4635),
        (0.390048, 0.412),
        (161.978, 168.801),
        (0.276096, 0.290482),
        (0.658475, 0.692554),
        (55.1313, 57.4534),
        (0.484334, 0.508158),
        (161.948, 168.769),
        (0.320243, 0.335225),
    ],
    // stage2-1MHz, η 0.9777
    [
        (263.597, 275.6),
        (238.355, 698.344),
        (0.381785, 0.39917),
        (38.3005, 39.7048),
        (0.333709, 0.348529),
        (112.508, 116.633),
        (0.268259, 0.279763),
        (0.718371, 0.756584),
        (38.2798, 39.6834),
        (0.565232, 0.593283),
        (112.448, 116.571),
        (0.400013, 0.418336),
        (0.955146, 0.998641),
        (38.2731, 39.6764),
        (0.702227, 0.732545),
        (112.427, 116.549),
        (0.464116, 0.483125),
    ],
    // stage2-1MHz, η 0.9847
    [
        (207.74, 216.067),
        (238.355, 698.344),
        (0.486979, 0.506499),
        (30.212, 31.1755),
        (0.425574, 0.44219),
        (88.7477, 91.578),
        (0.342018, 0.354888),
        (0.915682, 0.958795),
        (30.1956, 31.1586),
        (0.720352, 0.751907),
        (88.7007, 91.5296),
        (0.509692, 0.530229),
        (1.21832, 1.26715),
        (30.1904, 31.1532),
        (0.895352, 0.929285),
        (88.6842, 91.5125),
        (0.591531, 0.612739),
    ],
];
