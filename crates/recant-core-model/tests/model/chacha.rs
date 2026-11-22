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
const BY_BLOCK: [[u64; 2]; 2] = [[2_771, 318], [2_771, 299]];
/// Each thread's data-bank words.
const TOUCHED: [usize; 2] = [48, 46];
/// MEM accesses per run by stage: the rounds', the finish's.
const MEM: [u64; 2] = [328, 186];
/// The code ratio, whole run against whole run.
const RATIO: f64 = 0.9209;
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
        (113.91594599315042, 122.57517598996115),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (0.8584119839127743, 0.923663487869615),
        (16.522854985732163, 17.573807299464),
        (0.7507724817575563, 0.806661815428943),
        (48.53588652058823, 51.623058942175504),
        (0.6040244899208717, 0.6476996804028141),
        (0.7082320391029558, 0.8569284535845477),
        (4.291037420102435, 4.617217215403635),
        (0.8272507289811887, 0.8901335349380314),
        (1.6198578595961324, 1.76101668432949),
        (16.471558365894175, 17.519247908067957),
        (1.275771807175182, 1.3804570221362105),
        (48.388408738554006, 51.46620069191188),
        (0.9037770564794295, 0.9730160995197848),
        (1.1569214191955595, 1.5333496195427563),
        (2.2506740710068565, 2.4468039381054303),
        (1.5610553211160347, 1.6970899325278248),
        (2.154880286292483, 2.3186817967124727),
        (16.454993832404824, 17.501629771262984),
        (1.5863030169947554, 1.7016465879055391),
        (48.33654438268917, 51.41103745308501),
        (1.0496835302246654, 1.1227565268920556),
        (1.4062962453315724, 1.9395153332182469),
        (1.7093654660378304, 1.839301521872517),
        (2.0766558728329527, 2.2345112167035075),
    ],
    [
        (51.99587259625887, 55.69453196252323),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (1.8892339389942696, 2.023622159724475),
        (7.551880611538932, 7.986557579534638),
        (1.6522958504111016, 1.7669852233185754),
        (22.183649296395615, 23.460512889883002),
        (1.329289879074605, 1.4184507707162677),
        (1.2880955930025544, 1.7286784185550912),
        (1.9586040659737063, 2.0979268412575727),
        (1.8206527664318113, 1.950162553863721),
        (3.5582399259807973, 3.854198335284119),
        (7.528435150743779, 7.961762626826686),
        (2.8034323686907934, 3.021086000990189),
        (22.116243596609547, 23.389227400847638),
        (1.9867814620906266, 2.1292550667862984),
        (1.8937147072979008, 2.908917239067689),
        (1.0283525250235144, 1.1138862675029855),
        (3.4290720863895685, 3.714286895167406),
        (4.7425630671846735, 5.079919177057982),
        (7.520864220695344, 7.9537559233480755),
        (3.4910335440388978, 3.726739904263219),
        (22.09253864829257, 23.364158024834975),
        (2.3099650145225477, 2.4580972552421807),
        (2.1839722697450883, 3.5566086802727863),
        (0.7802239468554464, 0.8357241714834349),
        (4.570403055983477, 4.895512785401363),
    ],
    [
        (38.99071611478025, 41.64750014484835),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (2.5264421546082967, 2.698591113080741),
        (5.667694771191162, 5.972934597605926),
        (2.209555636546823, 2.35610712321725),
        (16.64885339037404, 17.545495380467404),
        (1.7775751854794941, 1.8911001816836979),
        (1.5556010089300216, 2.198396830654468),
        (1.4687199445736348, 1.5687968880670264),
        (2.4347296558023, 2.6006294266099648),
        (4.752756425759685, 5.136518315080672),
        (5.65009892687209, 5.954391110076976),
        (3.745400616209095, 4.026050825296035),
        (16.598265337956704, 17.492182853821674),
        (2.654998019069133, 2.8374219626236186),
        (2.186131415766224, 3.5842602501994794),
        (0.7716266830771732, 0.8339317724234783),
        (4.580226384956016, 4.950057315378166),
        (6.3421532963791, 6.774300568167127),
        (5.644416935477389, 5.948403108895753),
        (4.668356185181558, 4.96868065547664),
        (16.58047474796483, 17.473434132381275),
        (3.0888902402344867, 3.2765847091456863),
        (2.4709662787863356, 4.311647414240657),
        (0.585075101133757, 0.6249414677967025),
        (6.1119264829289435, 6.5283863557098),
    ],
    [
        (67.05611750129817, 71.2867699613308),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (1.476010205779784, 1.569133494762249),
        (9.732826753187595, 10.25150819394954),
        (1.2904368645070052, 1.3702493376037448),
        (28.590178587488563, 30.11380531972677),
        (1.0376666967456143, 1.1000948735362024),
        (1.0816342760118285, 1.38579471305463),
        (2.5259001883911636, 2.6852623203488792),
        (1.4224294879357988, 1.5121723039024708),
        (2.7806931347593373, 2.979659714344091),
        (9.702610358119165, 10.219681507880747),
        (2.189384557078152, 2.3374239894557913),
        (28.503306451666823, 30.022303597279),
        (1.5505043417666058, 1.648801163788897),
        (1.6484040258253307, 2.3813947073545396),
        (1.3301769228716525, 1.4253549018000071),
        (2.6797510588300355, 2.8714949429893997),
        (3.7052433498232245, 3.9390116841239045),
        (9.692852980544986, 10.209404140504368),
        (2.725412551109009, 2.8902514270222315),
        (28.472755630350893, 29.99012466273158),
        (1.8020912722711717, 1.9066761592813746),
        (1.9345629043924264, 2.956970317312063),
        (1.0062104171981874, 1.0696934629732067),
        (3.5707391318355874, 3.7960214305302973),
    ],
    [
        (46.73473787222085, 49.336116559469964),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (2.1327175168553727, 2.251430194980142),
        (6.790134166992468, 7.106641390253118),
        (1.8641895580957564, 1.96581506860799),
        (19.946019115540373, 20.87575908386853),
        (1.4986068814696734, 1.5779664891823646),
        (1.3968232826377458, 1.892235982093749),
        (1.760425261626114, 1.8584151715858144),
        (2.0552976351607324, 2.1697009186172265),
        (4.012959195102072, 4.267099979065903),
        (6.7690536133403345, 7.084578212791624),
        (3.159320441600457, 3.3480246276567813),
        (19.885412523790492, 20.81232744866674),
        (2.237182140206744, 2.3621669430394983),
        (2.0152453711992986, 3.1380976835911754),
        (0.9288450257728623, 0.98766879934099),
        (3.86728456933714, 4.112199776414786),
        (5.353782355593588, 5.651787992301992),
        (6.762246351223499, 7.077453645069683),
        (3.936276058428404, 4.145888031371849),
        (19.86409865671903, 20.790020082392193),
        (2.601659614640168, 2.734321080756199),
        (2.305163760337001, 3.827775328193219),
        (0.7012780018339847, 0.740312983752476),
        (5.159434443451872, 5.446622163133777),
    ],
    [
        (38.466038574872094, 40.40447138216102),
        (8.8714344, 25.991952000000005),
        (2.0021136, 5.865888000000001),
        (2.604167222107395, 2.7353999501454997),
        (5.592762700885478, 5.827005932197324),
        (2.2759385187832035, 2.3881721007669605),
        (16.428740433851093, 17.11682992582964),
        (1.829235389453597, 1.9167578757039858),
        (1.5847239149371088, 2.2227633497853465),
        (1.4489561534941267, 1.5219739179511862),
        (2.509633221868166, 2.6361020643007564),
        (4.895742221989141, 5.177327762474038),
        (5.575399489602734, 5.808915492720869),
        (3.854062789253415, 4.0627639394610835),
        (16.378821201413206, 17.064819912334833),
        (2.728949262387564, 2.86687008593348),
        (2.2158997943547716, 3.6040837634300305),
        (0.7655444607464572, 0.8095758335128372),
        (4.718021646883292, 4.989385337048599),
        (6.537267319532789, 6.866702164182427),
        (5.5697926192926825, 5.803073788306597),
        (4.804898795321248, 5.036133039766408),
        (16.361265819172253, 17.046529253150627),
        (3.174829273621511, 3.3208679719861203),
        (2.5000378772580136, 4.3488942069637915),
        (0.5772020535133774, 0.6062892025523158),
        (6.299957662494514, 6.6174336769206015),
    ],
];
