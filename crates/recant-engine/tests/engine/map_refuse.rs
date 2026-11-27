//! The automatic mapper (slices 1 to 5) refuses real programs outside
//! its subset with the exact reason, and refuses lane, record and
//! cluster shapes it does not place.

use crate::map::{example, lifted};
use crate::map_loop::parse_rc;
use crate::map_mem::{check_one_and_two_mem, verify_mem};
use recant_engine::map::{MAX_LANES, MAX_SITES, MapError, Unsupported, map, map_mem, map_on};
use recant_engine::op::{Dir as EDir, Op};
use recant_lift::Lifted;
use recant_mir::wf;

/// Map example `name` with one record of zeros on one lane.
fn refusal(name: &str) -> MapError {
    let (_, m) = example(name);
    let c = wf::check(&m).expect("well formed");
    let recv: Vec<usize> = (0..m.vars.len()).collect();
    let lanes = vec![vec![vec![0; recv.len()]]];
    map(&c, &recv, &lanes).expect_err(name)
}

fn control(proc: &str) -> MapError {
    MapError::Control { proc: proc.into() }
}

fn assert(proc: &str) -> MapError {
    MapError::Assert { proc: proc.into() }
}

#[test]
fn loops_are_refused() {
    assert_eq!(refusal("sum_loop"), control("main"));
    assert_eq!(refusal("nested_loops"), control("main"));
    // r's else arm is a loop
    assert_eq!(refusal("rec_in_loop"), control("r"));
}

#[test]
fn ifs_whose_assertion_is_not_their_condition_are_refused() {
    // if n == 0 ... fi x1 == x2: refused before the arm's recursive call
    assert_eq!(refusal("fibonacci"), assert("fib"));
    // if x0 == 0 ... fi x1 == 1: refused before the arm's call
    assert_eq!(refusal("assert_call"), assert("main"));
    // if a == 0 ... fi b == 0: refused before the arm's burn
    assert_eq!(refusal("memory/burn"), assert("main"));
}

#[test]
fn memory_and_park_flags_are_refused() {
    assert_eq!(
        refusal("memory/memory_xor"),
        MapError::Unsupported(Unsupported::Memory)
    );
    assert_eq!(
        refusal("memory/park_wake"),
        MapError::Unsupported(Unsupported::Park)
    );
    // if p == 1 then park x ... fi p == 1: the park in a mapped arm
    assert_eq!(
        refusal("memory/parked_bounds"),
        MapError::Unsupported(Unsupported::Park)
    );
}

#[test]
fn shapes_outside_the_lanes_are_refused() {
    let (_, m) = example("chacha_quarter_round");
    let c = wf::check(&m).expect("well formed");
    let recv = [0, 1, 2, 3];
    let rec = vec![1, 2, 3, 4];
    let shape = |lanes: &[Vec<Vec<u32>>], recv: &[usize]| {
        matches!(map(&c, recv, lanes), Err(MapError::Shape(_)))
    };
    assert!(shape(&[], &recv), "no lane");
    assert!(
        shape(&vec![vec![rec.clone()]; MAX_LANES + 1], &recv),
        "13 lanes"
    );
    assert!(shape(&[vec![]], &recv), "no record");
    assert!(
        shape(&[vec![rec.clone()], vec![rec.clone(), rec.clone()]], &recv),
        "unequal records"
    );
    assert!(shape(&[vec![vec![1, 2, 3]]], &recv), "a short record");
    assert!(
        shape(&[vec![rec.clone()]], &[1, 0, 2, 3]),
        "recv out of order"
    );
    assert!(
        shape(&[vec![rec.clone()]], &[0, 1, 2, 4]),
        "recv past the store"
    );
    assert!(map(&c, &recv, &vec![vec![rec]; MAX_LANES]).is_ok());
}

#[test]
fn a_kernel_with_more_registers_than_a_pe_has_is_refused() {
    let l = lifted("kernels::q16::wrap_angle");
    let c = l.checked().expect("well formed");
    let r = map(&c, &[0], &[vec![vec![0x0003_243f]]]).map(|m| m.vars);
    assert_eq!(
        r,
        Err(MapError::Registers {
            vars: 198,
            consts: 7,
            temps: 2
        }),
        "the lifted 64-bit division needs 198 variables (slice 3's disjoint `|` split needs 2 temporaries, not 4); no cluster of 2 to 4 PEs fits it, so the one-PE refusal stands"
    );
}

/// Map the lifted kernel `l` with its inputs received, one record of
/// `0x9e37_79b9` (cut to the widths).
fn lifted_refusal(l: &Lifted) -> MapError {
    lifted_on(l, None)
}

/// [`lifted_refusal`] with `map` (`None`) or on `k` sites.
fn lifted_on(l: &Lifted, k: Option<usize>) -> MapError {
    let c = l.checked().expect("well formed");
    let recv: Vec<usize> = (0..l.inputs.len()).collect();
    let rec = l.store(&vec![0x9e37_79b9; recv.len()])[..recv.len()].to_vec();
    let lanes = [vec![rec]];
    match k {
        None => map(&c, &recv, &lanes),
        Some(k) => map_on(&c, &recv, &lanes, k),
    }
    .expect_err("refused")
}

/// A lifted function of the fixture `ir`, by its Rust path.
fn lift(ir: &str, name: &str) -> Lifted {
    recant_lift::lift(ir, name).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
const GAPS: &str = include_str!("../../../recant-lift-kernels/ir32/gaps.ll");

#[test]
fn lifted_loops_are_refused() {
    // loops the lifter keeps, and an unrolled loop whose copies stay
    // blocks (its `if`s now map; `map_if.rs` maps `ops_branches` and
    // `nlz`)
    let cases = [
        lifted("kernels::ops_loops"),
        lift(SUITE, "suite::arith::gcd"),
        lift(GAPS, "gaps::ops_const_loop"),
    ];
    for l in &cases {
        assert_eq!(lifted_refusal(l), control("main"));
    }
}

#[test]
fn lifted_kernels_past_the_registers_are_refused() {
    // `isqrt` and `icbrt` map on 3 PEs (`map_spread.rs`), not on one. The 32-bit
    // and 16-bit run-time divisions: 35 distinct literals, and on 2 to 4
    // PEs a site still needs 33 to 35 of them
    let isqrt = lift(SUITE, "suite::arith::isqrt");
    let one = MapError::Registers {
        vars: 47,
        consts: 17,
        temps: 3,
    };
    assert_eq!(lifted_on(&isqrt, Some(1)), one, "isqrt on one PE");
    let icbrt = lift(SUITE, "suite::arith::icbrt");
    let one = MapError::Registers {
        vars: 51,
        consts: 13,
        temps: 5,
    };
    assert_eq!(lifted_on(&icbrt, Some(1)), one, "icbrt on one PE");
    let divide = lift(GAPS, "gaps::ops_divide");
    assert_eq!(
        lifted_refusal(&divide),
        MapError::Registers {
            vars: 14,
            consts: 35,
            temps: 3
        }
    );
}

#[test]
fn cluster_shapes_outside_the_ring_are_refused() {
    let (_, m) = example("chacha_quarter_round");
    let c = wf::check(&m).expect("well formed");
    let recv = [0, 1, 2, 3];
    let lanes = |n: usize| vec![vec![vec![1, 2, 3, 4]]; n];
    let shape =
        |n: usize, k: usize| matches!(map_on(&c, &recv, &lanes(n), k), Err(MapError::Shape(_)));
    assert!(shape(1, 0), "no site");
    assert!(shape(1, MAX_SITES + 1), "13 sites");
    // 12 ring PEs: at most 6 lanes of 2, 3 of 4, 1 of 12
    assert!(shape(7, 2) && shape(4, 4) && shape(2, 12), "too many lanes");
    assert!(map_on(&c, &recv, &lanes(6), 2).is_ok());
    assert!(map_on(&c, &recv, &lanes(3), 4).is_ok());
}

#[test]
fn msize_zero_preserves_pre_slice9_clean_record_width_and_refusals() {
    // Issue #886: at msize == 0, `clean::kept` must not strip literal-zero
    // updates before checking mirrored steps, keeping identical `Config`,
    // `sent` record width (both `x` and `y`), and `SEND` schedule for `map` /
    // `map_on` / `map_mem(..., 0)` / `map_mem_on(..., 0, ...)`.
    let noop = parse_rc("x y\nprocedure main\n  y += 0;\n  x ^= y;\n  x ^= y");
    let c = wf::check(&noop).expect("wf");
    let lanes = [
        vec![vec![0], vec![7], vec![0x1234_5678]],
        vec![vec![u32::MAX], vec![42], vec![1]],
    ];
    let golden = |s: &[u32]| Some(vec![0, s[1]]);
    let ((m1, _), (m2, _)) =
        check_one_and_two_mem("msize0_noop_clean", &c, 0, &[1], &lanes, &golden);
    let m0 = map(&c, &[1], &lanes).expect("map");
    let m0_k2 = map_on(&c, &[1], &lanes, 2).expect("map_on 2");
    assert_eq!(m0.plan.config, m1.plan.config, "map == map_mem(_, 0)");
    assert_eq!(m0.sent, m1.sent, "map sent == map_mem(_, 0) sent");
    assert_eq!(m0.iteration, m1.iteration, "map iteration == map_mem(_, 0)");
    assert_eq!(
        m0_k2.plan.config, m2.plan.config,
        "map_on == map_mem_on(_, 0)"
    );
    assert_eq!(m0_k2.sent, m2.sent, "map_on sent == map_mem_on(_, 0) sent");
    assert_eq!(
        m0_k2.iteration, m2.iteration,
        "map_on iteration == map_mem_on(_, 0)"
    );
    assert_eq!(m0.sent, vec![0, 1], "both x and y sent at msize == 0");
    let sends: Vec<(usize, Op)> = m0
        .iteration
        .iter()
        .enumerate()
        .filter_map(|(i, &op)| matches!(op, Op::Send { .. }).then_some((i, op)))
        .collect();
    assert_eq!(
        sends,
        vec![
            (
                3,
                Op::Send {
                    dir: EDir::N,
                    s: m0.home[0].1,
                }
            ),
            (
                4,
                Op::Send {
                    dir: EDir::N,
                    s: m0.home[1].1,
                }
            ),
        ],
        "SEND schedule emits x then y at slots 3 and 4"
    );
    assert_eq!(m0.iteration.len(), 5, "exact pre-Slice-9 slot count");
    // Contrast: at msize > 0, literal-zero stripping recognizes `x ^= y; x ^= y`.
    let m_mem = map_mem(&c, 1, &[1], &lanes).expect("map_mem 1");
    assert_eq!(
        m_mem.sent,
        vec![1],
        "msize > 0 keeps clean x and m[0] in PE"
    );
    assert_eq!(
        m_mem.iteration.get(3),
        Some(&Op::Send {
            dir: EDir::N,
            s: m_mem.home[1].1,
        }),
        "msize > 0 sends only y at slot 3"
    );
    assert_eq!(m_mem.iteration.len(), 4);
    verify_mem(
        "msize1_noop_clean",
        &c,
        1,
        &[1],
        &lanes,
        &|s| Some(vec![0, s[1], 0]),
        m_mem,
    );

    // Counted-loop `prove_zero` also preserves pre-Slice-9 clean-cell width at msize == 0.
    let loop_noop = parse_rc(
        "x y\nprocedure main\n  for i = 0 to 1 do\n    x ^= y;\n    x ^= y;\n    y += 0\n  rof",
    );
    let clp = wf::check(&loop_noop).expect("wf");
    let lp0 = map(&clp, &[1], &lanes).expect("map loop");
    let lp1 = map_mem(&clp, 0, &[1], &lanes).expect("map_mem 0 loop");
    assert_eq!(lp0.plan.config, lp1.plan.config);
    assert_eq!(lp0.sent, vec![0, 1]);
    verify_mem(
        "msize0_loop_noop",
        &clp,
        0,
        &[1],
        &lanes,
        &|s| Some(vec![0, s[1], 0]),
        lp1,
    );

    // Nested `if` mirroring also preserves exact pre-Slice-9 steps at msize == 0.
    let nested = parse_rc(
        "c x y\nprocedure main\n  if c then y += 0; x ^= y else skip fi c;\n  if c then x ^= y else skip fi c",
    );
    let cn = wf::check(&nested).expect("wf");
    let nlanes = [
        vec![vec![1, 7], vec![0, 9]],
        vec![vec![2, u32::MAX], vec![0, 0]],
    ];
    let n0 = map(&cn, &[0, 2], &nlanes).expect("map nested");
    let n1 = map_mem(&cn, 0, &[0, 2], &nlanes).expect("map_mem 0 nested");
    assert_eq!(n0.plan.config, n1.plan.config);
    assert_eq!(n0.sent, vec![0, 1, 2]);
    verify_mem(
        "msize0_nested_if_noop",
        &cn,
        0,
        &[0, 2],
        &nlanes,
        &|s| Some(vec![s[0], 0, s[2]]),
        n1,
    );

    // State zero-proof and `<` range-proof extensions stay gated to msize > 0.
    let delocal_noop = parse_rc(
        "y\nprocedure main\n  local t = 0 do\n    t ^= y;\n    t ^= y;\n    y += 0\n  delocal t = 0",
    );
    let cd = wf::check(&delocal_noop).expect("wf");
    assert_eq!(
        map(&cd, &[0], &[vec![vec![7]]]).unwrap_err(),
        assert("main")
    );
    assert_eq!(
        map_mem(&cd, 0, &[0], &[vec![vec![7]]]).unwrap_err(),
        assert("main")
    );
    let lt_assert = parse_rc("x idx\nprocedure main\n  if 1 then skip else skip fi (idx & 3) < 4");
    let clt = wf::check(&lt_assert).expect("wf");
    assert_eq!(
        map(&clt, &[0, 1], &[vec![vec![0, 1]]]).unwrap_err(),
        assert("main")
    );
    assert_eq!(
        map_mem(&clt, 0, &[0, 1], &[vec![vec![0, 1]]]).unwrap_err(),
        assert("main")
    );
}
