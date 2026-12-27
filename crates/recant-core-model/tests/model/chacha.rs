//! ChaCha20 as the second Baseline A workload (#401): Baseline A's
//! `chacha20` (RFC 8439 §2.4.2's 114 bytes in two blocks from counter 1)
//! on the core, each block the lifted rounds (#360, #361) and then the
//! finish written in Recant (`support::chacha`), equal to
//! `chacha20::block_words` and `encrypt` forward and back to the start
//! backward; and its energy against Baseline A's measured `chacha20` row
//! at every pick and η, core only and with the data banks' words held,
//! priced and kept apart as #392 kept crc32's input.

use crate::support;

#[cfg(feature = "opt-in")]
use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
#[cfg(feature = "opt-in")]
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_workloads::chacha20::{block_words, initial_state, rounds as golden_rounds};
use support::chacha::{
    Block, baseline_a, blocks, emitted, emu, finish, finish_end, finish_start, rounds, rounds_end,
    rounds_start,
};
#[cfg(feature = "opt-in")]
use support::chacha::{RETIRED, move_bound, rounds_layout};
#[cfg(feature = "opt-in")]
use support::configs::{CONFIGS, banks_held, f, m_plus, rows};
#[cfg(feature = "opt-in")]
use support::restated;
#[cfg(feature = "opt-in")]
use support::restated_pins_dual as pins;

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
        let v = fm.vars.len();
        // the finish starts from the rounds' words, not the keystream: the
        // initial-state add is the finish's, not the host's
        let ks = block_words(&b.key, b.counter, &b.nonce);
        assert_eq!(s2[v..v + 16], want, "block {j}'s finish start");
        assert_ne!(want, ks, "block {j}: the add changes the words");
        let e2 = emu(&fc, &s2, EmuDir::Forward);
        assert_eq!(e2, finish_end(&fm, b), "block {j}'s finish");
        assert_eq!(e2[v..v + 16], ks);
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

/// A non-input variable the rounds leave nonzero is refused, not dropped
/// by the host's move (a near miss of `rounds_end`'s check).
#[test]
#[should_panic(expected = "ends 0x1")]
fn a_dirty_rounds_variable_is_refused() {
    let (l, rc) = rounds();
    let w = l.memory.as_ref().expect("memory");
    let (key, counter, nonce, data) = baseline_a();
    let mut end = emu(
        rc,
        &rounds_start(&blocks(key, counter, nonce, data)[0]),
        EmuDir::Forward,
    );
    let x = (0..w.module.vars.len())
        .find(|i| !w.inputs.contains(i))
        .expect("a non-input variable");
    end[x] = 1;
    rounds_end(&end);
}

/// Baseline A's two blocks on the core, each a thread of its own, in
/// lockstep with the emulator there and back (`support::chacha::on_core`):
/// the words Baseline A emits, and both stages (the rounds and the finish)
/// run back on the core as far as they ran forward.
#[test]
fn baseline_a_runs_on_the_core_in_lockstep() {
    let (key, counter, nonce, data) = baseline_a();
    let r = support::chacha::on_core(&blocks(key, counter, nonce, data), false);
    assert_eq!(r.out, emitted(key, counter, nonce, data));
    assert_eq!(r.back, r.retired, "each stage back on the core");
    assert!(r.retired.iter().flatten().all(|n| *n > 0));
}

/// Baseline A's `chacha20` row on the core (#401): the two blocks, each a
/// thread of its own, the lifted rounds then the finish; against the
/// measured row on the whole run (the only basis the row gives: no
/// per-loop count of its RV32 run exists), at every pick and η, as run,
/// idle stopped and with a full barrel. Core only means MEM and IMEM apart
/// on both sides: Baseline A's figure is the PicoRV32 netlist alone, its
/// memory the testbench's. Beside it: with the MEM accesses at the [I]
/// `memory` class; with the 16 state words per block held in the data
/// banks [I]; with every bank word the run reaches [I] (each thread's
/// highest address + 1: the state and the rounds' spill frame, which the
/// finish reuses); and with the host's move between the programs, bounded
/// (`support::chacha::move_bound`). The banks are kept apart and held as
/// each configuration holds its contexts (`support::configs::banks_held`,
/// #392's treatment).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Baseline A energy pins"]
fn chacha20_on_core_against_baseline_a() {
    let (key, counter, nonce, data) = baseline_a();
    let bl = blocks(key, counter, nonce, data);
    let r = support::chacha::on_core(&bl, false);
    assert_eq!(r.out, emitted(key, counter, nonce, data));
    assert_eq!(r.back, r.retired);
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
    restated::check(&w, &tb, &prices, &pins::CHACHA, pins::CHACHA_WINS);
    let rounds: u64 = r.retired.iter().map(|x| x[0]).sum();
    let finish: u64 = r.retired.iter().map(|x| x[1]).sum();
    // like for like: Recant's whole run against RV32's whole run
    let ratio = ev.retired as f64 / tb.retired;
    let (vars, resident, frame) = rounds_layout();
    let (lo, hi) = frame.expect("the rounds spill");
    let state_io = 2 * (support::chacha::STATE_WORDS * bl.len()) as u64;
    let (move_pisa, move_acc) = move_bound(&bl);
    println!(
        "ChaCha20 on the core: {} PISA-T per run ({:?} by block: rounds, finish), {rounds} of them the lifted \
         rounds and {finish} the finish; {} MEM accesses ({:?} by stage: rounds, finish; of the rounds', {state_io} \
         the state's loads and stores, {} spills). The lifted rounds have {vars} variables, {resident} in registers \
         and {} in the bank words {lo}..={hi} (their spill frame); the finish's start words and chunk (16..48) reuse \
         that frame. Bank words reached by thread {:?} (the highest address + 1). Baseline A's chacha20: {} RV32 \
         per run, as run (its call, initial state, serialisation, byte XOR, Vec and emit included). Code ratio, \
         whole run against whole run: {ratio:.2}×. The host's move between the programs, were the core to make it \
         (an upper bound): {move_pisa} PISA-T and {move_acc} bank accesses per run.",
        ev.retired,
        r.retired,
        ev.mem_accesses,
        r.mem,
        r.mem[0] - state_io,
        vars - resident,
        r.touched,
        tb.retired,
    );
    let state = vec![support::chacha::STATE_WORDS; bl.len()];
    let all = r.touched[..bl.len()].to_vec();
    let got = figures(&w, &tb, &prices, (&state, &all), (move_pisa, move_acc));
    print_m(&got);
    let rows: Vec<&Vec<(f64, f64)>> = got.iter().map(|g| &g.2).collect();
    println!("pinned: {rows:?}");
    assert_eq!((ev.retired, rounds, finish), RETIRED);
    assert_eq!(r.retired, BY_BLOCK);
    assert_eq!(all, TOUCHED);
    assert_eq!(r.mem, MEM);
    assert_eq!(r.mem.iter().sum::<u64>(), ev.mem_accesses);
    assert_eq!((vars, resident, lo, hi), LAYOUT);
    assert_eq!((move_pisa, move_acc), MOVE);
    assert!((ratio - RATIO).abs() < 1e-4, "{ratio}");
    assert_eq!(rows.len(), PINNED.len());
    for (x, want) in rows.iter().zip(PINNED) {
        assert_eq!(x.len(), want.len());
        for (a, b) in x.iter().zip(want) {
            assert!(near(*a, b), "{rows:?}");
        }
    }
    // where it wins at its low end, by configuration (#624): full barrel wins
    // at every pick and η even with MEM or all banks priced; idle stopped wins
    // everywhere (since #770; before, all-banks at stage2-10MHz η=0.9464 did
    // not); as run wins at every pick and η above stage2-10MHz η=0.9464.
    let wins = |i: usize| PINNED.map(|r| r[i].0 > 1.0);
    let all = [true; 6];
    let above_lo = [false, true, true, true, true, true];
    for (i, (core, all_banks)) in [(above_lo, above_lo), (all, all), (all, all)]
        .iter()
        .enumerate()
    {
        let b = 3 + 8 * i;
        for j in [0, 2, 5, 7] {
            assert_eq!(wins(b + j), *core, "{i} {j}");
        }
        assert_eq!(wins(b + 4), *all_banks, "{i} 4");
    }
}

/// By pick and η: the pick, η, and the row [`PINNED`] states.
#[cfg(feature = "opt-in")]
type Figures = Vec<(String, f64, Vec<(f64, f64)>)>;

/// The rows of [`PINNED`] for `w` against `tb`, printing the table of what
/// is apart from the core: the banks held for `state` and `all` words per
/// thread, and the move's `(PISA-T, accesses)`.
#[cfg(feature = "opt-in")]
fn figures(
    w: &Workload,
    tb: &Baseline,
    prices: &[Prices],
    (state, all): (&[usize], &[usize]),
    (move_pisa, move_acc): (u64, u64),
) -> Figures {
    let ev = w.events;
    println!(
        "\nApart from the core, nJ per run, clocked. MEM accesses and the move's bank accesses at the `memory` \
         class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound; Baseline A prices no memory either: its figure is the netlist alone); the data \
         banks [I] held every cycle (`Ledger::hold_mem` for every word): the 16 state words per block, and every \
         bank word the run reaches ({} words: the state and the rounds' spill frame).\n\n\
         | pick | η | core: as run | idle stopped | full barrel | MEM, {} accesses | move [I], {move_acc} \
         accesses | state banks held [I] | all banks held [I] |\n|---|---|---|---|---|---|---|---|---|",
        all.iter().sum::<usize>(),
        ev.mem_accesses,
    );
    let mut got = Vec::new();
    for pr in prices {
        for &eta in pr.etas() {
            let l = Ledger::of(ev, &w.bits, pr, eta, Gating::Clocked, Hold::All);
            let rw = rows(w, tb, pr, eta);
            let n = w.bits.contexts;
            assert!(near(banks_held(ev, all, n, pr, eta, 0), l.hold_mem));
            let class = pr.memory_class();
            let moved = (class.0 * move_acc as f64, class.1 * move_acc as f64);
            println!(
                "| {} | {eta} | {} | {} | {} | {} | {} | {} | {} |",
                pr.name,
                f(rw[0].run, 1e9, 2),
                f(rw[1].run, 1e9, 2),
                f(rw[2].run, 1e9, 2),
                f(l.memory, 1e9, 2),
                f(moved, 1e9, 2),
                f(banks_held(ev, state, n, pr, eta, 0), 1e9, 2),
                f(l.hold_mem, 1e9, 2),
            );
            let mut row = vec![nj(rw[0].run), nj(l.memory), nj(moved)];
            for (i, x) in rw.iter().enumerate() {
                let s = banks_held(ev, state, n, pr, eta, i);
                let a = banks_held(ev, all, n, pr, eta, i);
                // the move's PISA-T at the configuration's mean core energy
                // per instruction
                let k = move_pisa as f64 / ev.retired as f64;
                let mv = (x.run.0 * k, x.run.1 * k);
                row.extend([
                    x.m_run,
                    nj(s),
                    m_plus(tb, x.run, s),
                    nj(a),
                    m_plus(tb, x.run, a),
                    m_plus(tb, x.run, l.memory),
                    nj(mv),
                    m_plus(tb, x.run, mv),
                ]);
            }
            got.push((pr.name.clone(), eta, row));
        }
    }
    got
}

/// The M table of [`figures`]' rows.
#[cfg(feature = "opt-in")]
fn print_m(got: &Figures) {
    println!(
        "\nM against Baseline A's measured chacha20 row, whole run against whole run. UNCALIBRATED. Core only: MEM \
         and IMEM apart on both sides (Baseline A's figure is the PicoRV32 netlist alone, no memory). Then, each \
         added to the core alone: the MEM accesses at the `memory` class ([SIM on I] at 10 MHz, #996; [I] at 1 MHz) (an upper bound); the host's move \
         between the programs as PISA-T at the configuration's mean core energy per instruction (its bank \
         accesses apart, with MEM); the 16 state words per block held in the data banks [I] (the rounds' spill \
         frame left out, which favours Recant); every bank word the run reaches [I] (the state and the rounds' \
         spill frame, which the finish's words reuse). The banks are held as each configuration holds its \
         contexts: as run, every cycle; idle stopped, each thread's bank until its context is released (its stop \
         charge left out); full barrel, N banks of the run's mean size per thread, one cycle per instruction.\n\n\
         | pick | η | configuration | core only | + MEM | move, nJ | + move | state banks held [I], nJ | \
         + state banks [I] | all banks held [I], nJ | + all banks [I] |\n|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for (name, eta, row) in got {
        for (i, cfg) in CONFIGS.iter().enumerate() {
            let c = &row[3 + 8 * i..11 + 8 * i];
            println!(
                "| {name} | {eta} | {cfg} | {} | {} | {} | {} | {} | {} | {} | {} |",
                f(c[0], 1.0, 3),
                f(c[5], 1.0, 3),
                f(c[6], 1.0, 2),
                f(c[7], 1.0, 3),
                f(c[1], 1.0, 2),
                f(c[2], 1.0, 3),
                f(c[3], 1.0, 2),
                f(c[4], 1.0, 3),
            );
        }
    }
}

/// `x` joules as nJ.
#[cfg(feature = "opt-in")]
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// `x` is `want` within one part in 10^4, at both ends.
#[cfg(feature = "opt-in")]
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// By block: the rounds, the finish.
#[cfg(feature = "opt-in")]
const BY_BLOCK: [[u64; 2]; 2] = [[2_378, 316], [2_378, 297]];
/// Each thread's data-bank words.
#[cfg(feature = "opt-in")]
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
#[cfg(feature = "opt-in")]
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
#[cfg(feature = "opt-in")]
const RATIO: f64 = 0.8028;
/// The rounds' layout: variables, in registers, the spill frame's lowest
/// and highest bank word.
#[cfg(feature = "opt-in")]
const LAYOUT: (usize, usize, u32, u32) = (35, 21, 17, 30);
/// The move's bound per run: PISA-T, bank accesses.
#[cfg(feature = "opt-in")]
const MOVE: (u64, u64) = (236, 118);
/// By pick and η: core nJ per run (clocked); MEM nJ; the move's bank
/// accesses [I] nJ; then for each configuration (as run, idle stopped, full
/// barrel): M core only, the state banks nJ, M with them, all banks nJ, M
/// with them, M with MEM, the move's PISA-T nJ, M with them.
#[cfg(feature = "opt-in")]
const PINNED: [[(f64, f64); 27]; 6] = [
    [
        (98.45477102831275, 107.1002044035058),
        (0.12850064002852163, 0.3187158648274523),
        (0.03809817970694862, 0.09449364836592805),
        (0.9821176400720008, 1.0683585863985388),
        (14.280449664374071, 15.355130618158714),
        (0.8589662506855331, 0.9330269578016926),
        (41.50255683708715, 44.62584835902376),
        (0.6932560235032794, 0.7515505018869666),
        (0.9792036611171208, 1.066966009749287),
        (4.327682243002758, 4.707701292461794),
        (0.9407653183847586, 1.0233750669712318),
        (1.8535153595646565, 2.0370873403294865),
        (14.229622022086517, 15.300477921312236),
        (1.4599011093110354, 1.5969878904301982),
        (41.3596040931534, 44.47213764914304),
        (1.0391612136889952, 1.1310871603880197),
        (1.8431637002900307, 2.0320303593341906),
        (2.269670225709939, 2.4944581439036093),
        (1.7754726075829868, 1.9513152417892974),
        (2.4669097586163162, 2.683532109549393),
        (14.213208929264495, 15.282829654622228),
        (1.8160018914930782, 1.9693993992593903),
        (41.307138450674934, 44.415723683745846),
        (1.208271787787734, 1.306587308608049),
        (2.448606762887363, 2.6747632397527723),
        (1.7229219904109305, 1.8742138691403951),
        (2.3630398740429976, 2.5705412838841557),
    ],
    [
        (45.74517393683661, 49.494446831157596),
        (0.12850064002852163, 0.3187158648274523),
        (0.03809817970694862, 0.09449364836592805),
        (2.125187909642103, 2.2993682381716574),
        (6.6438882257143375, 7.097423307128043),
        (1.8586591986264835, 2.0077664240989024),
        (19.308800155982297, 20.626886486340876),
        (1.5000427833244232, 1.6168881527502412),
        (2.11159047743977, 2.2929272828090945),
        (2.0107768763444667, 2.175580080490444),
        (2.035706313446646, 2.202552733406535),
        (4.002654504283732, 4.379077516853416),
        (6.620240988962574, 7.072161827167925),
        (3.153881042796803, 3.43291511649803),
        (19.242292302617958, 20.555838573953043),
        (2.245879955104888, 2.4313377720489444),
        (3.9546910408761264, 4.355775175072112),
        (1.0558197395963684, 1.155112558070723),
        (3.8341216830507325, 4.194695305617483),
        (5.338104702818663, 5.775615582041901),
        (6.612604902094817, 7.064004474264137),
        (3.929422638341001, 4.23714195183274),
        (19.21788299671306, 20.529763003330146),
        (2.614310228300048, 2.810194427610221),
        (5.2531366517131906, 5.735149190553488),
        (0.8005235836492246, 0.8661344692387061),
        (5.113342399542089, 5.532431768061189),
    ],
    [
        (34.70125835576533, 37.42466905409405),
        (0.12850064002852163, 0.3187158648274523),
        (0.03809817970694862, 0.09449364836592805),
        (2.8105792959174702, 3.0311580900501944),
        (5.0438467814237145, 5.367237013388268),
        (2.4580583027576415, 2.646489413902181),
        (14.658679708512668, 15.598532570159653),
        (1.983754220376738, 2.130979173090228),
        (2.7868459658812608, 3.0199749591348723),
        (1.5253300376160588, 1.6450403979821564),
        (2.692239115036735, 2.9035303809954494),
        (5.287113953133017, 5.768657525642322),
        (5.02589448678421, 5.348133693156721),
        (4.166942252588284, 4.52218516480701),
        (14.608188879839066, 15.544804482008429),
        (2.968024187261528, 3.20275209908617),
        (5.2037487408489085, 5.728288236809355),
        (0.8014891615535229, 0.8744877686581163),
        (5.064498628790575, 5.525766682457381),
        (7.059689399281618, 7.613745204398756),
        (5.020097391640205, 5.341964912665285),
        (5.196541870326553, 5.584477938008842),
        (14.589658044454344, 15.525085527433482),
        (3.4572504643368, 3.703070812116052),
        (6.91183680796851, 7.543579115725286),
        (0.6072591555658179, 0.6549178330688268),
        (6.7624393193118655, 7.293166458950387),
    ],
    [
        (58.44193638087348, 62.7087270098483),
        (6.873857999999999, 20.120929799999995),
        (2.037978, 5.965501799999999),
        (1.6773582404803222, 1.799820582851603),
        (8.48254202193374, 9.017645476329132),
        (1.4664759467693766, 1.5716969711278006),
        (24.652387751244934, 26.207532165581544),
        (1.1829669958614912, 1.2658505992871167),
        (1.2698953979909973, 1.610406808905037),
        (2.568876324433999, 2.756427560872453),
        (1.606732630354835, 1.7240386635736407),
        (3.160332964138395, 3.4179274185308164),
        (8.45235056286116, 8.985549452091865),
        (2.488499994539607, 2.6814542653915403),
        (24.567474272603302, 26.117262097414226),
        (1.7707868474980468, 1.9006370022936885),
        (1.9696158322367507, 2.7938803068422646),
        (1.3527251803093836, 1.4629839754169696),
        (3.027266313016778, 3.2740146851189924),
        (4.213233978602649, 4.520838215745338),
        (8.44260123753564, 8.975185110931914),
        (3.0990936750185107, 3.3171651849692014),
        (24.53630984658795, 26.084131728645875),
        (2.060450535757982, 2.200384322530967),
        (2.3329696627848655, 3.489815602943902),
        (1.0227122190335265, 1.0973794731072373),
        (4.035834653187801, 4.3304871329771135),
    ],
    [
        (41.04446804851243, 43.694112843409805),
        (6.873857999999999, 20.120929799999995),
        (2.037978, 5.965501799999999),
        (2.4073037110733924, 2.562708325898555),
        (5.963254354724905, 6.293424571266742),
        (2.1042244815428184, 2.2376110694687927),
        (17.330707968419254, 18.290265160243973),
        (1.6969598371028212, 1.8018789351400186),
        (1.6482790834719045, 2.1950892001843076),
        (1.804152441692854, 1.9206203447652666),
        (2.305943554817671, 2.454804817439668),
        (4.5298664338398655, 4.857160027490809),
        (5.942029661782091, 6.271024721094653),
        (3.566638285602493, 3.8113699404592833),
        (17.27101351951759, 18.22726558163497),
        (2.5377828280321433, 2.7021318262001826),
        (2.426902147653557, 3.686883341182411),
        (0.9518970874642926, 1.0206739097155308),
        (4.339135215572924, 4.652648026333302),
        (6.0467308339608445, 6.437080365630082),
        (5.935175854685974, 6.26379143614325),
        (4.445850231079572, 4.721970396555726),
        (17.249104827681112, 18.204143861291318),
        (2.954676828413768, 3.131476386397589),
        (2.8037161519110723, 4.531035432272142),
        (0.7182629734130902, 0.7646307749551174),
        (5.792131640951967, 6.16604540286671),
    ],
    [
        (34.037154414644725, 36.035448804149794),
        (6.873857999999999, 20.120929799999995),
        (2.037978, 5.965501799999999),
        (2.9189313159848047, 3.09029946271723),
        (4.948541266543559, 5.196168928949938),
        (2.551076231858836, 2.6980408624785626),
        (14.38169805589222, 15.10136594976076),
        (2.056932965148289, 2.172397622682311),
        (1.873073061592101, 2.5710681254699876),
        (1.4961386555887795, 1.5839757716109801),
        (2.7960289447854443, 2.960181590602821),
        (5.487715015434514, 5.849202628327386),
        (4.930928187736346, 5.177674482220768),
        (4.320593892843743, 4.590480926305861),
        (14.33216127174693, 15.049350318334966),
        (3.0740829325453287, 3.254994550205233),
        (2.677260961522503, 4.231664195553544),
        (0.7904524389572406, 0.8425212443635609),
        (5.256653330574113, 5.602920412397812),
        (7.331850945682823, 7.76229811030072),
        (4.925240631038183, 5.17170231713114),
        (5.389124829846542, 5.693062612100849),
        (14.31398058395472, 15.030259859162376),
        (3.5805747130594163, 3.7748429246303674),
        (3.051738501044079, 5.149913976501041),
        (0.5956375828159689, 0.6306069937549571),
        (7.023141432180389, 7.435464505656479),
    ],
];
