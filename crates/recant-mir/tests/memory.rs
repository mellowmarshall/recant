//! The interpreter's store: the data memory and the park flags, with
//! core.bend's stops in core.bend's order (spec/core/README.md, PISA-T
//! targets). The examples of spec/lang/examples (tests/programs.rs) give
//! the stated results; these are the cases a run line cannot state: a
//! start with a parked variable, the order of two faults at once, and
//! park flags across calls.

use recant_mir::interp::{Cell, State, Stop, run, run_state};
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};

fn module(src: &str) -> Module {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    lower(&p).unwrap_or_else(|d| panic!("{d:?}"))
}

fn parked(w: u32, z: bool) -> Cell {
    Cell { w, park: Some(z) }
}

/// core.bend checks an address against msize: the last word is in, the
/// next and the largest word are out (SMem).
#[test]
fn an_address_at_or_past_msize_stops() {
    let m = module("x a\nprocedure main\n  x <=> m[a]\n");
    let c = wf::check(&m).expect("checked");
    let run1 = |a: u32| run(&c, Dir::Forward, 1, 0, &[9, a, 10, 20, 30]);
    assert_eq!(run1(2), Ok(vec![30, 2, 10, 20, 9]));
    for a in [3, 4, u32::MAX] {
        assert_eq!(run1(a), Err(Stop::Mem), "address {a}");
    }
    // no memory at all: every address is out
    assert_eq!(run(&c, Dir::Forward, 1, 0, &[9, 0]), Err(Stop::Mem));
}

/// A parked operand stops before the bounds check (core.bend `rlive`
/// before `mexch`): a parked address variable with an address out of
/// range is SParked, not SMem; so is a parked target.
#[test]
fn a_parked_operand_stops_before_the_bounds() {
    let m = module("x a\nprocedure main\n  x ^= m[a]\n");
    let c = wf::check(&m).expect("checked");
    let st = |x: Cell, a: Cell| State {
        vars: vec![x, a],
        mem: vec![1],
    };
    let go = |s| run_state(&c, Dir::Forward, 1, 0, s);
    assert_eq!(go(st(Cell::live(0), parked(7, false))), Err(Stop::Parked));
    assert_eq!(go(st(parked(0, true), Cell::live(7))), Err(Stop::Parked));
    assert_eq!(go(st(Cell::live(0), Cell::live(7))), Err(Stop::Mem));
    let ok = go(st(Cell::live(4), Cell::live(0))).expect("runs");
    assert_eq!(ok.words(), vec![5, 0, 1]);
}

/// A park or wake in the wrong park state stops with SParked before the
/// zero check (core.bend `wflag` before `zok`): on b = 7, parked by
/// `park b`, both `parkz b` and `wakez b` are SParked, not SNull.
#[test]
fn a_wrong_park_state_stops_before_the_zero_check() {
    for second in ["parkz b", "wakez b"] {
        let m = module(&format!("a b\nprocedure main\n  park b;\n  {second}\n"));
        let c = wf::check(&m).expect("checked");
        assert_eq!(
            run(&c, Dir::Forward, 1, 0, &[0, 7]),
            Err(Stop::Parked),
            "{second}"
        );
    }
}

/// The second double-fault case of spec/core/README.md: the inverse of a
/// burn on a parked variable stops with SHorizon (core.bend `SUnburn`
/// checks no park flag), where PISA-T's backward BURN traps TPark first.
#[test]
fn unburn_of_a_parked_variable_is_the_horizon() {
    let m = module("x\nprocedure main\n  burn x\n");
    let c = wf::check(&m).expect("checked");
    let start = State {
        vars: vec![parked(0, false)],
        mem: Vec::new(),
    };
    assert_eq!(
        run_state(&c, Dir::Backward, 1, 0, start.clone()),
        Err(Stop::Horizon)
    );
    // forward, a burn of a parked variable is SParked (core.bend SBurn)
    assert_eq!(run_state(&c, Dir::Forward, 1, 0, start), Err(Stop::Parked));
}

/// A run can end with a variable parked, and the backward run from there
/// gives back the start (park flags travel in the store).
#[test]
fn park_flags_end_a_run_and_come_back() {
    let m = module("a b\nprocedure main\n  park b;\n  a += 1\n");
    let c = wf::check(&m).expect("checked");
    let start = State {
        vars: vec![Cell::live(1), Cell::live(2)],
        mem: vec![3],
    };
    let end = run_state(&c, Dir::Forward, 1, 0, start.clone()).expect("runs");
    assert_eq!(end.vars, vec![Cell::live(2), parked(2, false)]);
    assert_eq!(run_state(&c, Dir::Backward, 1, 0, end), Ok(start));
}

/// A callee gets the caller's park flags with the store (core.bend's
/// procedures take the whole store): it may change a live variable while
/// another is parked, and its read of a parked one stops.
#[test]
fn park_flags_pass_through_calls() {
    let src = |body: &str| {
        format!("a b\nprocedure p\n  {body}\nprocedure main\n  park b;\n  call p;\n  wake b\n")
    };
    let c_ok = module(&src("a += 1"));
    let c = wf::check(&c_ok).expect("checked");
    assert_eq!(run(&c, Dir::Forward, 2, 0, &[1, 2]), Ok(vec![2, 2]));
    assert_eq!(run(&c, Dir::Backward, 2, 0, &[2, 2]), Ok(vec![1, 2]));
    let c_bad = module(&src("a += b"));
    let c = wf::check(&c_bad).expect("checked");
    assert_eq!(run(&c, Dir::Forward, 2, 0, &[1, 2]), Err(Stop::Parked));
}

/// The memory is the run's, shared by every activation: a callee's
/// exchange is seen by the caller.
#[test]
fn the_memory_is_shared_by_calls() {
    let src = "x i\nprocedure p\n  x <=> m[i]\nprocedure main\n  call p;\n  i += 1;\n  call p\n";
    let m = module(src);
    let c = wf::check(&m).expect("checked");
    // x starts 9: m[0] <- 9, x <- 10; then m[1] <- 10, x <- 20
    assert_eq!(
        run(&c, Dir::Forward, 2, 0, &[9, 0, 10, 20]),
        Ok(vec![20, 1, 9, 10])
    );
    assert_eq!(
        run(&c, Dir::Backward, 2, 0, &[20, 1, 9, 10]),
        Ok(vec![9, 0, 10, 20])
    );
}

/// A swap touches both variables (core.bend's swap is three updates), so
/// a parked one stops it with SParked, whichever side it is on.
#[test]
fn a_swap_of_a_parked_variable_stops() {
    for src in [
        "a b\nprocedure main\n  park a;\n  a <=> b\n",
        "a b\nprocedure main\n  parkz b;\n  a <=> b\n",
    ] {
        let m = module(src);
        let c = wf::check(&m).expect("checked");
        assert_eq!(
            run(&c, Dir::Forward, 1, 0, &[1, 0]),
            Err(Stop::Parked),
            "{src}"
        );
    }
}
