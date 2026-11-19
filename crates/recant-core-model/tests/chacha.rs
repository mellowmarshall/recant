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
    // everywhere except all-banks at stage2-10MHz η=0.9464; as run wins at
    // every pick and η above stage2-10MHz η=0.9464.
    let wins = |i: usize| PINNED.map(|r| r[i].0 > 1.0);
    let all = [true; 6];
    let above_lo = [false, true, true, true, true, true];
    for (i, (core, all_banks)) in [(above_lo, above_lo), (all, above_lo), (all, all)]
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
const BY_BLOCK: [[u64; 2]; 2] = [[2_796, 318], [2_796, 299]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 46];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [348, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.9284;
/// The rounds' layout: variables, in registers, the spill frame's lowest
/// and highest bank word.
const LAYOUT: (usize, usize, u32, u32) = (50, 21, 17, 45);
/// The move's bound per run: PISA-T, bank accesses.
const MOVE: (u64, u64) = (232, 116);
/// By pick and η: core nJ per run (clocked); MEM [I] nJ; the move's bank
/// accesses [I] nJ; then for each configuration (as run, idle stopped, full
/// barrel): M core only, the state banks nJ, M with them, all banks nJ, M
/// with them, M with MEM, the move's PISA-T nJ, M with them.
const PINNED: [[(f64, f64); 27]; 6] = [
    [
        (114.67898434025568, 121.72421502627702),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (0.8644130502487596, 0.9175177178741782),
        (16.63355528618776, 17.451846012518633),
        (0.7560208215022675, 0.8012943798005033),
        (48.86106865317655, 51.26479766177349),
        (0.608246722523021, 0.6433897878474188),
        (0.7074682279993121, 0.8492633384776749),
        (4.284993455780208, 4.548239311659891),
        (0.8332775390458854, 0.8844694162833058),
        (1.6311325875542613, 1.7492869998493692),
        (16.582329143897436, 17.398099790999265),
        (1.2846523929759033, 1.3712563900884016),
        (48.71379349409187, 51.1102772749053),
        (0.9100690370508457, 0.9665269123722768),
        (1.1498116875761621, 1.5168629341814421),
        (2.2475199421202987, 2.4103236282884075),
        (1.5723804123776444, 1.6862789911604927),
        (2.1698730554319803, 2.303177830695272),
        (16.56578736878285, 17.380744240300302),
        (1.5973388356783904, 1.6902677524050813),
        (48.66200039579962, 51.05593620588214),
        (1.0569854784908057, 1.1152482690448235),
        (1.393741552140123, 1.9165291098660693),
        (1.7070142670947845, 1.8118836061912145),
        (2.0917158517586034, 2.2202190887730073),
    ],
    [
        (51.72871444729901, 54.720703687219554),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (1.9228553894597478, 2.034073359916912),
        (7.513326141132974, 7.846983429913642),
        (1.6816987305766518, 1.7761035736595814),
        (22.07039553957811, 23.050513825371326),
        (1.3529426870932717, 1.425762451860329),
        (1.2875040355665597, 1.7264650346879336),
        (1.9328493721651423, 2.0446453946585494),
        (1.8535955772637127, 1.9608075596528656),
        (3.621248366500423, 3.8740267220611595),
        (7.490187449051978, 7.822817177851802),
        (2.8531068589670583, 3.0366033648123456),
        (22.00387179984525, 22.981035850693534),
        (2.022010588014102, 2.140173339088704),
        (1.8769313084201973, 2.892487280055466),
        (1.014850360805327, 1.0856911812576682),
        (3.490813710231505, 3.7344871785868254),
        (4.826803688213823, 5.105986050517795),
        (7.482715579734158, 7.8150134922901655),
        (3.553035027261219, 3.7458302523385125),
        (21.980477015469088, 22.956602133602363),
        (2.350985090849589, 2.4706686070415973),
        (2.156040758899684, 3.528053406781676),
        (0.7699898467710362, 0.814526065407092),
        (4.6529458314112135, 4.922072253945815),
    ],
    [
        (38.78566830108353, 40.94428079507682),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.5698338805025918, 2.712857728354794),
        (5.638138840280575, 5.872151870873352),
        (2.2475014435802376, 2.368549810806896),
        (16.56203284332419, 17.24944612069047),
        (1.808098665897461, 1.9010726339919781),
        (1.5485463968875697, 2.191978543009631),
        (1.449230962449892, 1.5298877668638784),
        (2.4772703872132573, 2.6151426230950032),
        (4.8338611908175295, 5.163560971239192),
        (5.620775137962246, 5.854067481690629),
        (3.80937273126938, 4.047205550505133),
        (16.512112199158995, 17.197453501790143),
        (2.7003907416348816, 2.852300413746094),
        (2.1574477601761375, 3.555446032073713),
        (0.7614042786657983, 0.81333684635415),
        (4.659749128052483, 4.977573369107924),
        (6.450866622888292, 6.809888960241232),
        (5.61516810908862, 5.848227731017041),
        (4.748363264362679, 4.994724332963766),
        (16.49455632044782, 17.179168959862558),
        (3.1418187755643325, 3.293722692837974),
        (2.429220904898047, 4.265499411722644),
        (0.5773306201624137, 0.6094618981430656),
        (6.218511234515355, 6.56460185594439),
    ],
    [
        (67.28976151814442, 70.70787125103756),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (1.4880945803958994, 1.563685137621239),
        (9.76684279405994, 10.168878817248235),
        (1.3009919403433094, 1.3654897064200775),
        (28.690100707551075, 29.871081525666693),
        (1.046143324176375, 1.0962716299027024),
        (1.076847055773247, 1.3753099951938237),
        (2.5142896879061856, 2.6420077516895977),
        (1.4344945271973513, 1.5073623691181919),
        (2.8033219353520646, 2.969243134573364),
        (9.736763976267378, 10.137561854382335),
        (2.2071840269725387, 2.3292466532000704),
        (28.603624106397458, 29.78104525742723),
        (1.5630968643912322, 1.6430288270374023),
        (1.6303736576582903, 2.3563785700047046),
        (1.3240941339140797, 1.402463758112565),
        (2.702348377053403, 2.862293218842729),
        (3.7354553277581712, 3.925204792231378),
        (9.72705102468853, 10.127449085123555),
        (2.747590832567609, 2.880112457112623),
        (28.573212385022558, 29.749381687550443),
        (1.816728339525215, 1.899982513642538),
        (1.9071534144838729, 2.920922094899293),
        (1.0016184185942196, 1.0524975061106578),
        (3.6009070222093595, 3.783821852967649),
    ],
    [
        (46.6171675003722, 48.70308573472193),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.160438058752927, 2.257108392507115),
        (6.7732916541326285, 7.016256513674606),
        (1.8883927152429367, 1.9707640965496747),
        (19.896544234014595, 20.610253508919154),
        (1.5180339188412866, 1.5819294586984014),
        (1.389842908239999, 1.88452176808459),
        (1.7418558318708888, 1.8197964069021562),
        (2.082620696599429, 2.1758090372731993),
        (4.064779853948464, 4.277581026336739),
        (6.752432036565686, 6.994648640412937),
        (3.200079865943439, 3.3562520382022973),
        (19.836572833509635, 20.548130873291857),
        (2.266016287995005, 2.367975182746034),
        (1.9894461140505346, 3.111669894461839),
        (0.919107643419715, 0.9672251777262162),
        (3.9183695254100313, 4.123505758814596),
        (5.4231901407188134, 5.665854631279738),
        (6.7456961183930275, 6.9876710980055226),
        (3.9871865045234487, 4.15616751997951),
        (19.81548234777952, 20.526283850391223),
        (2.635233650377307, 2.7410764737399824),
        (2.267419457224438, 3.786591569877978),
        (0.6939036866473982, 0.7249528994261188),
        (5.227850890191447, 5.461774787395729),
    ],
    [
        (38.54636024685835, 40.11217632081786),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.6231436349513597, 2.729700011263081),
        (5.604576483065112, 5.7854382170739385),
        (2.292493870528572, 2.3831883940230596),
        (16.46344341900377, 16.994724762654695),
        (1.8425093640819532, 1.9127499643358525),
        (1.5677454285520398, 2.2029610664416217),
        (1.4402891894461487, 1.4987960873618524),
        (2.528659964200123, 2.631378259576536),
        (4.9310689963231935, 5.16632799688235),
        (5.587316142298583, 5.767620878794742),
        (3.8818270028491346, 4.05412500610058),
        (16.413819939299998, 16.943499915102006),
        (2.7485737648682904, 2.8607693129591762),
        (2.176598452960101, 3.5567577192512325),
        (0.7609964793225994, 0.7973032662055175),
        (4.753455581147447, 4.980240728558067),
        (6.584686212651295, 6.852166915050149),
        (5.581742490592725, 5.761867363308752),
        (4.839621783815031, 5.02544031655659),
        (16.39636856611613, 16.925485379719458),
        (3.1976916430477025, 3.3137970991563974),
        (2.447955185486929, 4.2820482475987935),
        (0.5737684830791182, 0.597075895446538),
        (6.347510742796444, 6.605356990458994),
    ],
];
