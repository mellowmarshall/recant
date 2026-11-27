//! Pass 3, slice 1 (issues #879, #27, #36): intra-block reversible R-MIR DAG
//! scheduler tests on real examples, lifted CRC-32 kernels, dual-lane ChaCha20
//! quarter rounds, forward & backward R-MIR and `recant-emu` bit-exact parity,
//! heavy sub-island capacitance spreading, and negative dependence-hazard
//! safety checks.

use crate::pebble_fixtures::{DOT_PRODUCT, lowered, step, two};
use recant_backend::exec::Outcome;
use recant_mir::interp::{State, run, run_state};
use recant_mir::ir::{Dir, Module};
use recant_mir::{park, wf};
use recant_opt::pipeline;
use recant_opt::sched::dag::{Dag, HazardKind, Island};
use recant_opt::sched::{SchedConfig, ScheduleScore, schedule, schedule_block, schedule_with};
use recant_workloads::crc32::POLY;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const CHACHA_QR_PROC: &str =
    include_str!("../../../../spec/lang/examples/scoped/chacha_qr_proc.rc");
const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");
const ARRAY_MIX: &str = include_str!("../../../../spec/lang/examples/scoped/array_mix_proc.rc");
const PARK_WAKE: &str = include_str!("../../../../spec/lang/examples/memory/park_wake.rc");
const PARK_STOPS: &str = include_str!("../../../../spec/lang/examples/memory/park_stops.rc");

const EMU_LIMIT: u64 = 200_000;

/// Two independent RFC 8439 ChaCha20 quarter rounds in one straight-line block
/// (mirroring `chacha20::rounds` column parallelism).
const DUAL_CHACHA_QR: &str = "\
a0 b0 c0 d0 a1 b1 c1 d1

procedure main
  a0 += b0; d0 ^= a0; d0 rotl= 16;
  c0 += d0; b0 ^= c0; b0 rotl= 12;
  a0 += b0; d0 ^= a0; d0 rotl= 8;
  c0 += d0; b0 ^= c0; b0 rotl= 7;
  a1 += b1; d1 ^= a1; d1 rotl= 16;
  c1 += d1; b1 ^= c1; b1 rotl= 12;
  a1 += b1; d1 ^= a1; d1 rotl= 8;
  c1 += d1; b1 ^= c1; b1 rotl= 7
";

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
    let c_dag = Dag::build(c_blk);
    assert_eq!(c_dag.hazard_between(0, 1), Some(HazardKind::Raw));
    assert!(!c_dag.can_pair(0, 1));
    let mut bad_raw: Vec<usize> = (0..c_blk.body.len()).collect();
    bad_raw.swap(0, 1);
    let err_raw = c_dag.verify_order(&bad_raw).expect_err("RAW must fail");
    assert_eq!(err_raw.kind, Some(HazardKind::Raw));

    // WAR violation: `b ^= a` (0) reads `a`, `a += 1` (1) writes `a`.
    let war_mod = lowered("a b\nprocedure main\n  b ^= a;\n  a += 1");
    let w_dag = Dag::build(&war_mod.main.blocks[0]);
    assert_eq!(w_dag.hazard_between(0, 1), Some(HazardKind::War));
    assert!(!w_dag.can_pair(0, 1));
    let err_war = w_dag.verify_order(&[1, 0]).expect_err("WAR must fail");
    assert_eq!(err_war.kind, Some(HazardKind::War));

    // WAW violation on `dot_product.rc` `dot`: swapping two writes to `x6`.
    let dot = lowered(DOT_PRODUCT);
    let d_dag = Dag::build(&dot.procs[0].blocks[0]);
    assert_eq!(d_dag.hazard_between(0, 1), Some(HazardKind::Waw));
    assert!(!d_dag.can_pair(0, 1));
    assert_eq!(d_dag.nodes[0].island, Island::Mul);
    let err_waw = d_dag.verify_order(&[1, 0, 2]).expect_err("WAW must fail");
    assert_eq!(err_waw.kind, Some(HazardKind::Waw));

    // Memory ordering violation: two `Instr::Mem` accesses on disjoint regs.
    let mem_mod = lowered("a b i j\nprocedure main\n  a <=> m[i];\n  b ^= m[j]");
    let m_dag = Dag::build(&mem_mod.main.blocks[0]);
    assert_eq!(m_dag.hazard_between(0, 1), Some(HazardKind::MemOrder));
    assert!(!m_dag.can_pair(0, 1), "two Mem ops cannot dual-issue");
    let err_mem = m_dag
        .verify_order(&[1, 0])
        .expect_err("Mem order must fail");
    assert_eq!(err_mem.kind, Some(HazardKind::MemOrder));

    // Disjoint Update + Mem CAN pair (one Mem port + one ALU lane).
    let mem_alu = lowered("a b i\nprocedure main\n  a <=> m[i];\n  b += 1");
    let ma_dag = Dag::build(&mem_alu.main.blocks[0]);
    assert!(ma_dag.hazard_between(0, 1).is_none());
    assert!(ma_dag.can_pair(0, 1));

    // Flag barrier violation on `memory/park_wake.rc`.
    let park_mod = lowered(PARK_WAKE);
    let p_dag = Dag::build(&park_mod.main.blocks[0]);
    assert_eq!(p_dag.hazard_between(1, 2), Some(HazardKind::FlagBarrier));
    let mut bad_flag: Vec<usize> = (0..park_mod.main.blocks[0].body.len()).collect();
    bad_flag.swap(1, 2);
    let err_flag = p_dag
        .verify_order(&bad_flag)
        .expect_err("Flag barrier must fail");
    assert_eq!(err_flag.kind, Some(HazardKind::FlagBarrier));

    // Call barrier violation on `dot_product.rc` `main` (`call dot; x7 ^= x6; uncall dot`).
    let call_dag = Dag::build(&dot.main.blocks[0]);
    assert_eq!(call_dag.hazard_between(0, 1), Some(HazardKind::CallBarrier));
    let err_call = call_dag
        .verify_order(&[1, 0, 2])
        .expect_err("Call barrier must fail");
    assert_eq!(err_call.kind, Some(HazardKind::CallBarrier));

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
    let (order, before, after) = schedule_block(&chacha2.main.blocks[0], &cfg);
    assert!(after.is_better_than(before));
    let dag = Dag::build(&chacha2.main.blocks[0]);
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
