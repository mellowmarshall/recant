//! The pass counts the lifter states under its entry contract
//! (`recant_lift::trips`, #440) on the in-place lifted loops of
//! energy.lock: the count it states for `chacha20::rounds` and the IR
//! reason for each loop it states none for (`gcd`'s counts:
//! `trips_odd.rs`; `ops_loops`': `trips_rem.rs`); the worst case under the
//! contract (`recant_mir::cost::under`), met exactly by runs of the lifted
//! program on real states; and a run from a store outside the contract
//! that passes it. recant-smt's `lift_trips` certificate proves the count
//! (an opt-in Z3 test, crates/recant-smt/tests/certs/lift_trips.rs).

use crate::ir;

use recant_lift::Lifted;
use recant_lift::trips::{Count, Form};
use recant_lift_kernels::chacha20;
use recant_mir::cost::{Events, infer, under};
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::Dir;
use recant_mir::wf;

const ROUNDS: &str = "kernels::chacha20::rounds";

/// `main`'s worst case under the contract: energy.lock's second column.
const UNDER: Events = Events([2008, 0, 1328, 0, 32, 41, 0]);

fn lift(text: &str, name: &str) -> Lifted {
    recant_lift::lift(text, name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Each in-place loop's block and its count, or the reason it has none.
fn stated(l: &Lifted) -> Vec<(String, Result<u64, String>)> {
    l.trips
        .iter()
        .map(|t| {
            let n = t.passes.as_ref().map(|c| c.n).map_err(Clone::clone);
            (t.block.clone(), n)
        })
        .collect()
}

/// `rounds`' one loop: `%iter` from 0 by 1, and the loop leaves when
/// `%spec.select == 10` (`for _ in 0..10`), at pass 10.
#[test]
fn the_lifter_states_ten_passes_for_chacha20_rounds() {
    let l = lift(ir::ir_host(), ROUNDS);
    assert_eq!(l.trips.len(), 1);
    let t = &l.trips[0];
    let count = Count {
        n: 10,
        exit: "exitcond.not".to_string(),
        form: Form::Counter {
            phi: "iter.sroa.0.0160".to_string(),
            start: 0,
            step: 1,
        },
    };
    assert_eq!((t.block.as_str(), &t.passes), ("bb5", &Ok(count)));
    assert_eq!(t.counter, l.headers[0].counter, "the loop's own counter");
}

/// The reason a loop of ops_loop or ops_join_loop has: two order
/// compares under an `and` or an `or`, each against a value that is no
/// constant.
fn two(op: &str, leaves: bool, atoms: [(&str, &str, &str, &str); 2]) -> String {
    let side = if leaves {
        ""
    } else {
        ", it leaves when the compare is false"
    };
    let one = |(name, pred, x, y): (&str, &str, &str, &str)| {
        format!(
            "`%{name}`: the exit's form is not one a lifted loop has yet (`icmp {pred}`{side}, a compare under `{op}`), and it compares `%{x}` with `%{y}`, no constant"
        )
    };
    format!("{}; {}", one(atoms[0]), one(atoms[1]))
}

/// Every other in-place loop of the lock but `gcd`'s and `ops_loops'`
/// (`trips_rem.rs` gives the reasons of its main loops): no count, and
/// why, from the IR.
/// Each reason names every part of the exit that is not the one form the
/// rule reads (`recant_lift::trips`), so a rule that took one more form
/// gives another reason here.
#[test]
fn the_lifter_states_no_count_for_the_other_lifted_loops_and_says_why() {
    let reasons = |text: &str, name: &str| -> Vec<(String, String)> {
        stated(&lift(text, name))
            .into_iter()
            .map(|(b, n)| (b, n.expect_err(&format!("{name}: a count"))))
            .collect()
    };
    let at = |b: &str, why: String| (b.to_string(), why);
    // `for _ in 0..n`, unrolled by 2: the exit compares the counter (by
    // 2) with `n & -2`, which is no remainder bound either
    let qr = "`%niter.ncmp.1`: it compares `%niter.next.1` with `%unroll_iter`, no constant, and no remainder bound: `%niter` is no counter from 0 by 1, `%unroll_iter` is no `and` of a word with 7".to_string();
    assert_eq!(
        reasons(ir::ir_host(), "kernels::qr_rounds_a"),
        [at("bb5", qr)]
    );
    // the loop goes on while `i < n` and `a < b`
    let ops = [("_15", "ult", "_0.i11", "n"), ("_12", "ult", "_0.i12", "2")];
    let ops = two("and", false, ops);
    assert_eq!(
        reasons(ir::ir_host(), "kernels::ops_loop"),
        [at("bb1", ops)]
    );
    // the loop leaves at `i >= n` or `x < b`
    let join = [("_24", "uge", "_0.i10", "n"), ("_26", "ult", "_0.i22", "b")];
    let join = two("or", true, join);
    assert_eq!(
        reasons(ir::ir_host(), "kernels::ops_join_loop"),
        [at("bb14", join)]
    );
}

/// The events of a run of `m` from `start` (every activation's), and how
/// it ended.
fn measure(c: &wf::Checked, dir: Dir, start: State, budget: u32) -> (Events, Result<State, Stop>) {
    let mut total = Events::default();
    let end = run_seen(c, dir, recant_lift::FUEL, budget, start, |s| {
        total = total.plus(match s.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(_) => Events::end(),
        });
    });
    (total, end)
}

/// The worst case under the contract is `rounds`' at its stated count,
/// far below the general one, and runs on real states meet it exactly,
/// forward and backward from the end. A store outside the contract (the
/// counter phi's word 11 at the start, not 0) runs past the count, so
/// the figure holds under the contract only.
#[test]
fn runs_under_the_contract_meet_its_worst_case_and_one_outside_passes_it() {
    let l = lift(ir::ir_host(), ROUNDS);
    let w = l.memory.as_ref().expect("the data memory");
    let costs = infer(&w.module);
    let ctr = w.var(&l, l.trips[0].counter).expect("counter in wrapped");
    let u = under(&w.module, &costs, &[(ctr, 10)], &[]).expect("bounded");
    assert_eq!(u, UNDER);
    let general = costs.main.expect("bounded from every store");
    assert!(
        u.within(general) && general.0[0] > 400_000_000_000,
        "{general:?}"
    );
    let c = wf::check(&w.module).expect("well formed");
    let n = w.module.vars.len();
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let mut states = vec![chacha20::initial_state(&key, 1, &nonce)];
    states.extend((0..3).map(|k| chacha20::initial_state(&[0; 32], k, &[0; 12])));
    // the iteration budget of each loop entry (core.bend `exec`): the
    // least one a run needs is its loop's pass count, measured
    let budget = 64;
    for init in &states {
        let mut words = w.store(&l, &[]);
        words.extend_from_slice(init);
        let start = State::flat(n, &words).expect("a store");
        let (fwd, end) = measure(&c, Dir::Forward, start, budget);
        assert_eq!(fwd, UNDER, "forward from {init:x?}");
        let mut want = *init;
        chacha20::rounds(&mut want);
        let end = end.expect("the run ends");
        assert_eq!(end.words()[n..], want, "the rounds' words");
        let (back, start) = measure(&c, Dir::Backward, end, budget);
        assert_eq!(back, UNDER, "backward from the end");
        assert_eq!(start.expect("it ends").words(), words, "the start again");
        let ends = |b: u32| {
            let start = State::flat(n, &words).expect("a store");
            measure(&c, Dir::Forward, start, b).1.is_ok()
        };
        // the budget counts the returns to the top: 9 returns, 10 passes
        assert_eq!((0..=budget).find(|b| ends(*b)), Some(9));
    }
    // outside the contract: `%iter` starts at 11, so `%iter + 1` meets 10
    // only after the word wraps; the iteration budget stops the run
    let var = &l.values["iter.sroa.0.0160"];
    let at = w
        .module
        .vars
        .iter()
        .position(|v| v == var)
        .expect("its variable");
    let mut words = w.store(&l, &[]);
    words[at] = 11;
    words.extend_from_slice(&states[0]);
    let start = State::flat(n, &words).expect("a store");
    let (out, end) = measure(&c, Dir::Forward, start, 64);
    assert!(end.is_err(), "the budget stops it");
    assert!(out.0[0] > UNDER.0[0] && out.0[5] > UNDER.0[5], "{out:?}");
}

/// A loop over a read-only slice (#749, `trips/slice.rs`): RV32IM's
/// `kernels::crc32::checksum` lifts in place, its counter from 0 by 1 to
/// the slice's length `%data.1`, entered when `%0 = icmp eq %data.1, 0`
/// is false: at most the capacity's passes (recant-smt's `crc32_rv32`
/// proves 43 and refutes 42; its `lift_loop_crc` refutes the bound with no
/// entry fact).
#[test]
fn the_lifter_states_the_capacity_for_a_loop_over_a_slice() {
    let ir = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("7kernels5crc328checksum("))
        .expect("checksum");
    let rest = &line[line.find(" @").expect("@") + 2..];
    let sym = &rest[..rest.find('(').expect("(")];
    for cap in [1, 8, 43] {
        let l = recant_lift::lift_with(ir, sym, &[("data.0", cap)]).expect("lifts");
        assert!(l.unrolled.is_empty(), "in place");
        let count = Count {
            n: u64::from(cap),
            exit: "_25.i".to_string(),
            form: Form::SliceLen {
                phi: "i.sroa.0.0.i".to_string(),
                len: "data.1".to_string(),
                cap,
                nonzero: "`%data.1` (`%0` is false)".to_string(),
            },
        };
        assert_eq!(stated(&l), vec![("bb8.i".to_string(), Ok(u64::from(cap)))]);
        assert_eq!(l.trips[0].passes, Ok(count));
    }
}
