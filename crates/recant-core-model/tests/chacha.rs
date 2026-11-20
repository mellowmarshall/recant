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
        (114.83694031752424, 123.56617896510798),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (0.8515275043805597, 0.9162556901034338),
        (16.656439933226924, 17.715889047891206),
        (0.744751272966353, 0.8001923731776523),
        (48.92829230385409, 52.040424078180415),
        (0.5991802026605029, 0.6425051173301622),
        (0.6988135466592168, 0.8481819812532344),
        (4.290895499060335, 4.61706450634644),
        (0.8208561208972047, 0.8832528458084491),
        (1.6068563903949422, 1.7468829393268808),
        (16.605143313388936, 17.66132965649516),
        (1.2655270656823359, 1.3693719750238402),
        (48.78081452181987, 51.88356582791678),
        (0.8965158919745629, 0.965198773276709),
        (1.137695469683801, 1.5150549474124348),
        (2.2506129793494782, 2.4467385138798403),
        (1.5489786256733733, 1.6839615230989913),
        (2.1375274091279435, 2.3000098543971843),
        (16.588578779899585, 17.643711519690186),
        (1.5735287939556608, 1.6879435230971518),
        (48.728950165955034, 51.828402589089926),
        (1.0412306108316498, 1.1137151633319649),
        (1.3803252296743402, 1.914335001287942),
        (1.7093654660378304, 1.8393015218725173),
        (2.0605352714291882, 2.2171652206104824),
    ],
    [
        (52.41625187796978, 56.144814382503526),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (1.8740822488637499, 2.007392673649436),
        (7.612936499026312, 8.051127768878267),
        (1.6390444080075735, 1.7528139700839533),
        (22.36300096588979, 23.650187821079907),
        (1.3186289503639463, 1.4070747700528818),
        (1.2654524470697028, 1.707205682094684),
        (1.9585392874358167, 2.0978574547819),
        (1.8065792086935293, 1.935087891738759),
        (3.5297159307919914, 3.8233063400418437),
        (7.5894910382311584, 8.026332816170314),
        (2.7809422211789414, 2.996852174339612),
        (22.29559526610372, 23.578902332044542),
        (1.9708302642820408, 2.112161017533971),
        (1.852038418310768, 2.8641183326712856),
        (1.0283134718967397, 1.1138452764302451),
        (3.402578204360732, 3.6855937067722104),
        (4.704372029439589, 5.039011469077163),
        (7.5819201081827226, 8.018326112691705),
        (3.462920856456044, 3.696729114246605),
        (22.27189031778675, 23.55383295603188),
        (2.291363266942241, 2.4383026244220627),
        (2.1312650060853295, 3.4959474890320203),
        (0.7802239468554464, 0.8357241714834349),
        (4.534924069366621, 4.8575100468095185),
    ],
    [
        (39.30595054427042, 41.984214297756054),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.5061800431412085, 2.676948363874075),
        (5.713517282438746, 6.021224929712564),
        (2.191834960647404, 2.3372111017619597),
        (16.783457017163816, 17.687348231030658),
        (1.763319000558094, 1.8759335242532822),
        (1.5252032598742777, 2.1684751022363926),
        (1.4686713683798898, 1.5687450019454667),
        (2.4159093134394913, 2.580526687050789),
        (4.714686035740157, 5.095382142779249),
        (5.695921438119674, 6.002681442183615),
        (3.7153718322716016, 3.99377638229541),
        (16.732868964746483, 17.634035704384928),
        (2.633691077816597, 2.814652934406503),
        (2.133379363972584, 3.5229875161360806),
        (0.7715922587326882, 0.833895913078766),
        (4.544866572878534, 4.911850291028777),
        (6.291081035979849, 6.719748300747518),
        (5.690239446724973, 5.9966934410023915),
        (4.630762722585476, 4.928668732014919),
        (16.715078374754608, 17.615286982944525),
        (3.0640159429222416, 3.250198940832385),
        (2.406206793094169, 4.229958084246275),
        (0.585075101133757, 0.6249414677967023),
        (6.064481004874846, 6.477707995550587),
    ],
    [
        (67.59825673470239, 71.86311342198448),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (1.4641725774131424, 1.5565490159450228),
        (9.811515282011634, 10.334390188920349),
        (1.280087537671167, 1.359259913299852),
        (28.821326140909175, 30.35727117995353),
        (1.029344591196198, 1.0912720928874133),
        (1.0642642287399087, 1.3697866312637161),
        (2.52581664719777, 2.6851735084394264),
        (1.4114341768604568, 1.5004832852045717),
        (2.7583806153513444, 2.9557521654037884),
        (9.781298886943203, 10.302563502851557),
        (2.1718071071340956, 2.3186587867355795),
        (28.734454005087436, 30.26576945750575),
        (1.5380491203369517, 1.6355566393595935),
        (1.6150699331634002, 2.347874061208411),
        (1.3301377100120133, 1.425313604211386),
        (2.6590258097681256, 2.849288184286931),
        (3.675405667830768, 3.9072915062842855),
        (9.771541509369023, 10.292286135475178),
        (2.7034652765792218, 2.8669767336173173),
        (28.7039031837715, 30.233590522958334),
        (1.7875793438425105, 1.891322026898693),
        (1.8913763821380791, 2.910990981095576),
        (1.0062104171981876, 1.0696934629732067),
        (3.543020306095519, 3.766553790175303),
    ],
    [
        (47.11258162320899, 49.734992089509014),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.115613084056263, 2.2333736843698175),
        (6.845031442128233, 7.16409758155909),
        (1.8492387243499608, 1.9500491964422002),
        (20.107279861251683, 21.044536645829826),
        (1.4865880273580532, 1.5653111695912063),
        (1.3711535751072816, 1.867947441346004),
        (1.7603670376203067, 1.8583537066783848),
        (2.039410283947421, 2.152929235561589),
        (3.9807776161213337, 4.232883460029468),
        (6.823950888476099, 7.142034404097596),
        (3.13396748773187, 3.3211590522519816),
        (20.0466732695018, 20.98110501062803),
        (2.219216649164931, 2.3431984991146897),
        (1.9691090684499815, 3.087949981230684),
        (0.9288130546891729, 0.9876355314929534),
        (3.8373929853279556, 4.080418165397138),
        (5.310669274939752, 5.606275123947169),
        (6.817143626359265, 7.134909836375655),
        (3.904577910107995, 4.112501914192176),
        (20.02535940243034, 20.95879764435349),
        (2.580708901041841, 2.712302067382417),
        (2.247509860999626, 3.7598873209956154),
        (0.7012780018339847, 0.7403129837524759),
        (5.119382941794895, 5.404341289332087),
    ],
    [
        (38.77703106060129, 40.73113582319136),
        (9.216626399999999, 27.003312000000005),
        (2.0021136, 5.865888000000001),
        (2.583281754202646, 2.71346199340431),
        (5.63797939693429, 5.87411645166726),
        (2.2576854509756905, 2.369018917615679),
        (16.56156447849448, 17.255217076772574),
        (1.814564888768258, 1.9013854431065909),
        (1.553419321800009, 2.1923730252560287),
        (1.4489082309646477, 1.5219235804445796),
        (2.4902338785660967, 2.615725122969626),
        (4.856497627048682, 5.1358303570878165),
        (5.620616185651547, 5.856026012190805),
        (3.823144808097902, 4.030174136122233),
        (16.51164524605659, 17.203207063277766),
        (2.7070397654655234, 2.843854336426055),
        (2.1619453069679606, 3.5422763273991262),
        (0.7655154363164298, 0.8095458329385559),
        (4.681570216790137, 4.950841590926603),
        (6.484623839749144, 6.811405802737892),
        (5.615009315341495, 5.850184307776532),
        (4.766205778770101, 4.995577933954149),
        (16.49408986381564, 17.184916404093563),
        (3.1492629241802037, 3.294125598238446),
        (2.4339923507691954, 4.266094476243689),
        (0.5772020535133774, 0.6062892025523159),
        (6.251052541686452, 6.566064062909419),
    ],
];
