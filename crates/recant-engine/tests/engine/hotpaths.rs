//! Regression tests for `recant-engine` hot-path optimizations (`ENG-1`,
//! `ENG-2`) and bug fixes (`ENG-BUG-1..3`): OOM/zero-dimension image decoding,
//! zero-column topology guards, empty-trace mean/TSV parity, incremental
//! `full_latch_count` parity across multi-segment forward/backward runs, and
//! counted-loop memo rollback parity.

use std::fmt::Write;

use crate::map_loop::{check_one_and_two, parse_rc};
use recant_engine::array::{Array, FaultKind};
use recant_engine::config::{Config, Park, SegmentBuilder, Topology};
use recant_engine::image::{MAGIC, MAGIC_V2, from_image, to_image};
use recant_engine::kernels::crc32;
use recant_engine::ledger::Mode;
use recant_engine::op::{Dir, Op, Reg};
use recant_engine::tank_trace;
use recant_mir::wf;
use recant_spice::tank_schema::tank_trace_header;

fn r(n: u8) -> Reg {
    Reg::r(n)
}

fn count_full(a: &Array) -> u64 {
    a.state().latches.iter().flatten().flatten().count() as u64
}

#[test]
fn eng_bug_1_from_image_rejects_zero_dim_and_oom_counts() {
    for bad in [
        &[MAGIC, 0, 1, 1, u32::MAX][..],
        &[MAGIC, 4 << 8, 1, 1, u32::MAX][..],
        &[MAGIC, 4, 1, 1, u32::MAX][..],
        &[MAGIC_V2, 0, 2, 1, 1, u32::MAX][..],
    ] {
        let err = from_image(bad).expect_err("zero-dim image must fail");
        assert!(err.0.contains("empty array"), "{err:?}");
    }
    for bad in [
        &[MAGIC, 1 | (1 << 8), 1, 1, u32::MAX][..],
        &[MAGIC, 2 | (2 << 8), 1, 1, 2, 0xFFFF_FFFF, 0, 0, 0][..],
        &[MAGIC, 1 | (1 << 8), u32::MAX][..],
        &[MAGIC, 1 | (1 << 8), 2, 1, 1, 0xFFFF_FFFF][..],
        &[MAGIC, 1 | (1 << 8), 0, u32::MAX][..],
        &[MAGIC, 1 | (1 << 8), 0, 2, 0xFF, 0][..],
        &[MAGIC, 1 | (1 << 8), 0, 0, u32::MAX][..],
        &[MAGIC, 1 | (1 << 8), 0, 0, 2, 0xFF, 0][..],
        &[MAGIC, 1 | (1 << 8), 0, 0, 0, u32::MAX][..],
        &[MAGIC, 1 | (1 << 8), 0, 0, 0, 2, 0xFF, 0][..],
    ] {
        let err = from_image(bad).expect_err("oversized count must fail");
        assert!(err.0.contains("truncated"), "{err:?}");
    }

    let plan = crc32::plan(&[b"abc"]).expect("maps");
    let expected = to_image(&plan.config).len() as u64;
    let a = Array::new(plan.config).expect("valid");
    assert_eq!(a.counters().config_words, expected);

    let topo = Topology { rows: 2, cols: 2 };
    let mut s0 = SegmentBuilder::new(topo.pes());
    s0.place(0, 0, Op::Neg { d: r(1) });
    let mut s1 = SegmentBuilder::new(topo.pes());
    s1.place(1, 0, Op::Xor { d: r(2), s: r(3) });
    let mut cfg = Config::new(topo);
    cfg.repeat = 3;
    cfg.segments = vec![s0.finish(2), s1.finish(1)];
    cfg.live.push((0, r(1), 5));
    cfg.consts.push((1, r(3), 9));
    cfg.tokens.push((0, Dir::E, 11));
    let want = to_image(&cfg).len() as u64;
    let a2 = Array::new(cfg).expect("valid v2");
    assert_eq!(a2.counters().config_words, want);
}

#[test]
fn eng_bug_2_topology_zero_dim_and_config_checks() {
    for topo in [
        Topology { rows: 0, cols: 0 },
        Topology { rows: 4, cols: 0 },
        Topology { rows: 0, cols: 4 },
    ] {
        for dir in Dir::ALL {
            assert_eq!(topo.neighbour(0, dir), None);
            assert_eq!(topo.port(0, dir), None);
        }
        assert_eq!(topo.first_port(0), None);
    }
    assert_eq!(Topology::DEFAULT.neighbour(16, Dir::N), None);
    assert_eq!(Topology::DEFAULT.port(16, Dir::S), None);
    assert_eq!(Topology::DEFAULT.first_port(16), None);

    let topo = Topology { rows: 2, cols: 2 };
    let mut seg = SegmentBuilder::new(topo.pes());
    seg.place(0, 0, Op::Nop);
    seg.place(0, 1, Op::Xor { d: r(1), s: r(2) });
    let mut cfg = Config::new(topo);
    cfg.segments.push(seg.finish(1));
    cfg.live.push((0, r(3), 7));
    cfg.consts.push((0, r(2), 11));
    cfg.check().expect("valid");

    let flags = cfg.park_flags(0);
    assert_eq!(flags[0], Park::NullZero);
    assert_eq!(flags[1], Park::Live);
    assert_eq!(flags[2], Park::Peak);
    assert_eq!(flags[3], Park::Live);
    assert_eq!(flags[4], Park::NullZero);

    let mut dup_init = cfg.clone();
    dup_init.live.push((0, r(2), 1));
    assert!(dup_init.check().is_err());

    let mut dup_tok = cfg.clone();
    dup_tok.tokens.push((0, Dir::E, 1));
    dup_tok.tokens.push((0, Dir::E, 2));
    assert!(dup_tok.check().is_err());

    let mut write_const = Config::new(topo);
    let mut bad_seg = SegmentBuilder::new(topo.pes());
    bad_seg.place(0, 0, Op::Neg { d: r(2) });
    write_const.segments.push(bad_seg.finish(1));
    write_const.consts.push((0, r(2), 9));
    assert!(write_const.check().is_err());
}

#[test]
#[should_panic(expected = "zero columns")]
fn eng_bug_2_topology_pos_zero_cols_panics() {
    let _ = Topology { rows: 4, cols: 0 }.pos(0);
}

#[test]
fn eng_bug_3_empty_trace_mean_f_and_tsv_parity() {
    let empty = Config::new(Topology::DEFAULT);
    for mode in Mode::ALL {
        let trace = tank_trace::rows(&empty, mode).expect("empty trace");
        assert!(trace.rows.is_empty());
        assert_eq!(trace.mean_f(), 0.0);
        assert!(!trace.mean_f().is_nan());
        assert_eq!(trace.tsv(), format!("{}\n", tank_trace_header()));
    }

    let plan = crc32::plan(&[b"hi"]).expect("maps");
    for mode in Mode::ALL {
        let trace = tank_trace::rows(&plan.config, mode).expect("trace");
        assert!(trace.mean_f() > 0.0 && trace.mean_f().is_finite());
        let mut want = tank_trace_header() + "\n";
        for row in &trace.rows {
            let phases: Vec<String> = row.op_stages.iter().map(|x| format!("{x}")).collect();
            let _ = writeln!(
                want,
                "{}\t{}\t{}\t{:e}\t{:e}\t{:e}",
                row.cycle,
                phases.join("\t"),
                row.hold_stages,
                row.data_f,
                row.ballast_f,
                row.enable_j
            );
        }
        assert_eq!(trace.tsv(), want);
    }
}

#[test]
fn full_latch_count_incremental_parity_forward_backward_and_fault() {
    let topo = Topology { rows: 2, cols: 2 };
    let mut s0 = SegmentBuilder::new(topo.pes());
    s0.place(
        1,
        0,
        Op::Recv {
            d: r(1),
            dir: Dir::W,
        },
    );
    s0.place(
        0,
        0,
        Op::Recv {
            d: r(2),
            dir: Dir::N,
        },
    );
    s0.place(
        0,
        1,
        Op::Send {
            dir: Dir::E,
            s: r(2),
        },
    );
    s0.place(
        1,
        1,
        Op::Send {
            dir: Dir::N,
            s: r(1),
        },
    );
    s0.pad_to(3);
    s0.place(0, 3, Op::Xor { d: r(3), s: r(4) });

    let mut s1 = SegmentBuilder::new(topo.pes());
    s1.place(
        0,
        0,
        Op::Send {
            dir: Dir::S,
            s: r(3),
        },
    );
    s1.place(
        2,
        1,
        Op::Recv {
            d: r(1),
            dir: Dir::N,
        },
    );
    s1.place(
        2,
        2,
        Op::Send {
            dir: Dir::W,
            s: r(1),
        },
    );

    let mut cfg = Config::new(topo);
    cfg.repeat = 2;
    cfg.segments = vec![s0.finish(2), s1.finish(1)];
    cfg.consts.push((0, r(4), 5));
    cfg.tokens.push((0, Dir::E, 100));

    let mut arr = Array::new(cfg).expect("valid");
    let port_in = topo.port(0, Dir::N).expect("north port");
    arr.push(port_in, &[10, 20, 30, 40]);
    let initial = arr.state().clone();

    let mut want_fwd = 0u64;
    let mut cycles = 0u64;
    while arr.step().expect("step") {
        cycles += 1;
        want_fwd += count_full(&arr);
        assert_eq!(arr.counters().forward.latch_word_cycles, want_fwd);
    }
    assert_eq!(cycles, 22);
    assert!(arr.done());

    let mut want_bwd = 0u64;
    while arr.state().cycle > 0 {
        want_bwd += count_full(&arr);
        assert!(arr.step_back().expect("step_back"));
        assert_eq!(arr.counters().backward.latch_word_cycles, want_bwd);
    }
    assert!(!arr.step_back().expect("at zero"));
    assert_eq!(arr.state(), &initial);
    assert_eq!(arr.counters().backward, arr.counters().forward);

    let mut fault_seg = SegmentBuilder::new(topo.pes());
    fault_seg.place(
        0,
        0,
        Op::Send {
            dir: Dir::E,
            s: r(1),
        },
    );
    let mut fault_cfg = Config::new(topo);
    fault_cfg.segments.push(fault_seg.finish(1));
    fault_cfg.tokens.push((0, Dir::E, 7));
    let mut fault_arr = Array::new(fault_cfg).expect("valid");
    let before = fault_arr.state().clone();
    let fault = fault_arr.step().expect_err("full latch faults");
    assert_eq!(fault.kind, FaultKind::LatchFull);
    assert_eq!(fault_arr.state(), &before);
    assert_eq!(fault_arr.counters().forward.latch_word_cycles, 0);
}

#[test]
fn memo_rollback_parity_on_converged_narrowing_and_nested_loops() {
    let lanes = vec![
        vec![vec![10, 3], vec![0, 5], vec![1, 2]],
        vec![vec![77, 1], vec![4, 9], vec![0, 0]],
    ];
    let converged_src = "\
x y
procedure mix
  x ^= 4951;
  y += x
procedure main
  for i = 0 to 2 do
    call mix
  rof";
    let converged = parse_rc(converged_src);
    let c1 = wf::check(&converged).expect("wf");
    let g1 = |s: &[u32]| {
        let (mut x, mut y) = (s[0], s[1]);
        for _ in 0..3 {
            x ^= 4951;
            y = y.wrapping_add(x);
        }
        Some(vec![x, y, 0])
    };
    check_one_and_two("memo_converged", &c1, &[0, 1], &lanes, &g1);

    let one_lanes = vec![vec![vec![10], vec![0]], vec![vec![u32::MAX], vec![42]]];
    let narrowing_src = "\
x a b
procedure step_ab
  x ^= 9320;
  b += a;
  a += 1
procedure main
  for i = 0 to 2 do
    call step_ab
  rof";
    let narrowing = parse_rc(narrowing_src);
    let c2 = wf::check(&narrowing).expect("wf");
    let g2 = |s: &[u32]| Some(vec![s[0] ^ 9320, 3, 3, 0]);
    check_one_and_two("memo_narrowing", &c2, &[0], &one_lanes, &g2);

    let nested_src = "\
x a
procedure bump
  x += a + 1
procedure main
  for i = 0 to 2 do
    for j = 0 to 1 do
      call bump
    rof;
    a += 1
  rof";
    let nested = parse_rc(nested_src);
    let c3 = wf::check(&nested).expect("wf");
    let g3 = |s: &[u32]| Some(vec![s[0].wrapping_add(12), 3, 0, 0]);
    check_one_and_two("memo_nested", &c3, &[0], &one_lanes, &g3);
}
