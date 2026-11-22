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
        (110.56278341708645, 118.96792516042669),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.884440069523884, 0.9516764751034591),
        (16.03649809698503, 17.05662973518898),
        (0.7735368079737158, 0.8311263598151213),
        (46.60607259436276, 49.57083016789297),
        (0.6243074466464855, 0.669471055972661),
        (0.756466908707626, 0.8960071072684604),
        (4.365537374340373, 4.69741180154939),
        (0.8508447280772984, 0.915527167502555),
        (1.6690138780736452, 1.8144656995852586),
        (15.985201821584843, 17.002070343792933),
        (1.3145059092667415, 1.4223777186340798),
        (46.46180181979972, 49.417381879591595),
        (0.9356165923162096, 1.0073591734144354),
        (1.2651306087560368, 1.6222922613130741),
        (2.2896984061447334, 2.4892418660651394),
        (1.6056166021642004, 1.7455434550814568),
        (2.2204965171951483, 2.3893018546766784),
        (15.968637399320196, 16.98445220698796),
        (1.6346060367526682, 1.75347360988024),
        (46.40885244177432, 49.36106422655875),
        (1.0875804888766374, 1.1633355248251933),
        (1.5585409212290768, 2.066894570213223),
        (1.7388255955239507, 1.8710136170772163),
        (2.1361512446926447, 2.298544533301546),
    ],
    [
        (50.465384606507236, 54.05550395379494),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9465177882707185, 2.084993522201998),
        (7.329592644375512, 7.751522090323833),
        (1.7023954513665227, 1.8205734305119552),
        (21.301628622716333, 22.527861075003642),
        (1.3739276141813936, 1.4661331894073357),
        (1.4184116472913837, 1.8351886393063774),
        (1.9926101333671924, 2.1343648875850105),
        (1.8725795622877974, 2.0057953134075874),
        (3.6660783993940385, 3.9710128088809515),
        (7.306147326040844, 7.726727137615881),
        (2.8884616135584227, 3.112726199441212),
        (21.23568866490008, 22.458125270512525),
        (2.0567213493265197, 2.2043585242116954),
        (2.1549538237385772, 3.153477489493227),
        (1.0462265976712963, 1.1332488746098175),
        (3.526822886395971, 3.8201744018479715),
        (4.8869743902945295, 5.234634899475186),
        (7.298576441995274, 7.71872043413727),
        (3.5973357198821443, 3.8402427294011567),
        (21.211487784548765, 22.432531261711443),
        (2.393363429917027, 2.5469460913943593),
        (2.5258800565262303, 3.9013640698533956),
        (0.7936712493093234, 0.8501332089228046),
        (4.701343301269983, 5.0357979710547545),
    ],
    [
        (37.843046925288554, 40.42186062826429),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.6030469247233694, 2.780431507212674),
        (5.500869555582938, 5.797157788737761),
        (2.2765520256331095, 2.427560971478792),
        (15.986902145912914, 16.847989823519118),
        (1.8372668894706954, 1.9546739652460816),
        (1.7377969706806828, 2.3532638809572455),
        (1.4942210263289442, 1.5960446893542537),
        (2.504170524556829, 2.6748171766634727),
        (4.896681953111863, 5.292062975492444),
        (5.4832738113027855, 5.778614301208812),
        (3.8589287784630373, 4.1480919719024385),
        (15.937414115124982, 16.795836264843945),
        (2.748416960071831, 2.9374635012844763),
        (2.528470886607361, 3.933174722983887),
        (0.7850585375844017, 0.848447838786916),
        (4.71068212357148, 5.091044649045282),
        (6.535272235636419, 6.980618236110657),
        (5.477591852212319, 5.772626300027588),
        (4.810507904389028, 5.120006452297642),
        (15.91925132049205, 16.77669518445518),
        (3.200411801821281, 3.395024253881743),
        (2.9045125941766603, 4.795263770690374),
        (0.5951592079413632, 0.6357163206897491),
        (6.287030766521628, 6.715460356870014),
    ],
    [
        (65.08236378276801, 69.18887976455146),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.5207646135919792, 1.6167206272839667),
        (9.446347377022386, 9.949817732255791),
        (1.3295644650235112, 1.4118049052855233),
        (27.453447064471305, 28.91665778436839),
        (1.0725184594960562, 1.137073302072212),
        (1.1780783323043549, 1.462370208705295),
        (2.5697570441246866, 2.731901560052559),
        (1.4629985667856527, 1.5553097037302865),
        (2.865051516129206, 3.070065538759164),
        (9.416131151905962, 9.917991046187),
        (2.255842166306942, 2.408385716608773),
        (27.368463931331362, 28.827145229799918),
        (1.6051259477880333, 1.7069711091160629),
        (1.850789722215124, 2.557471107346943),
        (1.3532542442151974, 1.4500888367821219),
        (2.7562229055052736, 2.953449497048692),
        (3.818068226796259, 4.058977703366773),
        (9.406373829212114, 9.90771367881062),
        (2.8084015228844548, 2.978276532113779),
        (27.337273941147707, 28.794292879043365),
        (1.867167689141904, 1.9755893096996762),
        (2.206586911232099, 3.2086992412477957),
        (1.0235531022746405, 1.088136453714124),
        (3.6730393998971897, 3.9047979612141),
    ],
    [
        (45.35916272526616, 47.88420963012783),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.197384081574098, 2.3197077211786783),
        (6.590275664012325, 6.897500853899378),
        (1.920714031568605, 2.0254309432864956),
        (19.15298864853582, 20.045861856645065),
        (1.5489458158525284, 1.6310105578455296),
        (1.5471191980822832, 2.014609517603523),
        (1.7909925385917373, 1.8906932361904245),
        (2.1139167319440504, 2.231593923947362),
        (4.134627427047656, 4.396482773598996),
        (6.569195214067464, 6.875437676437884),
        (3.255174325466252, 3.449614079474432),
        (19.093699883065895, 19.983809170034615),
        (2.315973784620032, 2.445471506747858),
        (2.308744783538088, 3.4160021555992506),
        (0.9449779367482164, 1.0048255359519167),
        (3.977574139942675, 4.229482945083084),
        (5.5168053418271565, 5.823914014389703),
        (6.562387985439436, 6.8683131087159435),
        (4.056135894907235, 4.272151633300414),
        (19.071940082683362, 19.961034972205713),
        (2.6956216833712583, 2.8331535083852497),
        (2.684272943050915, 4.219566913802898),
        (0.7133654806852466, 0.7530770007137256),
        (5.307250205713973, 5.602693395140392),
    ],
    [
        (37.333860226006735, 39.21541281681058),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.683128709916196, 2.818353081171709),
        (5.428149932511674, 5.65552364132676),
        (2.3449477168404047, 2.460595271596222),
        (15.775560741362053, 16.436365582605898),
        (1.8906853118840006, 1.9811927541941896),
        (1.7731274252715044, 2.380371673660642),
        (1.4741159466852252, 1.5484084699292784),
        (2.5812104135150653, 2.711298304549059),
        (5.04411105946357, 5.334236466139955),
        (5.41078679798145, 5.637433201850306),
        (3.9709553208495127, 4.185995275680728),
        (15.726726925495797, 16.38548622157837),
        (2.8250426679044676, 2.9679452316795283),
        (2.567216011597529, 3.956422863570563),
        (0.7788517150892371, 0.8236494342347975),
        (4.8525111544203705, 5.131616185114842),
        (6.736327492220585, 7.075825052043277),
        (5.405179952456065, 5.631591497436034),
        (4.951208245003106, 5.1895065936925455),
        (15.708804236825438, 16.366812789423474),
        (3.2895025098372073, 3.4409060755611707),
        (2.94355840788711, 4.839999537746425),
        (0.5871512070730103, 0.6167424646652869),
        (6.480448965234579, 6.807050754235099),
    ],
];
