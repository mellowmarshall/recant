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
        (106.62789842159353, 115.79671563995684),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.908661350354334, 0.9867961533291516),
        (15.465927925010854, 16.601968140221928),
        (0.7947208914455414, 0.8617962361282515),
        (44.9478530320628, 48.24946990751998),
        (0.6414047339707765, 0.6941743583053956),
        (0.7741160111551219, 0.9270711716255094),
        (4.325972842959613, 4.697958550976416),
        (0.873233615564375, 0.9483220260888278),
        (1.714759723721458, 1.881447945232647),
        (15.415101926078874, 16.54740874882588),
        (1.350553895359903, 1.47490651974693),
        (44.804904910066604, 48.0960216192186),
        (0.9612873259014318, 1.0445754610448192),
        (1.2912420879393331, 1.6756289037799452),
        (2.2689191968641276, 2.489476106643349),
        (1.647903074985581, 1.808092300911665),
        (2.281572577492763, 2.4777625263066163),
        (15.398689363923756, 16.529790612020907),
        (1.679566835425597, 1.818388520628615),
        (44.75244096390341, 48.03970396618576),
        (1.1174950287116487, 1.2063999523617506),
        (1.588385170861164, 2.1327634919461325),
        (1.722866221244425, 1.8710136170772158),
        (2.1926165014497605, 2.381157213865123),
    ],
    [
        (49.43787647499176, 53.40685244095653),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9701591685509843, 2.1283276609428348),
        (7.180242957326878, 7.65846576850948),
        (1.7230729829176488, 1.8584156636601135),
        (20.86758109473124, 22.257416139730676),
        (1.3906167597165766, 1.4966121214082382),
        (1.4309237970247886, 1.8686776307854402),
        (2.005731278682836, 2.1667555743623415),
        (1.893344768455489, 2.045346440393932),
        (3.7107564121861207, 4.053528592969991),
        (7.156646376336074, 7.633297593999796),
        (2.92369530279952, 3.1774813740987424),
        (20.801215710694603, 22.186630648922186),
        (2.0818314728992746, 2.250269352313319),
        (2.170313786085013, 3.2052930231667602),
        (1.0531203278650523, 1.1503997801688113),
        (3.5660779860708187, 3.8954858459121824),
        (4.9469047302485265, 5.344052572757615),
        (7.149026647057793, 7.625170370981044),
        (3.6414558952046807, 3.9205305684596143),
        (20.77685869301171, 22.160651390663656),
        (2.422720397494927, 2.6002052521201877),
        (2.541795784600613, 3.961820377418841),
        (0.7988045219839829, 0.8629342171755264),
        (4.75403020252035, 5.135693675157945),
    ],
    [
        (37.45520520998939, 40.33469062783254),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.6086725437133764, 2.8092223606864017),
        (5.444194678383554, 5.784589081103048),
        (2.2814753539963393, 2.452714962768462),
        (15.822190784052205, 16.811462016955733),
        (1.841243813105519, 1.974946373350671),
        (1.7403024597970027, 2.3738550520830533),
        (1.5195854271200784, 1.6364082840241498),
        (2.5069631896217928, 2.6996937835970263),
        (4.907679035812965, 5.346884000666697),
        (5.426303308770901, 5.765579066321934),
        (3.867607557619095, 4.191187870938176),
        (15.77187130701662, 16.75799635038385),
        (2.7546041271536583, 2.9680719978414953),
        (2.53139987839914, 3.9633763219706544),
        (0.7983815172176247, 0.8698314070027152),
        (4.716333875982822, 5.138414708719342),
        (6.550158358858101, 7.053722159220489),
        (5.420525887333482, 5.759440415715533),
        (4.821480098413441, 5.1737007980710095),
        (15.753403360062935, 16.738373708173267),
        (3.207720725985185, 3.430674856044344),
        (2.907449239732095, 4.829647771398759),
        (0.6051915945198888, 0.651717581005647),
        (6.294774685854548, 6.7787050718958515),
    ],
    [
        (63.12203287045575, 67.63060514227288),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.5558045026900353, 1.6669298375725825),
        (9.161892063848656, 9.725574028440628),
        (1.3602016170911855, 1.4556486811643075),
        (26.626748810560155, 28.26494952015557),
        (1.0972354283824257, 1.1723836026428942),
        (1.1989971933576378, 1.5033285467718382),
        (2.5609076426727793, 2.7438237602847515),
        (1.4951453481162953, 1.6019380249726933),
        (2.931142491991328, 3.165399325514973),
        (9.131783148398515, 9.693612673287596),
        (2.307917820743533, 2.4832169909193538),
        (26.542067485856638, 28.175058208787675),
        (1.6422067134660194, 1.760039792588244),
        (1.8781461419984296, 2.623286449547957),
        (1.3485986827726477, 1.456378655252203),
        (2.81686037930176, 3.0419837892814465),
        (3.9064948540984457, 4.185521266560965),
        (9.122060477784409, 9.683291819019432),
        (2.8734562199640212, 3.0711211448869875),
        (26.510988263560936, 28.14206684902522),
        (1.9104267836864899, 2.037172040106088),
        (2.2358360519555744, 3.2872657892990538),
        (1.019909609573296, 1.0927579634106803),
        (3.7541847953561307, 4.022332266245685),
    ],
    [
        (44.376829026484224, 47.1798568376292),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.2301890478836675, 2.3710572005314847),
        (6.447441894361024, 6.795598401903125),
        (1.9494045864560954, 2.070270720929215),
        (18.737878005486724, 19.749707855530957),
        (1.5721004683413535, 1.6671233211413072),
        (1.563309716151657, 2.0532274201333633),
        (1.8004008338061328, 1.9141217489565912),
        (2.143236360736708, 2.278612214685552),
        (4.196552780255029, 4.493930672011918),
        (6.426253532665192, 6.773265886273155),
        (3.304002187686776, 3.5261329257377523),
        (18.6782857382172, 19.686897655321665),
        (2.3507670826101146, 2.499757253638569),
        (2.3279263728893707, 3.4745426678927713),
        (0.9499152684809375, 1.0172285645790204),
        (4.032933673012309, 4.318717118634285),
        (5.599817987517422, 5.953526125315948),
        (6.419411457534245, 6.766054344767643),
        (4.117240674642937, 4.367248807663219),
        (18.6564145484589, 19.663845439480962),
        (2.736274674208503, 2.8962310567341696),
        (2.7037749767272152, 4.287190314472536),
        (0.7170294160105625, 0.7623200201068391),
        (5.381487069781736, 5.721404505363104),
    ],
    [
        (36.77387921564257, 38.885147735046395),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.7059174550896037, 2.861270071155354),
        (5.346476091352048, 5.607216679251542),
        (2.3649001662448583, 2.498079591995438),
        (15.53819614049189, 16.295973474074795),
        (1.9068115633469156, 2.0113902819506704),
        (1.7830509983835918, 2.4109139559493147),
        (1.4919435267133654, 1.577599254851461),
        (2.6004166258477164, 2.749712209468147),
        (5.087347887076239, 5.415872932736895),
        (5.328905856353766, 5.588789567064491),
        (4.005104876101063, 4.250113907400148),
        (15.488779854559223, 16.244147221048713),
        (2.849418740238683, 3.013444148556334),
        (2.5783688446624793, 4.001156240272812),
        (0.7882115060409418, 0.8391117445857005),
        (4.888997630781842, 5.204713836069803),
        (6.794332189967122, 7.184409602766907),
        (5.323232134635571, 5.582839145420755),
        (4.994001567742447, 5.269211109944894),
        (15.470643391284629, 16.225126266379068),
        (3.3180325376812467, 3.49379547173049),
        (2.954580440075151, 4.890559146354421),
        (0.5941829039361665, 0.6282962389066787),
        (6.52942844028395, 6.904297151709086),
    ],
];
