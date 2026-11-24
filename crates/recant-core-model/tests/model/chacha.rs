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
const BY_BLOCK: [[u64; 2]; 2] = [[2_542, 316], [2_542, 297]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.8518;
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
        (104.4411948932999, 113.61230344034954),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.9261320896925941, 1.007456876642361),
        (15.148755220119789, 16.288780855952734),
        (0.8100009370206248, 0.8798398184814766),
        (44.026069858473136, 47.33926936261263),
        (0.653737010254699, 0.7087084157973851),
        (0.78676001519856, 0.9452835551487209),
        (4.326509038936067, 4.706425067916884),
        (0.8892928560557406, 0.9673827450246976),
        (1.7477648987499075, 1.9208712905567593),
        (15.097927577832236, 16.234128159106255),
        (1.3765632768331668, 1.5058285418970503),
        (43.883117114539395, 47.18555865273191),
        (0.9798100305192486, 1.0664872746476117),
        (1.3098685834607926, 1.706827165063911),
        (2.269163636605811, 2.4939116732743023),
        (1.6782431532408937, 1.8444638028487879),
        (2.3256530937585134, 2.5298715248807473),
        (15.081514485010212, 16.216479892416245),
        (1.712016583691768, 1.8566304623573862),
        (43.83065147206093, 47.129144687334716),
        (1.1390854535943007, 1.231771371415832),
        (1.6096248495357117, 2.171258896559883),
        (1.7229219904109305, 1.8742138691403951),
        (2.233144391562827, 2.429239520857175),
    ],
    [
        (48.526654185109344, 52.50389710563106),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.004041715004716, 2.1682929055571964),
        (7.047861853556971, 7.528973589780052),
        (1.7527064553326948, 1.8933138333906956),
        (20.48284851189995, 21.881079495298277),
        (1.4145329447974235, 1.5247175517547962),
        (1.448713428979686, 1.8994159779349236),
        (2.010231768946078, 2.1749902961082905),
        (1.9243259144415756, 2.082043600701053),
        (3.7745881751062056, 4.12960861023167),
        (7.0242146168052075, 7.503712109819934),
        (2.9740301608658752, 3.2371772109237775),
        (20.416340658535614, 21.810031582910444),
        (2.1177025467372967, 2.2925868615111944),
        (2.191994158548116, 3.2526776243060485),
        (1.055492588893781, 1.1547673761810666),
        (3.6244444351222067, 3.965343039354428),
        (5.032441771960236, 5.444900527804326),
        (7.01657852993745, 7.495554756916146),
        (3.704421648835763, 3.9945207782958994),
        (20.391931352630714, 21.78395601228755),
        (2.464613328174913, 2.6492810861068596),
        (2.5641898401515175, 4.016977371590696),
        (0.8005235836492245, 0.8661344692387062),
        (4.832263740916479, 5.228315912169433),
    ],
    [
        (36.81122660815504, 39.700231016451845),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.650362411150622, 2.8583671258781123),
        (5.350531814848558, 5.693585400677188),
        (2.317936853626081, 2.4956264618838007),
        (15.54998308690362, 16.54698257071808),
        (1.8706704437355606, 2.0095028478673527),
        (1.758758418368799, 2.4088525955687934),
        (1.524916531424362, 1.644594439157914),
        (2.5449375790199045, 2.7446683829643694),
        (4.986098448333763, 5.440306313808798),
        (5.332579520209055, 5.6744820804456415),
        (3.92946912037177, 4.264511190739052),
        (15.499492258230019, 16.49325448256685),
        (2.798707464046187, 3.0200645442603116),
        (2.5521034663495135, 4.0144762995526575),
        (0.8011996074684011, 0.8741847615520052),
        (4.787763839568085, 5.22390444459274),
        (6.655447543254485, 7.177777795824516),
        (5.326782425065049, 5.668313299954204),
        (4.898984908288353, 5.26470753467736),
        (15.480961422845299, 16.473535527991906),
        (3.259286323790278, 3.4910308577461016),
        (2.9280100107027645, 4.887485210839618),
        (0.6072591555658179, 0.6549178330688268),
        (6.390710374839171, 6.892263627644071),
    ],
    [
        (61.995427989379806, 66.5216556875938),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.5817405461786094, 1.697221930914403),
        (8.998312781090323, 9.565952557049131),
        (1.3828795835149437, 1.4821024904179483),
        (26.151346520043752, 27.801049618924036),
        (1.1155320413899235, 1.193690870546275),
        (1.214342401385381, 1.527922512602367),
        (2.568179920220052, 2.7556803128439773),
        (1.5188228369424468, 1.6297106590964694),
        (2.980076085104807, 3.2229940136288833),
        (8.968121322017744, 9.533856532811862),
        (2.3464776578654694, 2.5284283279243835),
        (26.06643304140212, 27.71077955075672),
        (1.6696657042026892, 1.7921044327136628),
        (1.8981169284498223, 2.6627199780316437),
        (1.3523981939463108, 1.4626375832878036),
        (2.861536062167889, 3.094791319002823),
        (3.9719817892980838, 4.261972431746788),
        (8.958371996692222, 9.523492191651911),
        (2.9216377972402454, 3.1272224077052337),
        (26.03526861538677, 27.677649181988368),
        (1.942467958661649, 2.0743890567047623),
        (2.2571349750618324, 3.3342395727606817),
        (1.0227122190335267, 1.0973794731072375),
        (3.813986221748051, 4.0924417568955755),
    ],
    [
        (43.54012753240537, 46.35088079028776),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.2700755240458674, 2.4166213091977853),
        (6.325842859164652, 6.676088678373278),
        (1.9842733057220079, 2.110056200125361),
        (18.38448080944727, 19.402382721522336),
        (1.6002247550967748, 1.6991629469682985),
        (1.582804389280125, 2.087307111678111),
        (1.8036633487182145, 1.9200996781653348),
        (2.179777559495922, 2.3204941173941993),
        (4.271654949743608, 4.580324314776776),
        (6.304618166221838, 6.653688828201188),
        (3.363184103125766, 3.5939731717017906),
        (18.324786360545605, 19.339383142913338),
        (2.3929123674120354, 2.5478873759862823),
        (2.3508539689284307, 3.5259629652647413),
        (0.9516294007979869, 1.0203940473687123),
        (4.10173912838182, 4.3981303929349895),
        (5.700491565209792, 6.068489459256367),
        (6.29776435912572, 6.646455543249784),
        (4.191278302006722, 4.451587668754259),
        (18.302877668709126, 19.316261422569685),
        (2.7854903419374812, 2.9521662560296282),
        (2.7270285399893504, 4.346484953237796),
        (0.7182629734130901, 0.7646307749551174),
        (5.473740173099643, 5.827100025178413),
    ],
    [
        (36.10674262612394, 38.22654090109498),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.75253783156158, 2.914137148552173),
        (5.2494313628334694, 5.512115727239939),
        (2.405652301900741, 2.5442392235823124),
        (15.25615989823477, 16.019586332291073),
        (1.939677639056265, 2.048560241510879),
        (1.8031757138921756, 2.4483396479734285),
        (1.4957330629744163, 1.5835463669753231),
        (2.6430487150524726, 2.7982200126920156),
        (5.175039723903378, 5.515975249625871),
        (5.231818284026255, 5.4936212805107685),
        (4.074215248595162, 4.328737036522923),
        (15.206623114089481, 15.967570700865283),
        (2.898640015053419, 3.069237917088044),
        (2.6007040537164032, 4.055529634425811),
        (0.7902086368910217, 0.8422681787346324),
        (4.96918950060299, 5.296563458135613),
        (6.912024963721249, 7.317824477301629),
        (5.226130727328092, 5.48764911542114),
        (5.08054045731016, 5.3670745881760995),
        (15.188442426297268, 15.948480241692687),
        (3.3755489554392235, 3.5586932580149004),
        (2.976620716755215, 4.952016202261909),
        (0.5956375828159689, 0.6306069937549571),
        (6.637081782963081, 7.0267396000652935),
    ],
];
