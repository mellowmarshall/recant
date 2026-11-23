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
const BY_BLOCK: [[u64; 2]; 2] = [[2_602, 316], [2_602, 297]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.8698;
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
        (106.63134996585613, 115.9947786977314),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.9071097956416713, 0.9867642117791058),
        (15.466427984417, 16.63036021124323),
        (0.793363919280916, 0.861768344734767),
        (44.949306329711916, 48.33198436392564),
        (0.6403095761128114, 0.6941518962342457),
        (0.7729896312326724, 0.9270429794821339),
        (4.3261128746677056, 4.705994115981539),
        (0.8717425543115153, 0.9482913299056762),
        (1.7118365870563699, 1.8813871017518466),
        (15.415600342129448, 16.57570751439675),
        (1.3482508854175732, 1.474858825407658),
        (44.80635358577817, 48.178273654044915),
        (0.9596475495964351, 1.0445416840105093),
        (1.2895838730568943, 1.6755806438307623),
        (2.268992573013812, 2.493727142600411),
        (1.6450939082945486, 1.8080338296531457),
        (2.27767675350563, 2.4776823237486023),
        (15.399187249307428, 16.558059247706744),
        (1.6766990677827063, 1.8183296792246912),
        (44.7538879432997, 48.121859688647724),
        (1.115587042999266, 1.2063609253835303),
        (1.5864960151347491, 2.132704068721863),
        (1.7229219904109303, 1.8742138691403951),
        (2.1888725714756734, 2.381080138319118),
    ],
    [
        (49.54426891008717, 53.60491549873111),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9628796915553517, 2.1237572440710153),
        (7.195657083255496, 7.686857839530787),
        (1.7167067335334474, 1.8544261057433447),
        (20.912378398211285, 22.339930596136348),
        (1.3854791392764576, 1.4934006090239706),
        (1.4270799155979044, 1.8651534238599585),
        (2.0100476986041897, 2.1747911393674646),
        (1.8863491104869452, 2.0409542191906653),
        (3.69709465512867, 4.044841474773811),
        (7.172009846503732, 7.661596359570669),
        (2.9129238466019167, 3.170672370346083),
        (20.845870544846946, 22.26888268374852),
        (2.074155974013505, 2.245447757820191),
        (2.1656332996425056, 3.1998587741726023),
        (1.0553821175594122, 1.1546508161258728),
        (3.552948886318102, 3.8871374291688845),
        (4.9286265729512575, 5.332576638628374),
        (7.164373759635975, 7.653439006666881),
        (3.628002429674633, 3.9121170489860306),
        (20.821461238942053, 22.24280711312562),
        (2.4137703508015265, 2.59462856241203),
        (2.536961552584279, 3.955509678624698),
        (0.8005235836492244, 0.8661344692387061),
        (4.736464691038735, 5.124665175433876),
    ],
    [
        (37.583166212687864, 40.532753685607126),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.5959252809749964, 2.7996576819671555),
        (5.462733656345453, 5.812981152124354),
        (2.2703275796230806, 2.444367531405563),
        (15.87606968875397, 16.893976473361402),
        (1.832247800087699, 1.9682286554560007),
        (1.7346200274682597, 2.367021669000602),
        (1.5247768998099254, 1.6444438490292732),
        (2.4947129290321417, 2.6905020214774398),
        (4.883810898184764, 5.328727500249984),
        (5.444781361705949, 5.793877831892807),
        (3.848780660875877, 4.176957596608239),
        (15.825578860080368, 16.84024838521018),
        (2.741182143075966, 2.9579959062283163),
        (2.5250346843987708, 3.953391438571422),
        (0.8011018316546789, 0.8740824429597769),
        (4.693396331528295, 5.120966110846549),
        (6.518151049324531, 7.029706051712613),
        (5.438984266561943, 5.787709051401371),
        (4.797922816317475, 5.156100881048121),
        (15.807048024695645, 16.820529430635233),
        (3.192049885960669, 3.419013717823541),
        (2.9011258251570196, 4.818376748875586),
        (0.6072591555658179, 0.6549178330688268),
        (6.264015307107351, 6.755625326749095),
    ],
    [
        (63.2954858949309, 67.91662959408606),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.5492523794078588, 1.6623618337437662),
        (9.18700940029395, 9.766552708532057),
        (1.3544759223445695, 1.4516608399232624),
        (26.69974606960429, 28.384043809171292),
        (1.0926195662141753, 1.1691730517619479),
        (1.1951020090901419, 1.4996121981420878),
        (2.567944760392589, 2.75542798421941),
        (1.488848685117382, 1.5975481227304622),
        (2.9188329506838744, 3.156763989111057),
        (9.15681794122137, 9.734456684294788),
        (2.298227397326335, 2.4764394827130385),
        (26.61483259096266, 28.29377374100397),
        (1.6353128596917483, 1.7552336717683843),
        (1.8730846043091758, 2.6173528718199983),
        (1.3522877781056504, 1.4625206145623169),
        (2.805030773852321, 3.0336851354136822),
        (3.8900430210815173, 4.1740513913806865),
        (9.14706861589585, 9.724092343134839),
        (2.8613667751207976, 3.0627103415328727),
        (26.583668164947312, 28.260643372235624),
        (1.9023964174824506, 2.031596090088883),
        (2.2304371855178218, 3.28018658061882),
        (1.0227122190335265, 1.0973794731072373),
        (3.7383744017233087, 4.011309589238634),
    ],
    [
        (44.45317368504912, 47.322869063535784),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.2234492980282203, 2.366985105393915),
        (6.458497190057241, 6.81608774194884),
        (1.9435173156003729, 2.06671669170159),
        (18.770007458603857, 19.809255000038814),
        (1.5673569318372218, 1.6642629822900508),
        (1.5599950246934893, 2.0501731464095516),
        (1.8034981931702927, 1.9199238609239202),
        (2.1367593865240635, 2.2746988861847686),
        (4.183921658069035, 4.48626206593232),
        (6.437272497114428, 6.79368789177675),
        (3.29406024434819, 3.520111773950816),
        (18.710313009702194, 19.74625542142981),
        (2.343695539541945, 2.495485689253632),
        (2.324034331210553, 3.4699567409510164),
        (0.9515390091130981, 1.0202995442340772),
        (4.020795024779047, 4.3113475033088235),
        (5.582895039883132, 5.943301435341847),
        (6.4304186900183105, 6.7864546068253455),
        (4.104815624296424, 4.359755019579339),
        (18.688404317865714, 19.72313370108616),
        (2.7280279315829175, 2.891265456524118),
        (2.6998235987975576, 4.2818856739624795),
        (0.7182629734130901, 0.7646307749551174),
        (5.365223929786913, 5.71157846512201),
    ],
    [
        (36.8639090449578, 39.02815996095298),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.69600206889771, 2.8542822160199495),
        (5.359513105378558, 5.627706019297257),
        (2.3562413960695605, 2.4919818110754863),
        (15.576084962506435, 16.355520618582652),
        (1.8998376218224649, 2.0064838295943197),
        (1.7787402649294244, 2.4059508152730524),
        (1.4955961035946435, 1.5834013668187903),
        (2.5908878299649727, 2.7429968033352132),
        (5.068797112511858, 5.402748021624098),
        (5.341900026571344, 5.609211572568086),
        (3.990505267899032, 4.239805804479707),
        (15.526548178361146, 16.30350498715686),
        (2.839035557328168, 3.0061291778534036),
        (2.573595190156254, 3.99398811691978),
        (0.7901263104910967, 0.8421827242407574),
        (4.87117013108896, 5.192100651212189),
        (6.769435485356706, 7.166863683546051),
        (5.336212469873181, 5.603239407478458),
        (4.975733021367711, 5.256356185119346),
        (15.508367490568933, 16.284414527984268),
        (3.305914113656052, 3.4852802975607506),
        (2.949862632242231, 4.882422419005976),
        (0.5956375828159689, 0.630606993754957),
        (6.505502431574419, 6.887435329123969),
    ],
];
