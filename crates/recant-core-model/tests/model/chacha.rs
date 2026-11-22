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
const BY_BLOCK: [[u64; 2]; 2] = [[2_682, 316], [2_682, 297]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.8937;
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
        (110.60539602939534, 119.17141237424055),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.8829298730602593, 0.9513098255354191),
        (16.042671808223876, 17.08579935163056),
        (0.7722160072648979, 0.8308062001775421),
        (46.62401494265065, 49.655604365676304),
        (0.6232414813210531, 0.6692132174857999),
        (0.7553618539169581, 0.8956820909201045),
        (4.3672199201835875, 4.705446431373728),
        (0.8493918962306728, 0.9151744450708514),
        (1.6661686399371842, 1.8137672714810833),
        (15.991355784846913, 17.031146654784077),
        (1.312264317399286, 1.4218302420386786),
        (46.479688626902934, 49.501893655795584),
        (0.934020579034508, 1.0069714595518118),
        (1.2634951159132086, 1.6217339195934728),
        (2.2905801012453573, 2.493492627793839),
        (1.6028794400297037, 1.7448715566783253),
        (2.216704981619918, 2.3883813354499748),
        (15.974784985631436, 17.01349838809407),
        (1.6318150371912332, 1.7527982579544497),
        (46.42671886449136, 49.445479690398386),
        (1.0857235785723158, 1.1628875905066085),
        (1.5566720796529057, 2.0662056799435446),
        (1.7394957658894643, 1.8742138691403956),
        (2.1325037301049816, 2.2976589798784),
    ],
    [
        (50.59332561419967, 54.25899116760881),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9392177726815825, 2.0797209656142597),
        (7.3481287254628285, 7.780691706765414),
        (1.6960112483660297, 1.8159709865614135),
        (21.355499108376346, 22.612635272786985),
        (1.3687755140914677, 1.4624283357749444),
        (1.4145314507452078, 1.8311025782132957),
        (1.9976618445626777, 2.1423995174093493),
        (1.8655568368449733, 2.000723034198685),
        (3.6523785042409136, 3.960990493174674),
        (7.324624115385379, 7.755803448607027),
        (2.8776602447030184, 3.1048709685338394),
        (21.289392392533514, 22.54263704671652),
        (2.049024645422853, 2.1987962978582956),
        (2.1502129416153997, 3.1471537977258124),
        (1.0488738176735242, 1.137499636338517),
        (3.5136433799851825, 3.810532782505235),
        (4.868646795526154, 5.221397492054138),
        (7.317034085047869, 7.747766615243383),
        (3.5838459035456367, 3.8305378750885826),
        (21.26513030967037, 22.51694672555108),
        (2.3843892235921493, 2.5405135219626347),
        (2.520975063262177, 3.894006355569359),
        (0.7956833829768842, 0.8533334609859843),
        (4.683711877814233, 5.023063384839463),
    ],
    [
        (37.988909570882875, 40.62534784207816),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.590008592886858, 2.7697557310422867),
        (5.522002121873539, 5.826327405179341),
        (2.2651497376558485, 2.418243973902224),
        (16.04831866669497, 16.93276402130246),
        (1.8280655253207259, 1.947176112316385),
        (1.7319762094338953, 2.345611922941514),
        (1.4999803678648753, 1.6040793191785925),
        (2.4916274520657895, 2.664546918467688),
        (4.872271653585964, 5.271796373387267),
        (5.504338780420125, 5.807690612199959),
        (3.8396742086733444, 4.132208719976113),
        (15.998640518857245, 16.880348041047945),
        (2.7346900473933706, 2.9262175850427257),
        (2.52194659205667, 3.9219688758747537),
        (0.7880765731615749, 0.8526986005156156),
        (4.687199046110301, 5.071547871195187),
        (6.502537886039851, 6.95381537560993),
        (5.498634993075794, 5.8016724811337),
        (4.786415669807666, 5.100364861611942),
        (15.980407948626524, 16.861110648294815),
        (3.1843851903826965, 3.3820107154548267),
        (2.8980287421633113, 4.782600650691096),
        (0.5974531959701691, 0.6389165727529287),
        (6.255539826953193, 6.689675599552641),
    ],
    [
        (65.14634617344215, 69.33580852409919),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.5175419777996602, 1.6151327922500505),
        (9.455612520930943, 9.970868193485833),
        (1.326748318741102, 1.4104187321818444),
        (27.480373888955555, 28.9778356873182),
        (1.0702481923437905, 1.1359573126320233),
        (1.176143501486132, 1.4610709644444855),
        (2.5722833690701608, 2.737702996768849),
        (1.4598983423963574, 1.5537821824044022),
        (2.858997159296752, 3.0670637464241435),
        (9.425366659208652, 9.938974172874921),
        (2.2510761251132347, 2.406029802018971),
        (27.395307402861615, 28.888133754350015),
        (1.6017354318716077, 1.705300510528527),
        (1.8482613424041798, 2.5553876830326603),
        (1.3545786993141027, 1.4531596181671573),
        (2.750398522632655, 2.9505617274065843),
        (3.809977399843014, 4.05499124652907),
        (9.415599766360831, 9.92867506205265),
        (2.802456131317076, 2.975353273108005),
        (27.364086820986167, 28.85521189909051),
        (1.863218524443947, 1.9736513264117315),
        (2.2038821045881263, 3.206207510460838),
        (1.0245593560530688, 1.0904472085624024),
        (3.6652559019574595, 3.900962929422864),
    ],
    [
        (45.45114981945169, 48.03113838967556),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.190662214714806, 2.3150129406620445),
        (6.603596105095868, 6.918551315129419),
        (1.9148424780058264, 2.0213334659728157),
        (19.191701180434865, 20.107039759594876),
        (1.5442150473922909, 1.6277128618628633),
        (1.5437840215099368, 2.011067537318392),
        (1.7946246206107748, 1.8964946729067147),
        (2.1074501943264763, 2.227077474060364),
        (4.122030360545239, 4.387641534278129),
        (6.582473046782886, 6.896420803125807),
        (3.245259556732688, 3.4426723906518593),
        (19.132292578929604, 20.044797694584716),
        (2.308921842150139, 2.440547016977412),
        (2.3048116994493775, 3.4106622511947626),
        (0.9468820977938394, 1.0078963173369522),
        (3.9654555713791875, 4.220977539092287),
        (5.499929261169547, 5.812127185473422),
        (6.575652059202652, 6.889274491957973),
        (4.043745681942452, 4.263513012175838),
        (19.11048879705771, 20.021953992252858),
        (2.687398326971481, 2.8274293553613994),
        (2.6802713560165623, 4.213376138719567),
        (0.7148121656264561, 0.7553877555620041),
        (5.291015160793559, 5.591354287393311),
    ],
    [
        (37.43724233748311, 39.362341576358304),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.6731133308186354, 2.8105702618659785),
        (5.443120460031934, 5.676574102556803),
        (2.336201891495771, 2.4538038658128514),
        (15.819068836967807, 16.497543485555706),
        (1.8836415413919347, 1.975728278575893),
        (1.768748027125074, 2.3748174660603376),
        (1.4781979574445403, 1.5542099066455681),
        (2.571575467294863, 2.70381111462626),
        (5.025375141249886, 5.319619811404875),
        (5.425709438968257, 5.658416328538228),
        (3.956210710010135, 4.174515794153706),
        (15.770100340226216, 16.446474746128466),
        (2.814556883325739, 2.959799162811189),
        (2.5623539172429606, 3.9483761904942387),
        (0.7809917564855935, 0.8267202156198331),
        (4.834486917632476, 5.117554742116037),
        (6.711182640499322, 7.056285318648297),
        (5.420087130083111, 5.652552880678064),
        (4.932758791255059, 5.1751912708434595),
        (15.752128221804043, 16.42773180947062),
        (3.2772648074892805, 3.431423746235301),
        (2.9387471160339134, 4.830849261183416),
        (0.5887771019356268, 0.6190532195135653),
        (6.456259237448004, 6.788253235081422),
    ],
];
