use recant_mir::cost::{self, Events, Refused, Unbounded};
use recant_mir::cost_target::project_all;
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower, wf};
use std::collections::BTreeMap;
use std::path::Path;

fn module(source: &str) -> Module {
    lower::lower(&recant_syntax::parse(source).unwrap()).unwrap()
}

fn measure(m: &Module, dir: Dir, input: &[u32]) -> (Result<Vec<u32>, Stop>, Events) {
    let checked = wf::check(m).unwrap();
    let mut events = Events::default();
    let start = State::flat(m.vars.len(), input).unwrap();
    let result = run_seen(&checked, dir, 64, 64, start, |s| {
        events = events.plus(match s.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(_) => Events::end(),
        });
    });
    (result.map(|s| s.words()), events)
}

fn round_trip(m: &Module, input: &[u32], data: u64) {
    let bounds = cost::infer(m);
    let mut state = input.to_vec();
    for dir in [Dir::Forward, Dir::Backward] {
        let (result, actual) = measure(m, dir, &state);
        let bound = cost::worst_in(m, &bounds, None, dir).unwrap();
        assert_eq!(actual.0[0], data);
        assert!(actual.within(bound), "{dir:?} {actual:?} > {bound:?}");
        assert!(bound.within(*bounds.main.as_ref().unwrap()));
        state = result.unwrap();
    }
    assert_eq!(state, input);
}

#[test]
fn even_strides_find_the_first_reachable_exit_including_return_updates() {
    for (start, body, back, end, data) in [
        (1, "a += k; k += 2", "k += 4", 27, 14),
        (27, "k -= 2", "k -= 4", 1, 9),
        (u32::MAX - 3, "k += 2; k += 4", "skip", 14, 6),
        (0, "k += 1073741824", "skip", 0, 4),
        (8, "a += k", "k += 12", 44, 7),
        (9, "a += k", "k += 2", 9, 1),
    ] {
        let m = module(&format!(
            "k a procedure main from k == {start} do {body} loop {back} until k == {end}"
        ));
        round_trip(&m, &[start, 0], data);
        assert_eq!(cost::infer(&m).main.unwrap().0[0], data);
    }
}

#[test]
fn incompatible_residue_keeps_the_full_entry_assertion_bound() {
    let m = module("k procedure main from k == 0 do k += 1073741824 loop skip until k == 1");
    for (dir, k) in [(Dir::Forward, 0), (Dir::Backward, 1)] {
        let (result, actual) = measure(&m, dir, &[k]);
        assert_eq!(result, Err(Stop::Assert));
        assert_eq!(actual.0[0], 4);
        assert!(actual.within(cost::infer(&m).main.unwrap()));
    }
}

#[test]
fn strided_windows_bound_both_directions_at_the_wrap_boundary() {
    let m = module(
        "k procedure main
         from k < 1073741824 do k += 536870912; k += 536870912
         loop skip until !(k < 3221225472)",
    );
    for start in [0, 1, 1073741823] {
        round_trip(&m, &[start], 6);
    }
    assert_eq!(cost::infer(&m).main.unwrap().0[0], 8);
    for (dir, k) in [(Dir::Forward, u32::MAX), (Dir::Backward, 0)] {
        let (result, actual) = measure(&m, dir, &[k]);
        assert_eq!(result, Err(Stop::Assert));
        assert!(actual.within(cost::infer(&m).main.unwrap()));
    }
}

#[test]
fn stationary_unreachable_and_wrapping_loops_have_no_projection() {
    for (update, exit) in [
        ("k += 0", "k == 1"),
        ("k += 4", "k == 2"),
        ("k += 2", "!(k < 4294967295)"),
        ("k += 1; k -= 1", "!(k < 8)"),
    ] {
        let m = module(&format!(
            "k b procedure main from b == 0 do burn b; b += 1; {update} loop skip until {exit}"
        ));
        assert_eq!(measure(&m, Dir::Forward, &[0, 0]).0, Err(Stop::Fuel));
        let why = cost::infer(&m).main.unwrap_err();
        assert!(matches!(why, Unbounded::Loop { .. }));
        assert_eq!(project_all(&wf::check(&m).unwrap()).main, Err(why));
    }
}

fn branch_recursion(limit: u32, first: i32, second: i32) -> Module {
    let arm = |step: i32| {
        let (op, undo) = if step < 0 { ('-', '+') } else { ('+', '-') };
        let n = step.unsigned_abs();
        format!("k {op}= {n}; call r; k {undo}= {n}")
    };
    module(&format!(
        "k a procedure r
         if k < {limit} then
           if a == 0 then {} else {} fi a == 0
         else skip fi k < {limit}
         procedure main call r",
        arm(first),
        arm(second)
    ))
}

#[test]
fn distinct_recursive_strides_use_the_slowest_arm_for_both_directions() {
    for (sign, start) in [(1, 0), (-1, 10)] {
        let m = branch_recursion(11, sign * 2, sign * 5);
        round_trip(&m, &[start, 0], 12);
        round_trip(&m, &[start, 1], 6);
        round_trip(&m, &[11, 0], 0);
        round_trip(&m, &[u32::MAX, 1], 0);
        let bound = cost::infer(&m).main.unwrap();
        assert_eq!(bound.0[0], 12);
        for projected in project_all(&wf::check(&m).unwrap()).main.unwrap() {
            assert_eq!(projected.events, bound);
            assert!(projected.execution_cost >= projected.reversible_op_cost);
        }
    }
}

#[test]
fn a_stationary_opposing_or_wrap_capable_recursive_arm_invalidates_the_proof() {
    for (limit, step) in [(11, 0), (11, -3), (u32::MAX - 2, 4)] {
        let m = branch_recursion(limit, 2, step);
        let bounds = cost::infer(&m);
        assert!(matches!(
            bounds.procs[0],
            Err(Unbounded::SelfCall {
                why: Refused::Step,
                ..
            })
        ));
        if step >= 0 {
            assert_eq!(measure(&m, Dir::Forward, &[0, 1]).0, Err(Stop::Fuel));
        }
        let prices = project_all(&wf::check(&m).unwrap());
        assert_eq!(
            prices.procs[0].as_ref().err(),
            bounds.procs[0].as_ref().err()
        );
        assert_eq!(prices.main.unwrap_err(), bounds.main.unwrap_err());
    }
}

#[test]
fn recursion_can_switch_arms_but_an_oscillating_counter_stays_unbounded() {
    let source = "k procedure r
        if k < 13 then
            if (k & 1) == 0 then k += 3; call r; k -= 3
            else k += 5; call r; k -= 5 fi (k & 1) == 0
        else skip fi k < 13
        procedure main call r";
    let m = module(source);
    round_trip(&m, &[0], 8);
    round_trip(&m, &[1], 6);
    assert_eq!(cost::infer(&m).main.unwrap().0[0], 10);
    let oscillating = module(&source.replace("k += 5; call r; k -= 5", "k -= 3; call r; k += 3"));
    assert_eq!(measure(&oscillating, Dir::Forward, &[0]).0, Err(Stop::Fuel));
    assert!(matches!(
        cost::infer(&oscillating).procs[0],
        Err(Unbounded::SelfCall {
            why: Refused::Step,
            ..
        })
    ));
}

#[test]
fn a_literal_base_case_still_needs_a_uniform_odd_stride() {
    let m = module(
        "k a procedure r
        if k != 0 then
            if a == 0 then k -= 1; call r; k += 1
            else k -= 2; call r; k += 2 fi a == 0
        else skip fi k != 0
        procedure main call r",
    );
    assert_eq!(measure(&m, Dir::Forward, &[1, 1]).0, Err(Stop::Fuel));
    assert!(matches!(
        cost::infer(&m).procs[0],
        Err(Unbounded::SelfCall {
            why: Refused::Step,
            ..
        })
    ));
}

#[test]
fn native_procedure_bounds_match_the_energy_lock() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut locked = BTreeMap::new();
    for row in include_str!("../../../../energy.lock").lines() {
        let mut fields = row.split_whitespace();
        let Some(file) = fields.next().filter(|name| name.ends_with(".rc")) else {
            continue;
        };
        let name = fields.next().unwrap();
        let counts: Vec<_> = fields.take_while(|s| *s != "contract").collect();
        locked
            .entry(file)
            .or_insert_with(BTreeMap::new)
            .insert(name, counts);
    }
    assert!(!locked.is_empty());
    for (file, rows) in locked {
        let path = root.join(file);
        let src = std::fs::read_to_string(&path).unwrap();
        let parsed = recant_syntax::contracts::parse_file(&path, &src).unwrap();
        let (m, _) = lower::lower_contracted(&parsed).unwrap();
        let costs = cost::infer(&m);
        assert_eq!(rows.len(), m.procs.len() + 1, "{file}");
        for (p, bound) in m
            .procs
            .iter()
            .zip(costs.procs)
            .chain([(&m.main, costs.main)])
        {
            let expected = &rows[p.name.as_str()];
            if expected[0] == "unbounded" {
                assert!(bound.is_err(), "{file} {}", p.name);
            } else {
                let actual = bound.unwrap().0.map(|v| v.to_string());
                assert_eq!(actual.as_slice(), expected, "{file} {}", p.name);
            }
        }
    }
}
