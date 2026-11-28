//! Pass 3, slices 1 to 3 (issues #879, #909, #920, #27, #36): intra-block
//! reversible R-MIR DAG scheduler tests on real examples, lifted CRC-32
//! kernels, dual-lane ChaCha20 quarter rounds, assertion-only diamond
//! superblocks, forward & backward R-MIR and `recant-emu` bit-exact parity,
//! heavy sub-island capacitance spreading, and negative dependence-hazard
//! safety checks.

use crate::pebble_fixtures::{DOT_PRODUCT, lowered, step, two};
use recant_backend::exec::Outcome;
use recant_mir::interp::{State, Stop, run, run_state};
use recant_mir::ir::{Dir, Expr, Instr, Link, Module, Proc, Value};
use recant_mir::{park, wf};
use recant_opt::pipeline;
use recant_opt::sched::beam::schedule_dag;
use recant_opt::sched::calls::{Footprints, rethread};
use recant_opt::sched::dag::{Dag, Exit, HazardKind, Island};
use recant_opt::sched::guards::{self, Chain};
use recant_opt::sched::{SchedConfig, ScheduleScore, schedule, schedule_block, schedule_with};
use recant_workloads::crc32::POLY;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const CHACHA_QR_PROC: &str =
    include_str!("../../../../spec/lang/examples/scoped/chacha_qr_proc.rc");
const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");
const ARRAY_MIX: &str = include_str!("../../../../spec/lang/examples/scoped/array_mix_proc.rc");
const PARK_WAKE: &str = include_str!("../../../../spec/lang/examples/memory/park_wake.rc");
const PARK_STOPS: &str = include_str!("../../../../spec/lang/examples/memory/park_stops.rc");
const CALL_MEMORY: &str = include_str!("../../../../spec/lang/examples/memory/call_memory.rc");
const FIBONACCI: &str = include_str!("../../../../spec/lang/examples/fibonacci.rc");

// #44 Stdlib v0 kernels (Pass 3 slice 2, #909).
const CRC32_BYTE: &str = include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc");
const SIPHASH_ROUND: &str = include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc");
const PID_STRUCT: &str = include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc");
const FIR_ARRAY: &str = include_str!("../../../../spec/lang/examples/scoped/fir_array.rc");
const POPCOUNT: &str = include_str!("../../../../spec/lang/examples/scoped/popcount.rc");

/// Two-lane ARX kernel: four pure `mix` calls with independent XOR/rotate
/// whitening chains after them (Pass 3 slice 2, #909, end-to-end case).
const MULTI_CALL_ARX: &str = include_str!("../fixtures/multi_call_arx.rc");

/// #938's 32-sample signed closed-loop `pid_struct.rc` in core operators
/// (the same R-MIR), the Pass 3 peak regression of #941.
const SIGNED_PID_LOOP: &str = include_str!("../fixtures/signed_pid_loop.rc");

/// `(name, source, data-memory words, fuel)` of every #44 stdlib kernel.
const STDLIB: [(&str, &str, u32, u32); 5] = [
    ("crc32_byte", CRC32_BYTE, 4, 16),
    ("siphash_round", SIPHASH_ROUND, 0, 8),
    ("pid_struct", PID_STRUCT, 161, 31),
    ("fir_array", FIR_ARRAY, 8, 8),
    ("popcount", POPCOUNT, 0, 32),
];

const EMU_LIMIT: u64 = 200_000;

/// Two independent RFC 8439 ChaCha20 quarter rounds in one straight-line block
/// (mirroring `chacha20::rounds` column parallelism).
const DUAL_CHACHA_QR: &str = include_str!("../fixtures/dual_chacha_qr.rc");

/// Multi-stream arithmetic block with clustered heavy sub-islands (Mul, Add,
/// Shift, Logic) that Pass 3 spreads across slots while maximizing pairing.
const HEAVY_SPREAD: &str = "\
x y m0 m1 a0 a1 s0 s1 l0 l1

procedure main
  m0 += x * y;
  m1 += x * y;
  a0 += x + y;
  a1 += x - y;
  s0 ^= x << 5;
  s1 ^= y >> 3;
  l0 ^= x & y;
  l1 ^= x | y
";

/// Verify forward & backward bit-exact equality on BOTH R-MIR (`interp::run`)
/// and `recant-emu` (`recant_backend::compile` + `Compiled::run`) for every
/// start store in `starts`.
fn assert_rmir_and_emu_bijection(
    name: &str,
    orig: &Module,
    sched_mod: &Module,
    msize: u32,
    fuel: u32,
    starts: &[Vec<u32>],
) {
    let ca = wf::check(orig).unwrap_or_else(|e| panic!("{name} orig wf: {e:?}"));
    let cb = wf::check(sched_mod).unwrap_or_else(|e| panic!("{name} sched wf: {e:?}"));
    park::check(&cb).unwrap_or_else(|e| panic!("{name} sched park: {e:?}"));

    let comp_a = recant_backend::compile_mem(&ca, msize)
        .unwrap_or_else(|e| panic!("{name} orig compile: {e}"));
    let comp_b = recant_backend::compile_mem(&cb, msize)
        .unwrap_or_else(|e| panic!("{name} sched compile: {e}"));
    let fwd_dir = comp_a.program.machine.dir;
    let back_dir = fwd_dir.flip();

    for st in starts {
        let s0 = State::flat(orig.vars.len(), st).expect("flat state");
        let rmir_a = run_state(&ca, Dir::Forward, fuel, fuel, s0.clone());
        let rmir_b = run_state(&cb, Dir::Forward, fuel, fuel, s0);
        assert_eq!(rmir_a, rmir_b, "{name}: R-MIR forward mismatch on {st:x?}");

        let emu_a = comp_a.run(comp_a.load(st, fwd_dir), EMU_LIMIT);
        let emu_b = comp_b.run(comp_b.load(st, fwd_dir), EMU_LIMIT);
        assert_eq!(emu_a, emu_b, "{name}: emu forward mismatch on {st:x?}");

        if let Ok(end_state) = rmir_a {
            let end_words = end_state.words();
            assert_eq!(
                emu_b,
                Outcome::Done(end_words.clone()),
                "{name}: R-MIR vs emu forward mismatch on {st:x?}"
            );
            // Backward bijection on R-MIR.
            let back_rmir = run_state(&cb, Dir::Backward, fuel, fuel, end_state)
                .unwrap_or_else(|e| panic!("{name}: R-MIR backward stopped {e}"));
            assert_eq!(
                back_rmir.words(),
                *st,
                "{name}: R-MIR backward did not invert {st:x?}"
            );
            // Backward bijection on recant-emu.
            let emu_back_a = comp_a.run(comp_a.load(&end_words, back_dir), EMU_LIMIT);
            let emu_back_b = comp_b.run(comp_b.load(&end_words, back_dir), EMU_LIMIT);
            assert_eq!(emu_back_a, emu_back_b, "{name}: emu backward mismatch");
            assert_eq!(
                emu_back_b,
                Outcome::Done(st.clone()),
                "{name}: emu backward did not invert {st:x?}"
            );
        }
    }
}

#[test]
fn real_examples_schedule_safely_with_forward_and_backward_rmir_and_emu_parity() {
    let cases: [(&str, &str, u32, u32); 8] = [
        ("chacha_quarter_round.rc", CHACHA_QR, 0, 8),
        ("linear_layer.rc", LINEAR_LAYER, 0, 8),
        ("dot_product.rc", DOT_PRODUCT, 0, 8),
        ("expressions.rc", EXPRESSIONS, 0, 8),
        ("scoped/chacha_qr_proc.rc", CHACHA_QR_PROC, 0, 8),
        ("scoped/arx_hash.rc", ARX_HASH, 0, 16),
        ("scoped/array_mix_proc.rc", ARRAY_MIX, 8, 16),
        ("memory/park_wake.rc", PARK_WAKE, 0, 8),
    ];

    for (name, src, msize, fuel) in cases {
        let orig = lowered(src);
        let (out, rep) = schedule(&orig);
        // Deterministic & idempotent.
        let (out_again, rep_again) = schedule(&orig);
        assert_eq!(out, out_again, "{name}: non-deterministic schedule");
        assert_eq!(rep, rep_again, "{name}: non-deterministic report");
        let (idem, idem_rep) = schedule(&out);
        assert_eq!(idem_rep.blocks_changed, 0, "{name}: not idempotent");
        assert_eq!(idem, out, "{name}: second pass mutated module");

        assert!(
            rep.pairs_after >= rep.pairs_before,
            "{name}: pairs regressed: {rep:?}"
        );
        assert!(
            rep.clean_pairs_after >= rep.clean_pairs_before,
            "{name}: clean pairs regressed: {rep:?}"
        );
        for blk in &rep.blocks {
            if blk.changed {
                assert!(
                    blk.after.is_better_than(blk.before),
                    "{name} {} b{}: changed without strict improvement",
                    blk.proc,
                    blk.block
                );
            }
        }

        let runs = recant_syntax::runs::runs(src).unwrap_or_else(|e| panic!("{name}: {e}"));
        let starts: Vec<Vec<u32>> = runs
            .into_iter()
            .filter(|r| matches!(r.want, recant_syntax::runs::Outcome::Ok(_)))
            .map(|r| r.start)
            .collect();
        assert!(!starts.is_empty(), "{name}: expected run vectors");
        assert_rmir_and_emu_bijection(name, &orig, &out, msize, fuel, &starts);
    }

    // `expressions.rc` has 6 independent output streams so Pass 3 strictly improves it.
    let expr_orig = lowered(EXPRESSIONS);
    let (expr_out, expr_rep) = schedule(&expr_orig);
    assert!(
        expr_rep.blocks_changed > 0 && expr_out != expr_orig,
        "expected expressions.rc to be reordered: {expr_rep:?}"
    );
}

#[test]
fn lifted_crc_kernels_and_dual_chacha_achieve_measurable_pairing_and_capacitance_gains() {
    // 1. Lifted CRC-32 bit step (`pebble_fixtures::step(POLY)`).
    let step_orig = recant_mir::parse::parse(&step(POLY)).expect("parses step");
    let (step_sched, step_rep) = schedule(&step_orig);
    assert!(
        step_rep.blocks_changed > 0,
        "expected CRC step to improve: {step_rep:?}"
    );
    assert!(
        step_rep.pairs_after >= step_rep.pairs_before
            && step_rep.peak_load_after <= step_rep.peak_load_before,
        "CRC step regressed: {step_rep:?}"
    );
    let step_starts = vec![
        vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0x1234_5678, 0xa5, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![0xffff_ffff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0],
    ];
    assert_rmir_and_emu_bijection("crc-step", &step_orig, &step_sched, 0, 4, &step_starts);

    // 2. Two-step lifted CRC-32 (`pebble_fixtures::two(POLY, POLY)`).
    let two_orig = recant_mir::parse::parse(&two(POLY, POLY)).expect("parses two");
    let (two_sched, two_rep) = schedule(&two_orig);
    assert!(two_rep.pairs_after >= two_rep.pairs_before, "{two_rep:?}");
    let two_starts = vec![
        vec![0, 0, 0, 0, 0],
        vec![0xdead_beef, 0, 0, 0, 42],
        vec![0x8000_0001, 0, 0, 0, u32::MAX],
    ];
    assert_rmir_and_emu_bijection("crc-two", &two_orig, &two_sched, 0, 4, &two_starts);

    // 3. Dual-lane RFC 8439 ChaCha20 quarter round: 1 pair -> 12 clean pairs!
    let chacha2_orig = lowered(DUAL_CHACHA_QR);
    let (chacha2_sched, chacha2_rep) = schedule(&chacha2_orig);
    assert_eq!(chacha2_rep.blocks_changed, 1);
    assert_eq!(chacha2_rep.clean_pairs_before, 1);
    assert_eq!(chacha2_rep.clean_pairs_after, 12);
    assert_eq!(chacha2_rep.pairs_after, 12);
    let rfc = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let want = [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb];
    let dual_start = vec![
        rfc[0], rfc[1], rfc[2], rfc[3], rfc[0], rfc[1], rfc[2], rfc[3],
    ];
    let dual_want = vec![
        want[0], want[1], want[2], want[3], want[0], want[1], want[2], want[3],
    ];
    assert_rmir_and_emu_bijection(
        "dual-chacha-qr",
        &chacha2_orig,
        &chacha2_sched,
        0,
        4,
        std::slice::from_ref(&dual_start),
    );
    let c_sched = wf::check(&chacha2_sched).expect("wf");
    assert_eq!(
        run(&c_sched, Dir::Forward, 4, 4, &dual_start),
        Ok(dual_want)
    );

    // 4. Heavy sub-island spreading: clustered Mul+Mul (peak 128) -> Mul+Logic (peak 66).
    let spread_orig = lowered(HEAVY_SPREAD);
    let (spread_sched, spread_rep) = schedule(&spread_orig);
    assert_eq!(spread_rep.blocks_changed, 1);
    assert_eq!(spread_rep.clean_pairs_after, 4);
    assert_eq!(spread_rep.peak_load_before, 128);
    assert!(
        spread_rep.peak_load_after <= 68,
        "expected Mul+Mul (128) spread to <=68, got {spread_rep:?}"
    );
    assert!(
        spread_rep.heavy_collisions_after < spread_rep.heavy_collisions_before,
        "expected fewer heavy collisions: {spread_rep:?}"
    );
    let spread_starts = vec![
        vec![0x1357_9bdf, 0x2468_ace0, 0, 0, 0, 0, 0, 0, 0, 0],
        vec![7, 11, 1, 2, 3, 4, 5, 6, 7, 8],
    ];
    assert_rmir_and_emu_bijection(
        "heavy-spread",
        &spread_orig,
        &spread_sched,
        0,
        4,
        &spread_starts,
    );
}

#[test]
fn dag_rejects_raw_war_waw_memory_flag_and_call_hazard_violations() {
    // RAW violation on `chacha_quarter_round.rc`: swapping `d ^= a` (1) before `a += b` (0).
    let chacha = lowered(CHACHA_QR);
    let c_blk = &chacha.main.blocks[0];
    let c_dag = Dag::build(c_blk, &Footprints::opaque());
    assert_eq!(c_dag.hazard_between(0, 1), Some(HazardKind::Raw));
    assert!(!c_dag.can_pair(0, 1));
    let mut bad_raw: Vec<usize> = (0..c_blk.body.len()).collect();
    bad_raw.swap(0, 1);
    let err_raw = c_dag.verify_order(&bad_raw).expect_err("RAW must fail");
    assert_eq!(err_raw.kind, Some(HazardKind::Raw));

    // WAR violation: `b ^= a` (0) reads `a`, `a += 1` (1) writes `a`.
    let war_mod = lowered("a b\nprocedure main\n  b ^= a;\n  a += 1");
    let w_dag = Dag::build(&war_mod.main.blocks[0], &Footprints::opaque());
    assert_eq!(w_dag.hazard_between(0, 1), Some(HazardKind::War));
    assert!(!w_dag.can_pair(0, 1));
    let err_war = w_dag.verify_order(&[1, 0]).expect_err("WAR must fail");
    assert_eq!(err_war.kind, Some(HazardKind::War));

    // WAW violation on `dot_product.rc` `dot`: swapping two writes to `x6`.
    let dot = lowered(DOT_PRODUCT);
    let d_dag = Dag::build(&dot.procs[0].blocks[0], &Footprints::opaque());
    assert_eq!(d_dag.hazard_between(0, 1), Some(HazardKind::Waw));
    assert!(!d_dag.can_pair(0, 1));
    assert_eq!(d_dag.nodes[0].island, Island::Mul);
    let err_waw = d_dag.verify_order(&[1, 0, 2]).expect_err("WAW must fail");
    assert_eq!(err_waw.kind, Some(HazardKind::Waw));

    // Memory ordering violation: two `Instr::Mem` accesses on disjoint regs.
    let mem_mod = lowered("a b i j\nprocedure main\n  a <=> m[i];\n  b ^= m[j]");
    let m_dag = Dag::build(&mem_mod.main.blocks[0], &Footprints::opaque());
    assert_eq!(m_dag.hazard_between(0, 1), Some(HazardKind::MemOrder));
    assert!(!m_dag.can_pair(0, 1), "two Mem ops cannot dual-issue");
    let err_mem = m_dag
        .verify_order(&[1, 0])
        .expect_err("Mem order must fail");
    assert_eq!(err_mem.kind, Some(HazardKind::MemOrder));

    // Disjoint Update + Mem CAN pair (one Mem port + one ALU lane).
    let mem_alu = lowered("a b i\nprocedure main\n  a <=> m[i];\n  b += 1");
    let ma_dag = Dag::build(&mem_alu.main.blocks[0], &Footprints::opaque());
    assert!(ma_dag.hazard_between(0, 1).is_none());
    assert!(ma_dag.can_pair(0, 1));

    // Flag barrier violation on `memory/park_wake.rc`.
    let park_mod = lowered(PARK_WAKE);
    let p_dag = Dag::build(&park_mod.main.blocks[0], &Footprints::opaque());
    assert_eq!(p_dag.hazard_between(1, 2), Some(HazardKind::FlagBarrier));
    let mut bad_flag: Vec<usize> = (0..park_mod.main.blocks[0].body.len()).collect();
    bad_flag.swap(1, 2);
    let err_flag = p_dag
        .verify_order(&bad_flag)
        .expect_err("Flag barrier must fail");
    assert_eq!(err_flag.kind, Some(HazardKind::FlagBarrier));

    // Call barrier violation on `dot_product.rc` `main` (`call dot; x7 ^= x6; uncall dot`)
    // without module context (opaque footprints).
    let call_dag = Dag::build(&dot.main.blocks[0], &Footprints::opaque());
    assert_eq!(call_dag.hazard_between(0, 1), Some(HazardKind::CallBarrier));
    let err_call = call_dag
        .verify_order(&[1, 0, 2])
        .expect_err("Call barrier must fail");
    assert_eq!(err_call.kind, Some(HazardKind::CallBarrier));
    // With exact footprints `dot` writes `x6`, which `x7 ^= x6` reads: RAW.
    let exact_dag = Dag::build(&dot.main.blocks[0], &Footprints::of(&dot));
    assert!(exact_dag.nodes[0].call_exact && !exact_dag.nodes[0].is_barrier());
    assert_eq!(exact_dag.hazard_between(0, 1), Some(HazardKind::Raw));
    assert_eq!(exact_dag.hazard_between(1, 2), Some(HazardKind::War));
    assert_eq!(exact_dag.hazard_between(0, 2), Some(HazardKind::Waw));
    let err_exact = exact_dag
        .verify_order(&[1, 0, 2])
        .expect_err("exact call RAW must fail");
    assert_eq!(err_exact.kind, Some(HazardKind::Raw));

    // Non-permutation rejected cleanly.
    assert_eq!(d_dag.verify_order(&[0, 0, 2]).unwrap_err().kind, None);
    assert_eq!(d_dag.verify_order(&[0, 1]).unwrap_err().kind, None);
}

#[test]
fn park_faulting_module_is_left_unchanged_and_default_pipeline_is_untouched() {
    // `park_stops.rc` fails `park::check`, so Pass 3 returns it unchanged.
    let bad_park = lowered(PARK_STOPS);
    assert!(park::check(&wf::check(&bad_park).expect("wf")).is_err());
    let (out, rep) = schedule(&bad_park);
    assert_eq!(rep.blocks_changed, 0);
    assert_eq!(out, bad_park);

    // Custom beam width config matches deterministic block scheduling.
    let chacha2 = lowered(DUAL_CHACHA_QR);
    let cfg = SchedConfig {
        beam_width: 8,
        max_beam_segment: 32,
        large_beam_width: 2,
    };
    let fp = Footprints::of(&chacha2);
    let (order, before, after) = schedule_block(&chacha2.main.blocks[0], &fp, &cfg);
    assert!(after.is_better_than(before));
    let dag = Dag::build(&chacha2.main.blocks[0], &fp);
    assert!(dag.verify_order(&order).is_ok());
    assert_eq!(ScheduleScore::of_order(&dag, &order), after);
    let (m_cfg, r_cfg) = schedule_with(&chacha2, &cfg);
    assert_eq!(r_cfg.blocks_changed, 1);
    assert!(wf::check(&m_cfg).is_ok());

    // Default `pipeline::optimize` stays opt-out of Pass 3 (no dual-ChaCha reordering).
    let (opt_default, _) = pipeline::optimize(&chacha2);
    assert_eq!(
        opt_default, chacha2,
        "default pipeline::optimize must not run Pass 3"
    );
}

/// Run-vector start stores of `src` whose stated outcome is a returning run.
fn ok_starts(name: &str, src: &str) -> Vec<Vec<u32>> {
    let runs = recant_syntax::runs::runs(src).unwrap_or_else(|e| panic!("{name}: {e}"));
    let starts: Vec<Vec<u32>> = runs
        .into_iter()
        .filter(|r| matches!(r.want, recant_syntax::runs::Outcome::Ok(_)))
        .map(|r| r.start)
        .collect();
    assert!(!starts.is_empty(), "{name}: expected run vectors");
    starts
}

/// Sum of per-block scores of `m` under `calls` with every block scheduled
/// in place by `schedule_block` (slice 1 = opaque, slice 2 = exact).
fn block_totals(m: &Module, calls: &Footprints) -> (usize, usize, u32, u32) {
    let cfg = SchedConfig::default();
    let (mut pairs_before, mut pairs_after) = (0usize, 0usize);
    let (mut peak_before, mut peak_after) = (0u32, 0u32);
    for p in m.procs.iter().chain([&m.main]) {
        for b in &p.blocks {
            let (order, before, after) = schedule_block(b, calls, &cfg);
            Dag::build(b, calls)
                .verify_order(&order)
                .unwrap_or_else(|e| panic!("{}: hazard in schedule: {e}", p.name));
            pairs_before += before.pairs;
            pairs_after += after.pairs;
            peak_before = peak_before.max(before.peak_load);
            peak_after = peak_after.max(after.peak_load);
        }
    }
    (pairs_before, pairs_after, peak_before, peak_after)
}

#[test]
fn stdlib_kernels_schedule_across_calls_hazard_free_with_forward_and_backward_parity() {
    for (name, src, msize, fuel) in STDLIB {
        let orig = lowered(src);
        let calls = Footprints::of(&orig);
        let (out, rep) = schedule(&orig);
        assert_eq!(
            schedule(&orig),
            (out.clone(), rep.clone()),
            "{name}: deterministic"
        );
        let (idem, idem_rep) = schedule(&out);
        assert_eq!(idem_rep.blocks_changed, 0, "{name}: not idempotent");
        assert_eq!(idem, out, "{name}: second pass mutated module");

        // Hazard-free: every scheduled block is its original permuted by a
        // topological order of the exact-footprint DAG and rethreaded, and
        // every assertion-diamond chain a topological order of its guarded
        // superblock DAG, with heads and arms unchanged.
        let cfg = SchedConfig::default();
        for (p, q) in orig
            .procs
            .iter()
            .chain([&orig.main])
            .zip(out.procs.iter().chain([&out.main]))
        {
            let members = assert_chains_hazard_free(name, p, q, &calls);
            for (bi, (a, b)) in p.blocks.iter().zip(&q.blocks).enumerate() {
                if members.contains(&bi) {
                    continue;
                }
                let mut dag = Dag::build(a, &calls);
                dag.exit = Exit::of(&orig, p, &a.tail);
                let (order, _, _) = schedule_dag(&dag, &cfg);
                dag.verify_order(&order)
                    .unwrap_or_else(|e| panic!("{name} {} b{bi}: {e}", p.name));
                assert_eq!(**b, rethread(a, &order), "{name} {} b{bi}", p.name);
            }
        }

        // Dual-issue pairs never regress against the naive in-order schedule.
        assert!(rep.pairs_after >= rep.pairs_before, "{name}: {rep:?}");
        assert!(
            rep.clean_pairs_after >= rep.clean_pairs_before,
            "{name}: {rep:?}"
        );
        assert!(
            rep.peak_load_after <= rep.peak_load_before,
            "{name}: {rep:?}"
        );

        let (s1_before, s1_after, s1_peak_b, s1_peak_a) =
            block_totals(&orig, &Footprints::opaque());
        let (s2_before, s2_after, s2_peak_b, s2_peak_a) = block_totals(&orig, &calls);
        println!(
            "pass3-s2 {name} (UNCALIBRATED [I] weights): pairs naive {} -> slice1 {} -> slice2 {}, \
             clean {} -> {}, peak slot load naive {} -> slice1 {} -> slice2 {}, blocks changed {}",
            s2_before,
            s1_after,
            s2_after,
            rep.clean_pairs_before,
            rep.clean_pairs_after,
            s2_peak_b,
            s1_peak_a,
            s2_peak_a,
            rep.blocks_changed
        );
        assert_eq!(
            (s1_before, s1_peak_b),
            (s2_before, s2_peak_b),
            "{name}: same naive baseline"
        );
        assert!(
            s2_after >= s1_after,
            "{name}: exact calls must not lose pairs"
        );
        if name == "siphash_round" {
            // `sip_round`: 4 `arx_add` calls interleaved with 10 ARX updates,
            // already paired with the calls' `ADDI r31` link fix-ups in source
            // order. Slice 1 cannot move anything across the calls; slice 2
            // keeps all 8 pairs (7 in the body, 1 with the return epilogue)
            // and lowers the slot-load variance proxy without raising the
            // ID-read peak. Slice 3 also schedules `main`'s zero-check chains.
            assert_eq!((s1_before, s1_after, s2_after), (12, 12, 12), "{name}");
            let sip_changed = rep.blocks.iter().filter(|b| b.changed);
            assert_eq!(
                sip_changed.filter(|b| b.proc == "sip_round__st").count(),
                1,
                "{name}: sip_round changes"
            );
            let blk = &orig.procs[4].blocks[0];
            let cfg = SchedConfig::default();
            let (o1, _, _) = schedule_block(blk, &Footprints::opaque(), &cfg);
            assert!(
                o1.iter().enumerate().all(|(k, &i)| k == i),
                "slice 1 leaves sip_round"
            );
            let mut dag = Dag::build(blk, &calls);
            dag.exit = Exit::of(&orig, &orig.procs[4], &blk.tail);
            assert_eq!(dag.exit, Exit::Restore, "sip_round calls");
            let (o2, before, after) = schedule_dag(&dag, &cfg);
            assert_eq!(o2, vec![0, 1, 2, 4, 5, 3, 6, 7, 8, 9, 10, 11, 12, 13]);
            assert_eq!(
                (before.pairs, after.pairs, before.peak_load, after.peak_load),
                (8, 8, 20, 20)
            );
            assert_eq!((before.peak_reads, after.peak_reads), (3, 3));
            assert_eq!((before.load_sq_sum, after.load_sq_sum), (1392, 1344));
            // #941: moving update 9 between 11 and 12 reads 4 operands in
            // one issue group (`XOR r4, r1 | XOR r2, r3`) without a pair
            // gain; leaving it last loses the pair of the trailing update
            // with the epilogue's `EXCH r31, [r30]`.
            let score = |o: &[usize]| ScheduleScore::of_order(&dag, o);
            let old = score(&[0, 1, 2, 4, 5, 3, 6, 7, 8, 10, 11, 9, 12, 13]);
            assert_eq!((old.pairs, old.peak_reads, old.load_sq_sum), (8, 4, 1320));
            assert!(!old.is_better_than(before), "reads rise without pairs");
            let last = score(&[0, 1, 2, 4, 5, 3, 6, 7, 8, 10, 11, 12, 13, 9]);
            assert_eq!((last.pairs, last.peak_reads), (7, 3));
        }

        let starts = ok_starts(name, src);
        assert_rmir_and_emu_bijection(name, &orig, &out, msize, fuel, &starts);
    }
}

/// The first call instruction position of `b`.
fn first_call(b: &recant_mir::ir::Block) -> usize {
    b.body
        .iter()
        .position(|i| matches!(i, Instr::Call { .. }))
        .expect("block has a call")
}

#[test]
fn exact_call_footprints_fall_back_to_barriers_and_keep_uncall_and_ancilla_invariants() {
    // Exact footprints on `siphash_round.rc`: `arx_add(st.v0, st.v1)` reads
    // {v0, v1} and writes {v0}; `sip_round` reads and writes all four lanes.
    let sip = lowered(SIPHASH_ROUND);
    let fp = Footprints::of(&sip);
    let arx = fp.proc(0).expect("arx_add is exact");
    assert_eq!(
        (arx.reads.as_slice(), arx.writes.as_slice()),
        (&[0, 1][..], &[0][..])
    );
    let round = fp.proc(4).expect("sip_round is exact");
    assert_eq!(round.writes, vec![0, 1, 2, 3]);
    // `call arx_add(v0, v1); v1 rotl= 5; v1 ^= v0; v0 rotl= 16; call arx_add(v2, v3)`:
    // WAR on v1, RAW on v0, WAW on v0, then the two calls stay ordered.
    let rdag = Dag::build(&sip.procs[4].blocks[0], &fp);
    assert!(rdag.nodes[0].call_exact && !rdag.nodes[0].is_barrier());
    assert_eq!(rdag.hazard_between(0, 1), Some(HazardKind::War));
    assert_eq!(rdag.hazard_between(0, 2), Some(HazardKind::Raw));
    assert_eq!(rdag.hazard_between(0, 3), Some(HazardKind::Waw));
    assert_eq!(rdag.hazard_between(0, 4), Some(HazardKind::CallOrder));
    assert_eq!(
        rdag.hazard_between(1, 4),
        None,
        "v1 rotl= 5 may cross call arx_add(v2, v3)"
    );
    assert!(!rdag.can_pair(0, 4), "calls never dual-issue");
    let err = rdag
        .verify_order(&[3, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13])
        .expect_err("moving v0 rotl= 16 above the call that writes v0 must fail");
    assert_eq!(err.kind, Some(HazardKind::Waw));

    // `uncall sip_round` (Dir::Backward) gets the same exact footprint.
    let uncall_blk = sip
        .main
        .blocks
        .iter()
        .find(|b| {
            b.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::Call {
                        dir: Dir::Backward,
                        ..
                    }
                )
            })
        })
        .expect("siphash main uncalls sip_round");
    let udag = Dag::build(uncall_blk, &fp);
    let u = first_call(uncall_blk);
    assert!(udag.nodes[u].call_exact);
    assert_eq!(udag.nodes[u].writes, round.writes);

    // Memory-bearing callee (`memory/call_memory.rc`): barrier fallback.
    let cm = lowered(CALL_MEMORY);
    let cm_fp = Footprints::of(&cm);
    assert!(cm_fp.proc(0).is_none());
    let cm_dag = Dag::build(&cm.main.blocks[0], &cm_fp);
    assert!(cm_dag.nodes[first_call(&cm.main.blocks[0])].is_barrier());

    // Flag-bearing callee (`pid_struct.rc` `pid_step` parks `gains.ki`): barrier.
    let pid = lowered(PID_STRUCT);
    let pid_fp = Footprints::of(&pid);
    assert!(pid_fp.proc(0).is_none());
    let pid_blk = pid
        .main
        .blocks
        .iter()
        .find(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
        .expect("pid main calls pid_step");
    let pid_dag = Dag::build(pid_blk, &pid_fp);
    assert_eq!(
        pid_dag.hazard_between(0, first_call(pid_blk)),
        Some(HazardKind::CallBarrier)
    );

    // Recursive callee (`fibonacci.rc` `fib`): barrier, though pure in place.
    let fib = lowered(FIBONACCI);
    assert!(recant_opt::call_ancilla::summarize(&fib)[0].pure_inplace);
    let fib_fp = Footprints::of(&fib);
    assert!(fib_fp.proc(0).is_none());
    let rec_blk = fib.procs[0]
        .blocks
        .iter()
        .find(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
        .expect("fib calls itself");
    assert!(Dag::build(rec_blk, &fib_fp).nodes[first_call(rec_blk)].is_barrier());

    // A call site that does not pass every slot in place is a barrier, even
    // for an exact callee (here `arx_add` with `v0`/`v1` arguments exchanged).
    let mut permuted = sip.procs[4].blocks[0].as_ref().clone();
    if let Instr::Call { args, .. } = &mut permuted.body[0] {
        args.swap(0, 1);
    }
    let perm_dag = Dag::build(&permuted, &fp);
    assert!(perm_dag.nodes[0].is_barrier() && !perm_dag.nodes[0].call_exact);

    // Call-site ancilla pairs (`ancilla::regions_in`) map one-to-one through
    // every schedule: no footprint writer crosses a call or an uncall.
    let mut pairs_checked = 0usize;
    for (name, src) in [
        ("dot_product", DOT_PRODUCT),
        ("arx_hash", ARX_HASH),
        ("chacha_qr_proc", CHACHA_QR_PROC),
        ("siphash_round", SIPHASH_ROUND),
        ("crc32_byte", CRC32_BYTE),
    ] {
        let m = lowered(src);
        let sums = recant_opt::call_ancilla::summarize(&m);
        let calls = Footprints::of(&m);
        let (out, _) = schedule(&m);
        let starts = ok_starts(name, src);
        let zero: Vec<u32> = (0..m.vars.len())
            .map(|s| {
                if starts.iter().all(|st| st[s] == 0) {
                    u32::MAX
                } else {
                    0
                }
            })
            .collect();
        for (p, q) in m
            .procs
            .iter()
            .chain([&m.main])
            .zip(out.procs.iter().chain([&out.main]))
        {
            for (bi, (a, b)) in p.blocks.iter().zip(&q.blocks).enumerate() {
                let entry = std::ptr::eq(p, &m.main) && bi == 0;
                let (_, before) = recant_opt::ancilla::regions_in(a, entry, &zero, &sums);
                let (_, after) = recant_opt::ancilla::regions_in(b, entry, &zero, &sums);
                let (order, _, _) = schedule_block(a, &calls, &SchedConfig::default());
                let mut inv = vec![0usize; order.len()];
                for (k, &i) in order.iter().enumerate() {
                    inv[i] = k;
                }
                let mapped: Vec<_> = before
                    .iter()
                    .map(|c| (c.proc, inv[c.call], inv[c.uncall], c.slots.clone()))
                    .collect();
                let got: Vec<_> = after
                    .iter()
                    .map(|c| (c.proc, c.call, c.uncall, c.slots.clone()))
                    .collect();
                assert_eq!(
                    mapped, got,
                    "{name} {} b{bi}: call-ancilla pairs moved",
                    p.name
                );
                pairs_checked += got.len();
            }
        }
    }
    assert!(
        pairs_checked >= 1,
        "expected a real call/uncall pair, got {pairs_checked}"
    );
}

#[test]
fn multi_call_kernel_gains_pairs_only_with_exact_call_footprints_and_keeps_parity() {
    let name = "multi_call_arx";
    let orig = lowered(MULTI_CALL_ARX);
    let calls = Footprints::of(&orig);
    let (out, rep) = schedule(&orig);
    assert_eq!(rep.blocks_changed, 1, "{name}: main is rescheduled");

    // Slice 1 (opaque calls) cannot move the chains; slice 2 interleaves them
    // with the calls' `ADDI r31` link fix-ups.
    let (s1_before, s1_after, _, _) = block_totals(&orig, &Footprints::opaque());
    let (s2_before, s2_after, s2_peak_b, s2_peak_a) = block_totals(&orig, &calls);
    println!(
        "pass3-s2 {name} (UNCALIBRATED [I] weights): pairs naive {s2_before} -> slice1 {s1_after} \
         -> slice2 {s2_after}, clean {} -> {}, peak slot load {s2_peak_b} -> {s2_peak_a}",
        rep.clean_pairs_before, rep.clean_pairs_after
    );
    assert_eq!(
        (s1_before, s1_after),
        (s2_before, s2_before),
        "slice 1 leaves {name}"
    );
    assert_eq!(
        (s2_before, s2_after),
        (3, 6),
        "{name}: slice 2 doubles the pairs"
    );
    // The module totals add the trailing update of each of the 4 `mix`
    // instances (one per call site), each paired with its return
    // epilogue's `ADDI r31` (#941), before and after.
    assert_eq!(orig.procs.len(), 4, "{name}: one `mix` per call site");
    assert_eq!((rep.pairs_before, rep.pairs_after), (7, 10));

    // Hazard-free and rethreaded: the scheduled main is its original
    // permuted by a topological order of the exact-footprint DAG.
    let main = &orig.main.blocks[0];
    let (order, _, _) = schedule_block(main, &calls, &SchedConfig::default());
    Dag::build(main, &calls)
        .verify_order(&order)
        .expect("hazard-free");
    assert_eq!(*out.main.blocks[0], rethread(main, &order));
    let mut pos = vec![0usize; order.len()];
    for (k, &i) in order.iter().enumerate() {
        pos[i] = k;
    }
    let is_call = |i: usize| matches!(main.body[i], Instr::Call { .. });
    let crossings = (0..order.len())
        .filter(|&i| !is_call(i))
        .flat_map(|i| {
            (0..order.len())
                .filter(move |&j| is_call(j))
                .map(move |j| (i, j))
        })
        .filter(|&(i, j)| (i < j) != (pos[i] < pos[j]))
        .count();
    assert!(crossings > 0, "{name}: an update crosses a call");

    // Bit-exact: each stated run vector on both modules, then forward and
    // backward R-MIR and recant-emu parity.
    let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&out).expect("wf"));
    for r in recant_syntax::runs::runs(MULTI_CALL_ARX).expect("runs") {
        let recant_syntax::runs::Outcome::Ok(want) = &r.want else {
            panic!("{name}: every run returns");
        };
        assert_eq!(run(&ca, Dir::Forward, 4, 4, &r.start).as_ref(), Ok(want));
        assert_eq!(run(&cb, Dir::Forward, 4, 4, &r.start).as_ref(), Ok(want));
        assert_eq!(run(&cb, Dir::Backward, 4, 4, want), Ok(r.start.clone()));
    }
    let starts = ok_starts(name, MULTI_CALL_ARX);
    assert_rmir_and_emu_bijection(name, &orig, &out, 0, 4, &starts);
}

/// The first value `ins` defines (scheduling and rethreading keep it).
fn first_def(ins: &Instr) -> Value {
    match ins {
        Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => *dst,
        Instr::Swap { dst, .. } => dst.0,
        Instr::Call { results, .. } => results[0],
    }
}

/// The order of `chain`'s superblock nodes (in [`guards::dag`] layout) as
/// scheduled in `q`, instructions matched by the first value they define.
fn chain_order(p: &Proc, q: &Proc, chain: &Chain, dag: &Dag) -> Vec<usize> {
    let mut at: HashMap<Value, usize> = HashMap::new();
    let mut idx = 0usize;
    for (k, &bi) in chain.members.iter().enumerate() {
        idx += usize::from(k > 0);
        for ins in &p.blocks[bi].body {
            at.insert(first_def(ins), idx);
            idx += 1;
        }
    }
    assert_eq!(idx, dag.nodes.len(), "{}: superblock layout", p.name);
    let guards: Vec<usize> = dag
        .nodes
        .iter()
        .filter(|n| n.is_guard)
        .map(|n| n.idx)
        .collect();
    let mut order = Vec::with_capacity(idx);
    for (k, &bi) in chain.members.iter().enumerate() {
        if k > 0 {
            order.push(guards[k - 1]);
        }
        order.extend(q.blocks[bi].body.iter().map(|i| at[&first_def(i)]));
    }
    order
}

/// Every chain of `p`, as scheduled in `q`, is a topological order of its
/// guarded superblock DAG with every head and arm unchanged; returns the
/// chain member blocks.
fn assert_chains_hazard_free(name: &str, p: &Proc, q: &Proc, calls: &Footprints) -> HashSet<usize> {
    let mut members = HashSet::new();
    for chain in guards::chains(p) {
        let dag = guards::dag(p, &chain, calls);
        let order = chain_order(p, q, &chain, &dag);
        dag.verify_order(&order)
            .unwrap_or_else(|e| panic!("{name} {} chain {:?}: {e}", p.name, chain.members));
        for &bi in &chain.members {
            assert_eq!(
                p.blocks[bi].head, q.blocks[bi].head,
                "{name} {} b{bi}",
                p.name
            );
        }
        for &bi in chain.arms.iter().flatten() {
            assert_eq!(p.blocks[bi], q.blocks[bi], "{name} {} arm b{bi}", p.name);
        }
        members.extend(chain.members.iter().copied());
    }
    members
}

/// Blocks Pass 3 changes in `rep` that belong to an assertion-diamond chain.
fn chain_blocks_changed(m: &Module, rep: &recant_opt::sched::SchedReport) -> usize {
    let members: HashSet<(String, usize)> = m
        .procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| {
            guards::chains(p)
                .into_iter()
                .flat_map(|c| c.members)
                .map(|b| (p.name.clone(), b))
        })
        .collect();
    rep.blocks
        .iter()
        .filter(|b| b.changed && members.contains(&(b.proc.clone(), b.block)))
        .count()
}

/// Pass 3 slice 3 (#920): every #44 stdlib kernel's assertion-only diamonds
/// (native array bounds checks, `local`/`delocal` zero checks) form chains
/// that Pass 3 schedules as guarded superblocks. `crc32_byte`, `pid_struct`
/// and `fir_array` gain modelled pairs by moving updates next to the guards'
/// entry tests and clear ops; `popcount` cannot (its only chained updates
/// sit alone between guards). Forward and backward R-MIR and `recant-emu`
/// runs stay bit-exact.
#[test]
fn assertion_diamond_chains_schedule_as_guarded_superblocks_with_parity() {
    let mut gained = Vec::new();
    for (name, src, msize, fuel) in STDLIB {
        let orig = lowered(src);
        let chains: usize = orig
            .procs
            .iter()
            .chain([&orig.main])
            .map(|p| guards::chains(p).len())
            .sum();
        assert!(
            chains > 0,
            "{name}: every stdlib kernel has assertion diamonds"
        );
        let (out, rep) = schedule(&orig);
        let changed = chain_blocks_changed(&orig, &rep);
        println!(
            "pass3-s3 {name} (UNCALIBRATED [I] weights): {chains} chains, {changed} chain blocks \
             changed of {} changed, pairs {} -> {}, clean {} -> {}, peak slot load {} -> {}",
            rep.blocks_changed,
            rep.pairs_before,
            rep.pairs_after,
            rep.clean_pairs_before,
            rep.clean_pairs_after,
            rep.peak_load_before,
            rep.peak_load_after
        );
        if changed > 0 {
            assert!(
                rep.pairs_after > rep.pairs_before,
                "{name}: pairs {} -> {}",
                rep.pairs_before,
                rep.pairs_after
            );
            gained.push(name);
        }
        assert_rmir_and_emu_bijection(name, &orig, &out, msize, fuel, &ok_starts(name, src));
    }
    assert_eq!(gained, ["crc32_byte", "pid_struct", "fir_array"]);
}

/// The chain of `p` whose last member ends the procedure.
fn end_chain(p: &Proc) -> Chain {
    guards::chains(p)
        .into_iter()
        .find(|c| {
            matches!(
                p.blocks[*c.members.last().expect("members")].tail,
                Link::Ends(_)
            )
        })
        .expect("end chain")
}

/// Pass 3 slice 3 (#920): a guard node reads exactly the slots of its exit
/// assertion and is an issue boundary; moving a write of a guarded slot
/// across its assertion (either way) or a memory access across a guard is a
/// hazard the superblock DAG refuses.
#[test]
fn guard_nodes_refuse_moving_guarded_writes_and_memory_across_assertions() {
    let crc = lowered(CRC32_BYTE);
    let calls = Footprints::of(&crc);
    let (b_slot, i_slot) = (3usize, 4usize);

    // `crc32_byte`: `st.reg ^= byte & 0xFF` | assert `b == 0` | `b ^= 0`.
    let proc = &crc.procs[0];
    let head = &guards::chains(proc)[0];
    assert_eq!(head.members, [0, 3]);
    let dag = guards::dag(proc, head, &calls);
    assert_eq!(dag.nodes.len(), 3);
    let g = &dag.nodes[1];
    assert!(g.is_guard && g.writes.is_empty() && g.island == Island::Barrier);
    assert_eq!(g.reads, [b_slot]);
    assert!(!dag.can_pair(0, 1) && !dag.can_pair(1, 2) && dag.can_pair(0, 2));
    let err = dag
        .verify_order(&[0, 2, 1])
        .expect_err("write of b hoisted above its assertion");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (1, 2, Some(HazardKind::War))
    );
    dag.verify_order(&[1, 0, 2])
        .expect("st.reg crosses the guard");
    // In source order `st.reg ^= byte & 0xFF` pairs with the guard's
    // `XORI r7, 1` entry test and `b ^= 0` with its `XORI r8, 1` clear op;
    // sinking `st.reg` after the guard puts its temporary next to that clear
    // op and keeps only one pair, so Pass 3 leaves this chain.
    assert!(g.uses_temp, "a literal assertion clears a temporary last");
    assert_eq!(ScheduleScore::of_order(&dag, &[0, 1, 2]).pairs, 2);
    assert_eq!(ScheduleScore::of_order(&dag, &[1, 0, 2]).pairs, 1);

    // `main`: `i ^= LAST_BYTE` | assert `i == 0` | `out ^= ~ctx.reg`.
    let tail = end_chain(&crc.main);
    let dag = guards::dag(&crc.main, &tail, &calls);
    assert!(dag.nodes[1].is_guard && dag.nodes[1].reads == [i_slot]);
    let err = dag
        .verify_order(&[1, 0, 2])
        .expect_err("write of i sunk below its assertion");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (0, 1, Some(HazardKind::Raw))
    );

    // `main`'s loop body: bounds check `i < 4` before `byte ^= msg[i]`.
    let body = guards::chains(&crc.main)
        .into_iter()
        .find(|c| c.members.len() > 4)
        .expect("loop body chain");
    let dag = guards::dag(&crc.main, &body, &calls);
    let mem = dag
        .nodes
        .iter()
        .position(|n| n.is_mem)
        .expect("memory access");
    let guard = mem - 1;
    assert!(dag.nodes[guard].is_guard && dag.nodes[guard].reads == [i_slot]);
    assert_eq!(dag.hazard_between(guard, mem), Some(HazardKind::GuardOrder));
    let mut order: Vec<usize> = (0..dag.nodes.len()).collect();
    order.swap(guard, mem);
    let err = dag
        .verify_order(&order)
        .expect_err("memory access hoisted above its bounds check");
    assert_eq!(err.kind, Some(HazardKind::GuardOrder));
    for (u, n) in dag.nodes.iter().enumerate().filter(|(_, n)| n.is_guard) {
        for (v, w) in dag.nodes.iter().enumerate().skip(u + 1) {
            if w.is_ordered_effect() {
                assert!(
                    dag.hazard_between(u, v).is_some(),
                    "guard {u} vs effect {v}"
                );
            }
        }
        assert!(n.preds.iter().all(|&q| q < u) && n.succs.iter().all(|&q| q > u));
    }

    // The scheduled kernel keeps both end chains and sinks `byte ^= 0` below
    // the next bounds check in each half of the loop body (no stop moves).
    let (out, _) = schedule(&crc);
    assert_eq!(out.procs[0], crc.procs[0]);
    for &bi in &tail.members {
        assert_eq!(out.main.blocks[bi], crc.main.blocks[bi]);
    }
    let sizes = |p: &Proc| -> Vec<usize> {
        body.members
            .iter()
            .map(|&b| p.blocks[b].body.len())
            .collect()
    };
    let (old, new) = (sizes(&crc.main), sizes(&out.main));
    let moved: Vec<(usize, usize)> = (0..old.len())
        .filter(|&k| old[k] != new[k])
        .map(|k| (old[k], new[k]))
        .collect();
    assert_eq!(
        moved,
        [(1, 0), (1, 2), (1, 2), (1, 0)],
        "{old:?} -> {new:?}"
    );
}

/// `chain`'s blocks of `m`'s `main` (and their diamonds' arms) as a
/// standalone `main`: first head as `begin`, last tail as `end`.
fn chain_main(m: &Module, chain: &Chain) -> Module {
    let mut blocks: Vec<_> = chain
        .members
        .iter()
        .map(|&b| (*m.main.blocks[b]).clone())
        .collect();
    blocks[0].head = Link::Ends(blocks[0].head.values().to_vec());
    let last = blocks.last_mut().expect("members");
    last.tail = Link::Ends(last.tail.values().to_vec());
    blocks.extend(
        chain
            .arms
            .iter()
            .flatten()
            .map(|&a| (*m.main.blocks[a]).clone()),
    );
    Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            name: "chain".to_string(),
            blocks: blocks.into_iter().map(Arc::new).collect(),
        },
    }
}

/// Forward and backward runs of `a` and `b` agree exactly (words or stop
/// kind) from every store in `starts`.
fn assert_same_runs(
    what: &str,
    a: &Module,
    b: &Module,
    (fuel, budget): (u32, u32),
    starts: &[Vec<u32>],
) {
    let (ca, cb) = (wf::check(a).expect("wf"), wf::check(b).expect("wf"));
    for st in starts {
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(
                run(&ca, dir, fuel, budget, st),
                run(&cb, dir, fuel, budget, st),
                "{what}: {dir:?} from {st:x?}"
            );
        }
    }
}

/// Pass 3 slice 3 (#920) regression: an R-MIR link may permute slots.
/// Swapping `i` and `byte` on the `if 1` tail of the bounds-check diamond
/// after `call crc32_byte(ctx, byte)` in `crc32_byte.rc`'s `main` (block 13)
/// keeps the module well formed and park-clean; that diamond is not
/// transparent, so the chain ends at block 13, and the scheduled module
/// stops exactly as the original (forward `SAssert` from the review's
/// input, not `SMem`), as a whole and on the original chain's extent.
#[test]
fn permuted_diamond_links_end_chains_and_keep_exact_stops() {
    let clean = lowered(CRC32_BYTE);
    let mut crc = clean.clone();
    let (i_slot, byte_slot) = (4usize, 5usize);
    let blk = Arc::make_mut(&mut crc.main.blocks[13]);
    assert!(matches!(&blk.body[..], [Instr::Call { .. }]));
    let Link::Fork(f) = &mut blk.tail else {
        panic!("block 13 ends with the `if 1` entry test");
    };
    assert_eq!(f.cond, Expr::Lit(1));
    f.values.swap(i_slot, byte_slot);
    let ca = wf::check(&crc).expect("a permuting link is well formed");
    park::check(&ca).expect("and park-clean");

    // The permuted diamond is not matched: block 13 ends its chain, and its
    // join starts a new one.
    let wide = guards::chains(&clean.main)
        .into_iter()
        .find(|c| c.members.contains(&13))
        .expect("the clean loop-body chain");
    assert_eq!(wide.members, [4, 7, 10, 13, 16, 19, 22]);
    let split = guards::chains(&crc.main);
    let c13 = split
        .iter()
        .find(|c| c.members.contains(&13))
        .expect("chain of 13");
    assert_eq!(c13.members, [4, 7, 10, 13]);
    assert!(split.iter().any(|c| c.members.first() == Some(&16)));

    let calls = Footprints::of(&crc);
    let (out, rep) = schedule(&crc);
    assert!(rep.blocks_changed > 0, "the other chains still schedule");
    let cb = wf::check(&out).expect("scheduled wf");
    park::check(&cb).expect("scheduled park");
    assert_chains_hazard_free("permuted crc32_byte", &crc.main, &out.main, &calls);
    assert_eq!(
        out.main.blocks[13], crc.main.blocks[13],
        "the permuting link is kept"
    );

    let review = vec![0, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    assert_eq!(run(&ca, Dir::Forward, 16, 16, &review), Err(Stop::Assert));
    assert_eq!(run(&cb, Dir::Forward, 16, 16, &review), Err(Stop::Assert));
    let mut starts = vec![
        review,
        vec![0, 0, 0, 0, 0, 0, 97, 98, 99, 100],
        vec![u32::MAX, 0, 0, 0, 0, 0, 49, 50, 51, 52],
        vec![0x641c_1f5c, 4, 0x9be3_e0a3, 0, 0, 0, 49, 50, 51, 52],
    ];
    let mut z: u32 = 0x9e37_79b9;
    for k in 0..12u32 {
        let mut st: Vec<u32> = (0..10)
            .map(|_| {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                z
            })
            .collect();
        st[i_slot] %= 6;
        if k % 2 == 0 {
            st[3] = 0;
            st[byte_slot] = 0;
        }
        starts.push(st);
    }
    assert_same_runs("permuted crc32_byte", &crc, &out, (16, 16), &starts);

    // The review's extracted chain (the clean chain's extent).
    let (xa, xb) = (chain_main(&crc, &wide), chain_main(&out, &wide));
    let cx = wf::check(&xa).expect("chain wf");
    let edge = vec![u32::MAX, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    assert_eq!(run(&cx, Dir::Forward, 64, 0, &edge), Err(Stop::Assert));
    for budget in [0, 16] {
        assert_same_runs("permuted chain", &xa, &xb, (64, budget), &starts);
    }

    // A permutation on a chain's last tail (block 22's loop exit test, not a
    // diamond link) leaves the chain whole; re-emission renames each value
    // to the live value of its own slot, so the permutation is kept.
    let mut tail_perm = clean.clone();
    let Link::Fork(f) = &mut Arc::make_mut(&mut tail_perm.main.blocks[22]).tail else {
        panic!("block 22 ends with the loop exit test");
    };
    f.values.swap(0, 2);
    let ct = wf::check(&tail_perm).expect("a permuting loop tail is well formed");
    park::check(&ct).expect("and park-clean");
    let chain = guards::chains(&tail_perm.main)
        .into_iter()
        .find(|c| c.members.contains(&13))
        .expect("loop-body chain");
    assert_eq!(chain.members, wide.members);
    let (tout, trep) = schedule(&tail_perm);
    assert!(
        chain
            .members
            .iter()
            .any(|&b| tout.main.blocks[b] != tail_perm.main.blocks[b]),
        "the chain still schedules: {} blocks changed",
        trep.blocks_changed
    );
    assert_chains_hazard_free(
        "tail-permuted crc32_byte",
        &tail_perm.main,
        &tout.main,
        &calls,
    );
    assert_same_runs(
        "tail-permuted crc32_byte",
        &tail_perm,
        &tout,
        (16, 16),
        &starts,
    );
    let (ya, yb) = (chain_main(&tail_perm, &chain), chain_main(&tout, &chain));
    assert_same_runs("tail-permuted chain", &ya, &yb, (64, 0), &starts);
}

/// #941: in `pid_step`'s exit chain of `signed_pid_loop.rc`, moving
/// `old_prev <=> s.prev` ahead of the `delocal err` zero check gains no pair
/// and issues `SUB r17, r11 | SWAP r13, r5`: 4 register-file operand reads
/// in one group against the original 3 (`SUB r17, r11 | XORI r16, 1`), which
/// raised the unstaggered peak tank load. Pass 3 keeps the superblock's read
/// peak, its run lines hold, and the scheduled module stays bit-exact.
#[test]
fn signed_pid_loop_exit_chain_never_raises_the_id_read_peak() {
    let name = "signed_pid_loop";
    let (msize, fuel) = (161, 32);
    let orig = lowered(SIGNED_PID_LOOP);
    let calls = Footprints::of(&orig);
    let pid = orig
        .procs
        .iter()
        .position(|p| p.name.starts_with("pid_step"));
    let p = &orig.procs[pid.expect("pid_step")];
    let chain = end_chain(p);
    let mut dag = guards::dag(p, &chain, &calls);
    let last = &p.blocks[*chain.members.last().expect("members")];
    dag.exit = Exit::of(&orig, p, &last.tail);
    assert_eq!(dag.exit, Exit::Return, "pid_step is a leaf");
    let (order, before, after) = schedule_dag(&dag, &SchedConfig::default());
    dag.verify_order(&order).expect("hazard-free");
    assert_eq!(before.peak_reads, 3, "{name}: original read peak");
    assert!(after.pairs >= before.pairs && after.peak_reads <= before.peak_reads);

    // The zero check is the last guard; the swap follows it in source order.
    let zero = dag.nodes.iter().rposition(|n| n.is_guard).expect("guard");
    let swap = dag.nodes.iter().position(|n| n.island == Island::Move);
    let swap = swap.expect("old_prev <=> s.prev");
    assert_eq!((zero + 1, dag.nodes[zero - 1].island), (swap, Island::Add));
    let at = |o: &[usize], i: usize| o.iter().position(|&k| k == i);
    assert!(
        at(&order, zero) < at(&order, swap),
        "swap stays after the check"
    );
    // The move: blind to the epilogue, it keeps the pairs and lowers the
    // island peak, so only the read bound refuses it; with the epilogue, it
    // also loses `XOR r5, r10 | ADDI r31` (the trailing update's pair).
    let mut moved: Vec<usize> = (0..dag.nodes.len()).collect();
    moved.swap(zero, swap);
    dag.verify_order(&moved)
        .expect("the swap may cross the check");
    let bad = ScheduleScore::of_order(&dag, &moved);
    assert_eq!((bad.pairs, bad.peak_reads), (before.pairs - 1, 4));
    let mut blind = dag.clone();
    blind.exit = Exit::Opaque;
    let ident: Vec<usize> = (0..dag.nodes.len()).collect();
    let (b0, b1) = (
        ScheduleScore::of_order(&blind, &ident),
        ScheduleScore::of_order(&blind, &moved),
    );
    assert_eq!((b1.pairs, b0.peak_reads, b1.peak_reads), (b0.pairs, 3, 4));
    assert!(
        b1.peak_load < b0.peak_load,
        "island weights favour the move"
    );
    assert!(!b1.is_better_than(b0), "{name}: reads rise without pairs");

    // Its run lines hold, and Pass 3 keeps forward and backward parity.
    let ca = wf::check(&orig).expect("wf");
    let runs = recant_syntax::runs::runs(SIGNED_PID_LOOP).expect("runs");
    assert_eq!(runs.len(), 3, "{name}: run lines");
    for r in &runs {
        let s0 = State::flat(orig.vars.len(), &r.start).expect("flat state");
        let end = run_state(&ca, Dir::Forward, r.fuel, r.budget, s0).expect("runs");
        let want = recant_syntax::runs::Outcome::Ok(end.words());
        assert_eq!(r.want, want, "{name}: run line");
    }
    let (out, rep) = schedule(&orig);
    assert!(rep.pairs_after > rep.pairs_before, "{name}: {rep:?}");
    let q = &out.procs[pid.expect("pid_step")];
    for &bi in &chain.members {
        let n = q.blocks[bi].body.len();
        assert_eq!(n, p.blocks[bi].body.len(), "{name}: b{bi} keeps its body");
    }
    assert_rmir_and_emu_bijection(
        name,
        &orig,
        &out,
        msize,
        fuel,
        &ok_starts(name, SIGNED_PID_LOOP),
    );
}
