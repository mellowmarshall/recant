//! The automatic mapper (slice 1) refuses real programs outside its
//! subset with the exact reason, and refuses lane and record shapes it
//! does not place.

use crate::map::example;
use recant_engine::map::{MAX_LANES, MapError, Unsupported, map};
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

#[test]
fn a_rotation_by_an_expression_is_refused() {
    // t3 rotl= (y - y) + 32: every update before it maps
    assert_eq!(
        refusal("expressions"),
        MapError::Unsupported(Unsupported::VariableRotate)
    );
}

#[test]
fn loops_and_ifs_are_refused() {
    assert_eq!(refusal("sum_loop"), control("main"));
    assert_eq!(refusal("nested_loops"), control("main"));
    // main is one block; fib's if is refused before its recursive call
    assert_eq!(refusal("fibonacci"), control("fib"));
    // burn's main is an if (the burn is in its else arm)
    assert_eq!(refusal("memory/burn"), control("main"));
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
