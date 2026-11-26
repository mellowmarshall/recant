//! The automatic mapper (slices 1 to 5) refuses real programs outside
//! its subset with the exact reason, and refuses lane, record and
//! cluster shapes it does not place.

use crate::map::{example, lifted};
use recant_engine::map::{MAX_LANES, MAX_SITES, MapError, Unsupported, map, map_on};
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
    // `isqrt` and `icbrt` map on 3 PEs now (`map_spread.rs`). The 32-bit
    // and 16-bit run-time divisions: 35 distinct literals, and on 2 to 4
    // PEs a site still needs 33 to 35 of them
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
fn a_cluster_refuses_ifs_and_calls() {
    // `nlz`'s `if` maps on one PE (`map_if.rs`), not on a cluster
    let nlz = lift(SUITE, "suite::bits::nlz");
    let spread = MapError::Unsupported(Unsupported::Spread);
    assert_eq!(lifted_on(&nlz, Some(2)), spread);
    // `call_swap.rc`'s `main` calls `p`
    let (_, m) = example("call_swap");
    let c = wf::check(&m).expect("well formed");
    let lanes = [vec![vec![5, 7]]];
    assert_eq!(map_on(&c, &[0, 1], &lanes, 2).map(|m| m.vars), Err(spread));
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
