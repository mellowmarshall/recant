//! ChaCha20 as the second Baseline A workload (#401): Baseline A's
//! `chacha20` (RFC 8439 §2.4.2's 114 bytes in two blocks from counter 1)
//! on the core, each block the lifted rounds (#360, #361) and then the
//! finish written in Recant (`support::chacha`), equal to
//! `chacha20::block_words` and `encrypt` forward and back to the start
//! backward; and its energy against Baseline A's measured `chacha20` row
//! at every pick and η, core only and with the data banks' words held,
//! priced and kept apart as #392 kept crc32's input.

use crate::support;

use recant_core_model::energy::{Baseline, Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::report::{Workload, assumptions, markdown};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp;
use recant_mir::ir::Dir;
use recant_workloads::chacha20::{block_words, initial_state, rounds as golden_rounds};
use support::chacha::RETIRED;
use support::chacha::{
    Block, baseline_a, blocks, emitted, emu, finish, finish_end, finish_start, move_bound, rounds,
    rounds_end, rounds_layout, rounds_start,
};
use support::configs::{CONFIGS, banks_held, f, m_plus, rows};
use support::restated;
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
#[test]
#[ignore = "tier2"]
fn tier2_chacha20_on_core_against_baseline_a() {
    let _budget = recant_meter::budget!();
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
type Figures = Vec<(String, f64, Vec<(f64, f64)>)>;

/// The rows of [`PINNED`] for `w` against `tb`, printing the table of what
/// is apart from the core: the banks held for `state` and `all` words per
/// thread, and the move's `(PISA-T, accesses)`.
fn figures(
    w: &Workload,
    tb: &Baseline,
    prices: &[Prices],
    (state, all): (&[usize], &[usize]),
    (move_pisa, move_acc): (u64, u64),
) -> Figures {
    let ev = w.events;
    println!(
        "\nApart from the core, nJ per run, clocked. MEM accesses and the move's bank accesses at the [I] `memory` \
         class (an upper bound; Baseline A prices no memory either: its figure is the netlist alone); the data \
         banks [I] held every cycle (`Ledger::hold_mem` for every word): the 16 state words per block, and every \
         bank word the run reaches ({} words: the state and the rounds' spill frame).\n\n\
         | pick | η | core: as run | idle stopped | full barrel | MEM [I], {} accesses | move [I], {move_acc} \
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
fn print_m(got: &Figures) {
    println!(
        "\nM against Baseline A's measured chacha20 row, whole run against whole run. UNCALIBRATED. Core only: MEM \
         and IMEM apart on both sides (Baseline A's figure is the PicoRV32 netlist alone, no memory). Then, each \
         added to the core alone: the MEM accesses at the [I] `memory` class (an upper bound); the host's move \
         between the programs as PISA-T at the configuration's mean core energy per instruction (its bank \
         accesses apart, with MEM); the 16 state words per block held in the data banks [I] (the rounds' spill \
         frame left out, which favours Recant); every bank word the run reaches [I] (the state and the rounds' \
         spill frame, which the finish's words reuse). The banks are held as each configuration holds its \
         contexts: as run, every cycle; idle stopped, each thread's bank until its context is released (its stop \
         charge left out); full barrel, N banks of the run's mean size per thread, one cycle per instruction.\n\n\
         | pick | η | configuration | core only | + MEM [I] | move, nJ | + move | state banks held [I], nJ | \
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
fn nj(x: (f64, f64)) -> (f64, f64) {
    (x.0 * 1e9, x.1 * 1e9)
}

/// `x` is `want` within one part in 10^4, at both ends.
fn near(x: (f64, f64), want: (f64, f64)) -> bool {
    let close = |a: f64, b: f64| ((a - b) / b).abs() < 1e-4;
    close(x.0, want.0) && close(x.1, want.1)
}

/// By block: the rounds, the finish.
const BY_BLOCK: [[u64; 2]; 2] = [[2_450, 316], [2_450, 297]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.8243;
/// The rounds' layout: variables, in registers, the spill frame's lowest
/// and highest bank word.
const LAYOUT: (usize, usize, u32, u32) = (35, 21, 17, 30);
/// The move's bound per run: PISA-T, bank accesses.
const MOVE: (u64, u64) = (236, 118);
/// By pick and η: core nJ per run (clocked); MEM [I] nJ; the move's bank
/// accesses [I] nJ; then for each configuration (as run, idle stopped, full
/// barrel): M core only, the state banks nJ, M with them, all banks nJ, M
/// with them, M with MEM, the move's PISA-T nJ, M with them.
const PINNED: [[(f64, f64); 27]; 6] = [
    [
        (101.08295711538027, 109.95917471236403),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.956900597655803, 1.0409272047700142),
        (14.66165698153073, 15.76502584450731),
        (0.8369112671542004, 0.9090703772350142),
        (42.610440602573675, 45.81710636059937),
        (0.6754558478046889, 0.7322535458903215),
        (0.8088542638773611, 0.9746899466306584),
        (4.327149987163023, 4.707122298588411),
        (0.9176192372371617, 0.9981965002430142),
        (1.8058815170407685, 1.9847395618208907),
        (14.610829339243173, 15.710373147660832),
        (1.4223619114423856, 1.5559255950628186),
        (42.467487858639934, 45.66339565071865),
        (1.0124261385472726, 1.1019878068805684),
        (1.3422418536729774, 1.7570685521547407),
        (2.2694403978251962, 2.494210222683465),
        (1.7317489656367642, 1.903264777234053),
        (2.4032732949650373, 2.614307650507096),
        (14.59441624642115, 15.692724880970824),
        (1.7691562628862691, 1.9185967248412894),
        (42.415022216161475, 45.60698168532145),
        (1.1771031795985365, 1.272882550871757),
        (1.646428787418091, 2.2331609084813655),
        (1.7229219904109303, 1.8742138691403951),
        (2.304617442188598, 2.506988707122216),
    ],
    [
        (46.96631160681, 50.81566890287765),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.0706211739749723, 2.2403292147119203),
        (6.821242501352566, 7.286884406828924),
        (1.8109359056759735, 1.9562146251976955),
        (19.824236019555897, 21.17750780734656),
        (1.4615273947906933, 1.5753726199194076),
        (1.4831890298486339, 1.9544676136597234),
        (2.0105295735909956, 2.17531250881174),
        (1.985620896177426, 2.1483623170476287),
        (3.899930654212263, 4.26671451663768),
        (6.797595264600803, 7.2616229268688075),
        (3.0728713387085977, 3.344749922988757),
        (19.757728166191562, 21.106459894958732),
        (2.1881434532007877, 2.368838720399884),
        (2.233684264381, 3.3371411656789265),
        (1.0556713188084854, 1.1549559569458576),
        (3.7398360926547585, 4.091563251039055),
        (5.200402825114723, 5.626627663141892),
        (6.789959177733046, 7.253465573965019),
        (3.8280591571589593, 4.127840535815661),
        (19.733318860286666, 21.080384324335835),
        (2.546871418576543, 2.7377025843553024),
        (2.6070940309567323, 4.1150287983740546),
        (0.8005235836492245, 0.8661344692387061),
        (4.986923077901803, 5.395651123134675),
    ],
    [
        (35.627585881204716, 38.42369625708041),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.7384143184978185, 2.9533294888640964),
        (5.178488991219987, 5.510511915124868),
        (2.394944722517313, 2.5785376400194755),
        (15.049983630733086, 16.014925253331644),
        (1.9328189634609942, 2.0762637398230788),
        (1.7971038572660214, 2.4759449149868615),
        (1.5251424393187578, 1.6448380766680528),
        (2.626000719756214, 2.832093489669118),
        (5.151537243400772, 5.620770341116577),
        (5.1605366965804835, 5.49140859489332),
        (4.059980626170587, 4.406125572107406),
        (14.999492802059484, 15.96119716518042),
        (2.8917581771674126, 3.120463771221186),
        (2.594754964861553, 4.111895007731856),
        (0.801357797490696, 0.8743503012674995),
        (4.940063458491643, 5.390034247795389),
        (6.8775774812118255, 7.41734084941271),
        (5.154739601436478, 5.485239814401883),
        (5.062491750865001, 5.440420610385801),
        (14.980961966674764, 15.941478210605474),
        (3.368067147947254, 3.607546308104397),
        (2.970214111646385, 4.997388363677972),
        (0.6072591555658178, 0.6549178330688268),
        (6.595248678712958, 7.11285442734602),
    ],
    [
        (60.0020058675348, 64.38269569763901),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.6342900659852078, 1.753608041576011),
        (8.708977964978095, 9.258365658108644),
        (1.428822426821088, 1.5313417758138932),
        (25.310467210717587, 26.907125193878247),
        (1.1525929065523794, 1.2333483745511347),
        (1.245078029502066, 1.5734696056371649),
        (2.568560381777292, 2.7560885515405054),
        (1.5672014496045312, 1.6816213486186378),
        (3.079139692449436, 3.330123677466839),
        (8.678786505905514, 9.226269633871377),
        (2.424527189440656, 2.6125251347347955),
        (25.225553732075955, 26.81685512571093),
        (1.725236559538111, 1.851748285167897),
        (1.9378265042891776, 2.7354208345346636),
        (1.3525768340785778, 1.4628268252341314),
        (2.9527391067096436, 3.1934200441597986),
        (4.10454929323983, 4.404218564059759),
        (8.669037180579993, 9.215905292711424),
        (3.019149379807306, 3.2315955118259967),
        (25.194389306060604, 26.78372475694258),
        (2.0072991040260137, 2.143623155459284),
        (2.299336131198883, 3.4206704671574335),
        (1.0227122190335265, 1.0973794731072373),
        (3.9360550101985017, 4.2234226724058885),
    ],
    [
        (42.14012343168494, 44.86049877130745),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.3454933155424076, 2.49690773143027),
        (6.122439551796013, 6.461423447557417),
        (2.0501960069087852, 2.180157735013247),
        (17.793339947407162, 18.778511894463744),
        (1.6533883682229134, 1.7556135432130924),
        (1.6191039426146756, 2.146933140122706),
        (1.8039305514017137, 1.9203841302428002),
        (2.249209366600329, 2.394408127217791),
        (4.4135629169627935, 4.732468379967304),
        (6.101214858853198, 6.439023597385327),
        (3.4749958157364813, 3.713447595475293),
        (17.733645498505496, 18.715512315854742),
        (2.4725264601773222, 2.6326531243263775),
        (2.39320131296336, 3.6154396593058995),
        (0.9517756441490112, 1.0205469425726053),
        (4.232383433852127, 4.538197630676596),
        (5.890749219481259, 6.271029285213772),
        (6.094361051757081, 6.431790312433923),
        (4.331164971255632, 4.600162334281338),
        (17.711736806669016, 18.69239059551109),
        (2.8784579136618595, 3.0506967459823677),
        (2.769824345730821, 4.449412556054662),
        (0.71826297341309, 0.7646307749551174),
        (5.6489303264915955, 6.013599660703345),
    ],
    [
        (34.945754117245365, 36.997391675979394),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.8439842711483427, 3.0109523362117128),
        (5.080639357597667, 5.334877279418719),
        (2.4855743052861476, 2.62876544363488),
        (14.765608133018219, 15.504487093310653),
        (2.0041187566328844, 2.1166187212952936),
        (1.8419753979317706, 2.5163173857331826),
        (1.4959546475004364, 1.583780960553444),
        (2.7272369606611258, 2.8873508835510826),
        (5.346882404354657, 5.6991139289567645),
        (5.063026278790453, 5.316382832689548),
        (4.209618363586441, 4.47258493363419),
        (14.716071348872928, 15.452471461884858),
        (2.995056089715058, 3.171322182362571),
        (2.6433983907126226, 4.153665909982934),
        (0.7903418315384899, 0.8424064342783782),
        (5.12738957996299, 5.465161782977673),
        (7.142718341795748, 7.562061680969959),
        (5.057338722092289, 5.31041066759992),
        (5.250106835714851, 5.546204231605157),
        (14.697890661080717, 15.433381002712268),
        (3.488210121374434, 3.6774669854726802),
        (3.018605916583924, 5.06266608445377),
        (0.5956375828159689, 0.630606993754957),
        (6.849505343245774, 7.251634379402919),
    ],
];
