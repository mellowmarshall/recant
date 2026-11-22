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
        (110.51224779199934, 119.57838680186829),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (0.8799248995919391, 0.9521116627547009),
        (16.029176500404642, 17.14413858451372),
        (0.769587891261115, 0.8315063670918089),
        (46.584794204301, 49.82515276124299),
        (0.6211204339139579, 0.6697770923177405),
        (0.7531614017739863, 0.8963928601578744),
        (4.36354199078331, 4.721515691022406),
        (0.8465010662902012, 0.9159458246072505),
        (1.6605071671598297, 1.815294684761848),
        (15.977903644745613, 17.089299276766372),
        (1.3078039908697616, 1.4230275349283499),
        (46.44058929775997, 49.67091720820358),
        (0.9308448322006088, 1.007819362536708),
        (1.2602367831768266, 1.622954914693713),
        (2.2886527764442293, 2.5019941512512376),
        (1.5974330175622569, 1.7463409513635224),
        (2.20916062293402, 2.390394447264019),
        (15.961346785105718, 17.071590750306292),
        (1.626261533625146, 1.754275205652579),
        (46.387664094213484, 49.61431061807766),
        (1.0820287159066306, 1.1638671915868868),
        (1.5529478098654792, 2.0677121423096514),
        (1.7380308195996166, 1.8806143732667546),
        (2.1252459429062673, 2.2995956239010202),
    ],
    [
        (51.14845717534962, 55.072940022864515),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.9105571621256472, 2.0571490482944523),
        (7.428556133509667, 7.897370172531767),
        (1.6709461915226926, 1.7962677517408756),
        (21.58924126301247, 22.95173206392045),
        (1.34854780143089, 1.446567629427585),
        (1.3992206594652172, 1.8135820376420742),
        (2.0195810428948486, 2.1745380367067138),
        (1.8379848958675349, 1.979008508233694),
        (3.598587756104038, 3.918083641774407),
        (7.404794258632387, 7.87210869257165),
        (2.835250695732853, 3.071241641666939),
        (21.52241098992012, 22.880684151532616),
        (2.018805389274296, 2.1749836019208657),
        (2.1314561915752583, 3.1200067476887243),
        (1.0603600127492798, 1.15450268325332),
        (3.4618958664467785, 3.769255742296094),
        (4.796690777121879, 5.164727893375699),
        (7.3971211532032655, 7.863951339667861),
        (3.530883408635995, 3.7889908385426496),
        (21.497883351496988, 22.85460858090972),
        (2.349155450997571, 2.5129750989248962),
        (2.501544121505433, 3.8624003307319716),
        (0.8044139606412442, 0.8661344692387062),
        (4.6144890994459145, 4.968546373524312),
    ],
    [
        (38.41426865190419, 41.23580948351977),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.551665683731807, 2.7390863783836292),
        (5.5836281052798205, 5.913836254504081),
        (2.2316180398179597, 2.3914779513368356),
        (16.227419180969477, 17.187086614652486),
        (1.8010062326111183, 1.9256359781898484),
        (1.7147455582212527, 2.323579055316594),
        (1.516775539877763, 1.628183208651609),
        (2.4547409933470163, 2.635042537196033),
        (4.800479482987749, 5.213572250278203),
        (5.565767639529225, 5.894919545173401),
        (3.7830463713461127, 4.086577465764155),
        (16.17718662104593, 17.133883369659948),
        (2.6943198698132558, 2.893908932300829),
        (2.5025741747539505, 3.8896524093386686),
        (0.7968776533446835, 0.8654508857017145),
        (4.618133891810361, 5.015535383858493),
        (6.406273255827254, 6.876816160954449),
        (5.560000197463929, 5.8888110244520355),
        (4.71556545315332, 5.0439377925641145),
        (16.158750573879544, 17.114357039813726),
        (3.1372541740525426, 3.344624499782468),
        (2.8787497204011325, 4.746051917497989),
        (0.604142836322097, 0.6485173289424674),
        (6.1629317962464985, 6.615601190089287),
    ],
    [
        (65.45608086115658, 69.92352356229011),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (1.504786867702207, 1.6074900699171013),
        (9.500464493870838, 10.055070038405999),
        (1.3156020287794132, 1.4037466575017763),
        (27.610724935312124, 29.222547299117437),
        (1.0612624291191828, 1.1305857023836146),
        (1.1684673172680113, 1.4548139047046589),
        (2.5845131476046435, 2.7609087436340087),
        (1.447627733503314, 1.546429767889025),
        (2.8350334656094014, 3.052614859455038),
        (9.47007516322271, 10.022906679626612),
        (2.232211662175355, 2.3946898256378177),
        (27.525254942864265, 29.132087852550413),
        (1.588315404201701, 1.6972592615614446),
        (1.838216528553848, 2.545349760441892),
        (1.3609903022899992, 1.4654427437072994),
        (2.727345086745114, 2.9366616795369005),
        (3.7779541135585277, 4.0358032439645335),
        (9.460261941867586, 10.012520595020769),
        (2.7789241794247173, 2.961282708335159),
        (27.49388626855267, 29.09888797927911),
        (1.8475875183032557, 1.964323172947373),
        (2.193128864832209, 3.1941997074571664),
        (1.0294305666555348, 1.0996902279555156),
        (3.6344490160533267, 3.8825037806496083),
    ],
    [
        (45.85072338169492, 48.6188534278665),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.1641810240570556, 2.2948383850800314),
        (6.66145744033564, 7.002753160049588),
        (1.8917109097467042, 2.0037255804820204),
        (19.359860685975455, 20.351751371394116),
        (1.5255774587774529, 1.6135417509956824),
        (1.5305858809184916, 1.9958253380321285),
        (1.8104016593742684, 1.9197004197718748),
        (2.081974888264771, 2.207669246358176),
        (4.072400448128983, 4.349646089045722),
        (6.640149299782787, 6.980353309877498),
        (3.206197189595722, 3.4128405212009523),
        (19.299931540670556, 20.288751792785114),
        (2.2811383558974323, 2.4193842076258716),
        (2.2892124609883915, 3.3876592284426597),
        (0.9551533930099902, 1.0201794428770945),
        (3.917710844755662, 4.184425345924075),
        (5.433444946796082, 5.761476460851758),
        (6.633268546062595, 6.973120024926095),
        (3.994932656271089, 4.226390510449911),
        (19.277936711994418, 20.265630072441464),
        (2.6550005819002562, 2.8028308980819765),
        (2.66438360819465, 4.186694148016513),
        (0.7210962760282554, 0.7646307749551174),
        (5.227056244487395, 5.542627523983736),
    ],
    [
        (37.873371027982905, 39.95005661454924),
        (6.8693208, 20.126064000000007),
        (2.0366328, 5.967024000000001),
        (2.633788507866104, 2.778205296863006),
        (5.506275259931658, 5.760775947476971),
        (2.301861377327229, 2.425561501853785),
        (16.00261247417638, 16.742255097354946),
        (1.8559835861818639, 1.953003790562504),
        (1.7514446492824607, 2.3516689698627715),
        (1.495418364163287, 1.577415653510728),
        (2.533744392646983, 2.6726755286254926),
        (4.95180295063031, 5.2588295406355865),
        (5.488662224314123, 5.74234883528992),
        (3.8983112101863164, 4.126773483921513),
        (15.953075811502064, 16.690428844328864),
        (2.773380764352134, 2.925920676155843),
        (2.543088323193206, 3.9147876507619275),
        (0.790019754061572, 0.8390033411599754),
        (4.763709357141053, 5.059073581905505),
        (6.61245279388301, 6.975029058846625),
        (5.482974681562627, 5.736398413646184),
        (4.8603157302255005, 5.11565988386881),
        (15.934895168291387, 16.671407889659225),
        (3.2292111881699537, 3.391990179349853),
        (2.9196582095996777, 4.7926256541047385),
        (0.5956361163937068, 0.6282962389066787),
        (6.3612796312632796, 6.710083483780182),
    ],
];
