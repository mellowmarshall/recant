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
const BY_BLOCK: [[u64; 2]; 2] = [[2_684, 318], [2_684, 299]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 45];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [212, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.8949;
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
        (110.71088574432947, 119.12648563645018),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.8832628566002532, 0.950403379871697),
        (16.05797936845039, 17.079362814937333),
        (0.7725072101992266, 0.8300145300377272),
        (46.66850253955894, 49.63689818091162),
        (0.6234764770648983, 0.6685754795932946),
        (0.7556055546178527, 0.8948785096778217),
        (4.365542027679491, 4.697385231445655),
        (0.8497553764270238, 0.9143488552535134),
        (1.666790571124599, 1.8120365904716695),
        (16.006682748612402, 17.024803423541286),
        (1.3127539563633694, 1.4204725165311558),
        (46.5242307962646, 49.483449892610246),
        (0.9343689977123761, 1.0060091801321418),
        (1.2638527281591168, 1.6203501716644324),
        (2.289703154944872, 2.4892304827949348),
        (1.6035591654365413, 1.7432951284315932),
        (2.2175284349666504, 2.386092094561757),
        (15.990118215123049, 17.007185286736313),
        (1.6324210996943522, 1.7511180175288579),
        (46.471281062701365, 49.42713223957741),
        (1.0861267472039533, 1.1617727180534965),
        (1.5570781202356696, 2.0644921669017644),
        (1.7388372844177933, 1.8710136170772158),
        (2.133404224927729, 2.2955732496306247),
    ],
    [
        (50.5329526959049, 54.12754914099179),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9439269220544657, 2.0822056576267873),
        (7.339406123082854, 7.761853320618814),
        (1.7001295183818743, 1.8181391280266535),
        (21.330149045209545, 22.55788621304843),
        (1.3720988805008647, 1.4641728154046731),
        (1.4170354215654077, 1.8330284428108312),
        (1.9926110002061084, 2.1343528149163014),
        (1.8701820653425458, 2.003215055601402),
        (3.6612010857528774, 3.9657065019658337),
        (7.3159606622877, 7.73705836791086),
        (2.884615830160648, 3.108563355992818),
        (21.264208686723176, 22.48815040855731),
        (2.0539808068815635, 2.201408061595292),
        (2.153267692608689, 3.1501302348488425),
        (1.046226163237704, 1.1332417425046564),
        (3.5223096766164557, 3.815263368311448),
        (4.880442093699315, 5.227606050375957),
        (7.308389732239266, 7.729051664432252),
        (3.592527251083638, 3.835086227294431),
        (21.240007659320362, 22.46255639975623),
        (2.3901642808043557, 2.543526178288608),
        (2.524133865405526, 3.8974584232669987),
        (0.7936760838701956, 0.8501332089228046),
        (4.695297529463174, 5.029291466243387),
    ],
    [
        (37.89370030015445, 40.47573489272953),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.5995822010115055, 2.776714840898532),
        (5.50823243204957, 5.804884241874823),
        (2.273521875193028, 2.4243160010689406),
        (16.008300505644062, 16.870444827948702),
        (1.8348214390654372, 1.9520611188273547),
        (1.736252090243205, 2.3506009517225586),
        (1.4942210978841186, 1.596035661601365),
        (2.5009643904603536, 2.671377322420465),
        (4.890172641501515, 5.28499946041777),
        (5.4906365877304975, 5.786340754345874),
        (3.8537941096386192, 4.142549769704314),
        (15.95881219349667, 16.818291269273534),
        (2.7447563830803476, 2.9335347938374796),
        (2.5267341798802043, 3.9292716540638244),
        (0.7850570145092423, 0.8484415995596799),
        (4.704658938978712, 5.084507598553344),
        (6.526536700484357, 6.9712476523544415),
        (5.484954596335797, 5.78035275316465),
        (4.8040778186354585, 5.11313352666343),
        (15.940649295600911, 16.799150188884767),
        (3.1961338913092385, 3.3904669025179177),
        (2.9027858368511525, 4.790840062999972),
        (0.5951626028774425, 0.6357163206897491),
        (6.2789458531424005, 6.706786240048438),
    ],
    [
        (65.16947296905157, 69.28109471825604),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.51874043601499, 1.6145596274803096),
        (9.458990672879946, 9.96307885145112),
        (1.327794779857767, 1.4099178097092704),
        (27.490191643057337, 28.955197912029817),
        (1.0710909093037282, 1.1355534302921457),
        (1.1768632569073592, 1.460601913148681),
        (2.56975699593921, 2.731886107520205),
        (1.461125463679427, 1.5533096560793525),
        (2.8612360512444366, 3.065960108838384),
        (9.428774277811515, 9.93125216538233),
        (2.2528362914482187, 2.4051632130231755),
        (27.405208031927376, 28.865685357461345),
        (1.6029859399019497, 1.7046857983900692),
        (1.849196774418878, 2.5546215211462773),
        (1.3532550166318025, 1.4500816513457517),
        (2.752692134174241, 2.949649775180474),
        (3.8129647103694637, 4.053529317045802),
        (9.419016900237333, 9.920974798005949),
        (2.8046476027201988, 2.9742787868053338),
        (27.374017866314748, 28.83283300670479),
        (1.8646718927320234, 1.9729374794141623),
        (2.204881342181647, 3.2052934759110885),
        (1.0235588726671219, 1.0881364537141238),
        (3.6683159928566536, 3.8997545350456724),
    ],
    [
        (45.41984161878213, 47.94802971493407),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.1944593057434387, 2.316608694568613),
        (6.599091649520007, 6.906693844508333),
        (1.9181575108291287, 2.022725061609752),
        (19.178610106417523, 20.072578985602345),
        (1.546884128356385, 1.6288316080330147),
        (1.5456687596990641, 2.012271666493653),
        (1.7909912484599135, 1.8906825418085953),
        (2.11121024672472, 2.22872577350798),
        (4.129124559794275, 4.390610416813177),
        (6.578011095867874, 6.88463066704684),
        (3.250838916352632, 3.445003098707286),
        (19.119321049270894, 20.010526298991895),
        (2.3128870930654433, 2.442200359394816),
        (2.3070279687009507, 3.412455921991923),
        (0.9449770087071412, 1.0048197476235123),
        (3.9724819949154053, 4.22404811840972),
        (5.509431165931648, 5.81610062566215),
        (6.571203833751039, 6.877506099324899),
        (4.050714159375195, 4.266420114489427),
        (19.097561141838955, 19.98775210116299),
        (2.6920185132013383, 2.8293525609960017),
        (2.6825259560337438, 4.215463873191399),
        (0.7133690018656053, 0.7530770007137256),
        (5.3004252576918365, 5.5954608976994),
    ],
    [
        (37.383784724534515, 39.26767912737543),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.6795573952483984, 2.814589287182189),
        (5.435408598635612, 5.6630613244419505),
        (2.341826529941908, 2.4573092539570065),
        (15.796656239784749, 16.45827197415942),
        (1.8881687601578139, 1.9785469637342048),
        (1.7715670786120667, 2.377686238125472),
        (1.4741141512097153, 1.54839971162249),
        (2.577905643877458, 2.7078149628332104),
        (5.037400646561336, 5.327117405493133),
        (5.418045387352868, 5.644970884965495),
        (3.9656683979849903, 4.180404052234165),
        (15.74782220805203, 16.407392613131886),
        (2.821278408507073, 2.9639776743055233),
        (2.565476655155771, 3.952505144352064),
        (0.7788500951377951, 0.823644214384807),
        (4.846301699030637, 5.125027756289406),
        (6.72732321152923, 7.066335610559661),
        (5.4124385170428155, 5.639129180551223),
        (4.944590088618807, 5.182546932651848),
        (15.729899440155682, 16.38871918097699),
        (3.285105514001168, 3.436291482526809),
        (2.9418378276730897, 4.835557715275738),
        (0.5871538130567114, 0.6167424646652869),
        (6.472115322456589, 6.798266939270146),
    ],
];
