//! Full-state checks at reversible boundaries and irreversible horizons.

use crate::pebble_fixtures::lowered;
use recant_mir::interp::{self, State, Stop};
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Module};
use recant_mir::{park, wf};
use recant_opt::park_safe::optimize_park_safe;
use recant_opt::target_opt::{TargetOptConfig, TargetOptError, compare_target_optimizations};
use recant_opt::{cost, pass, pipeline};
use std::sync::Arc;

fn check_both(a: &Module, b: &Module, words: &[u32], burn: bool) {
    let (a, b) = (wf::check(a).unwrap(), wf::check(b).unwrap());
    assert_eq!(
        park::barriers_main(&a).unwrap(),
        park::barriers_main(&b).unwrap()
    );
    let start = State::flat(a.module().vars.len(), words).unwrap();
    let run =
        |c: &wf::Checked, dir, s: &State| interp::run_traced_bounded(c, dir, 1024, s.clone(), 128);
    let x = run(&a, Dir::Forward, &start);
    let y = run(&b, Dir::Forward, &start);
    assert_eq!(x.result, y.result);
    let end = x.result.unwrap();
    assert!(end.parks().iter().all(Option::is_none));
    let x = run(&a, Dir::Backward, &end);
    let y = run(&b, Dir::Backward, &end);
    assert_eq!(x.result, y.result);
    assert_eq!(x.store_at_stop, y.store_at_stop);
    if burn {
        assert_eq!(x.result, Err(Stop::Horizon));
        let stopped = x.store_at_stop.unwrap();
        assert_eq!(stopped.mem, end.mem);
        assert_eq!(stopped.parks(), vec![None, None, Some(false), None]);
    } else {
        assert_eq!(x.result, Ok(start));
    }
}

#[test]
fn peak_and_nullzero_segments_reduce_cost_and_reverse_exactly() {
    let m = lowered(
        "x y z t
procedure main
  park z;
  x ^= y;
  x ^= y;
  parkz t;
  x += y ^ y;
  y <=> m[1];
  x += y;
  x -= y;
  wakez t;
  wake z
",
    );
    assert_eq!(pass::optimize(&m).0, m);
    let (out, report) = optimize_park_safe(&m);
    assert!(!report.refused);
    assert_eq!((report.segments_scanned, report.segments_optimized), (3, 3));
    assert_eq!(
        (report.barriers_preserved, report.parked_regs_guarded),
        (5, 2)
    );
    assert_eq!(report.rewrites_applied, 3);
    assert!(report.cost_after < report.cost_before);
    assert_eq!(cost::rmir(&out), 0);
    for w in [0, 7, u32::MAX, 0x8000_0001] {
        check_both(&m, &out, &[w, !w, 17, 0, 45, 99], false);
    }
    let bad = State::flat(4, &[4, 9, 17, 1, 45, 99]).unwrap();
    let stopped = |m: &Module| {
        interp::run_traced_bounded(&wf::check(m).unwrap(), Dir::Forward, 32, bad.clone(), 0)
    };
    assert_eq!(stopped(&out).result, Err(Stop::Null));
    assert_eq!(stopped(&m).store_at_stop, stopped(&out).store_at_stop);
}

#[test]
fn burn_preserves_the_reverse_horizon_and_parked_store() {
    let m = lowered(
        "x y z t
procedure main
  park z;
  x ^= y;
  x ^= y;
  y <=> m[0];
  burn t;
  parkz t;
  x += 1;
  x -= 1;
  wakez t;
  wake z
",
    );
    let (out, report) = optimize_park_safe(&m);
    assert!(report.cost_after < report.cost_before);
    assert_eq!(report.barriers_preserved, 6);
    assert_eq!(report.segments_optimized, 2);
    check_both(&m, &out, &[81, 23, 77, 99, 122, 7], true);
    let all = compare_target_optimizations(&m, &TargetOptConfig::default()).unwrap();
    assert!(all.entries.iter().all(|e| e.cost_delta > 0));
}

#[test]
fn no_cancellation_across_a_single_barrier() {
    for (before, middle, after) in [
        ("", "park z", "; wake z"),
        ("park z; ", "wake z", ""),
        ("", "parkz z", "; wakez z"),
        ("parkz z; ", "wakez z", ""),
        ("", "burn z", ""),
        ("", "out_commit z", ""),
        ("", "in_exch z", ""),
        ("", "z <=> m[0]", ""),
        ("", "z ^= m[1]", ""),
        ("", "call p", ""),
        ("", "uncall p", ""),
    ] {
        let m = lowered(&format!(
            "x y z\nprocedure p\n z += 1\nprocedure main\n {before}x += y; {middle}; x -= y{after}\n"
        ));
        let (out, report) = optimize_park_safe(&m);
        assert!(!report.refused, "{middle}");
        assert_eq!(out, m, "{middle}");
        assert_eq!(report.rewrites_applied, 0, "{middle}");
    }
}

#[test]
fn mixed_io_and_assertion_blocks_still_optimize_pure_spans() {
    let mut m = lowered(
        "x y z
procedure main
  out_commit x;
  x ^= y;
  x ^= y;
  x += y;
  z += y;
  x -= y;
  y += 1;
  y -= 1;
  out_commit y
",
    );
    let Instr::Update { e, .. } = &mut Arc::make_mut(&mut m.main.blocks[0]).body[4] else {
        panic!("expected an update");
    };
    *e = Expr::Bin(BinOp::Div, Box::new(Expr::Lit(3)), Box::new(e.clone()));
    assert_eq!(pipeline::optimize(&m).0, m);
    let (out, report) = optimize_park_safe(&m);
    assert!(!report.refused);
    assert_eq!(report.barriers_preserved, 3);
    assert_eq!(report.segments_optimized, 2);
    assert_eq!(cost::rmir(&out), 3);
    let all = compare_target_optimizations(&m, &TargetOptConfig::default()).unwrap();
    assert!(all.entries.iter().all(|e| e.rewrites_applied == 2));
}

#[test]
fn parked_reads_writes_swaps_and_conflicting_joins_fail_closed() {
    for body in [
        "park z; x += z ^ z; wake z",
        "parkz z; z ^= y; z ^= y; wakez z",
        "park z; x <=> z; x <=> z; wake z",
        "if y == 0 then park z else skip fi y == 0; wake z",
        "park z; from x == 0 do wake z; x += 1; parkz z loop skip until x == 2; wakez z",
    ] {
        let m = lowered(&format!("x y z\nprocedure main\n x ^= y; x ^= y; {body}\n"));
        let c = wf::check(&m).unwrap();
        assert!(park::check(&c).is_err());
        let (out, report) = optimize_park_safe(&m);
        assert!(report.refused);
        assert_eq!(out, m);
        assert_eq!(report.rewrites_applied, 0);
        assert_eq!(
            compare_target_optimizations(&m, &TargetOptConfig::default()),
            Err(TargetOptError::ParkConflict)
        );
    }
}

#[test]
fn callee_effects_propagate_through_joins_and_uncalls() {
    let m = lowered(
        "x y z
procedure hold
  park z
procedure main
  call hold;
  if y == 0 then
    x ^= y; x ^= y
  else
    x += y; x -= y
  fi y == 0;
  x += y ^ y;
  uncall hold
",
    );
    let (out, report) = optimize_park_safe(&m);
    assert!(!report.refused);
    assert_eq!(report.segments_optimized, 3);
    assert_eq!(report.parked_regs_guarded, 1);
    for y in [0, 1, u32::MAX] {
        check_both(&m, &out, &[9, y, 27, 1], false);
    }
}
