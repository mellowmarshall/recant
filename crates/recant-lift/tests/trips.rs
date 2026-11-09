//! The pass counts the lifter states under its entry contract
//! (`recant_lift::trips`, #440) on the six in-place lifted loops of
//! energy.lock: the count it states for `chacha20::rounds` and the IR
//! reason for each loop it states none for; the worst case under the
//! contract (`recant_mir::cost::under`), met exactly by runs of the lifted
//! program on real states; and a run from a store outside the contract
//! that passes it. recant-smt's `lift_trips` certificate proves the count
//! (an opt-in Z3 test, crates/recant-smt/tests/certs/lift_trips.rs).

#[path = "support/ir.rs"]
mod ir;
#[path = "support/suite.rs"]
#[allow(dead_code)] // suite.rs serves the suite's own tests
mod suite;

use recant_lift::Lifted;
use recant_lift::trips::Count;
use recant_lift_kernels::chacha20;
use recant_mir::cost::{Events, infer, under};
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::Dir;
use recant_mir::wf;

const ROUNDS: &str = "kernels::chacha20::rounds";

/// `main`'s worst case under the contract: energy.lock's second column.
const UNDER: Events = Events([2008, 0, 1328, 0, 32, 45]);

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
    let l = lift(ir::ir(), ROUNDS);
    assert_eq!(l.trips.len(), 1);
    let t = &l.trips[0];
    let count = Count {
        n: 10,
        phi: "iter.sroa.0.0160".to_string(),
        start: 0,
        step: 1,
        exit: "exitcond.not".to_string(),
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

/// A counter's compare with a value that is no constant.
fn input(cmp: &str, next: &str, with: &str) -> String {
    format!("`%{cmp}`: it compares `%{next}` with `%{with}`, no constant")
}

/// Every other in-place loop of the lock: no count, and why, from the IR.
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
    // `for _ in 0..n`, unrolled by 2: the exit compares the counter with
    // `n & -2`
    let qr = input("niter.ncmp.1", "niter.next.1", "unroll_iter");
    assert_eq!(reasons(ir::ir(), "kernels::qr_rounds_a"), [at("bb5", qr)]);
    // the loop goes on while `i < n` and `a < b`
    let ops = [("_15", "ult", "_0.i11", "n"), ("_12", "ult", "_0.i12", "2")];
    let ops = two("and", false, ops);
    assert_eq!(reasons(ir::ir(), "kernels::ops_loop"), [at("bb1", ops)]);
    // the main loops (by 8) and their remainders, against `n`'s bits; each
    // remainder is emitted in two arms
    let epil6 = input("epil.iter59.cmp.not", "epil.iter59.next", "xtraiter58");
    let epil14 = input("epil.iter.cmp.not", "epil.iter.next", "xtraiter");
    let loops = [
        at("bb6.epil", epil6.clone()),
        at(
            "bb6",
            input("niter64.ncmp.7", "niter64.next.7", "unroll_iter63"),
        ),
        at("bb6.epil", epil6),
        at("bb14.epil", epil14.clone()),
        at("bb14", input("niter.ncmp.7", "niter.next.7", "unroll_iter")),
        at("bb14.epil", epil14),
    ];
    assert_eq!(reasons(ir::ir(), "kernels::ops_loops"), loops);
    // the loop leaves at `i >= n` or `x < b`
    let join = [("_24", "uge", "_0.i10", "n"), ("_26", "ult", "_0.i22", "b")];
    let join = two("or", true, join);
    assert_eq!(
        reasons(ir::ir(), "kernels::ops_join_loop"),
        [at("bb14", join)]
    );
    // Stein's gcd: each loop shifts a word until it is odd, so its exit
    // tests a bit, no counter (`%bb6` counts `shift`, but tests `u | v`,
    // and goes on while the bit is 0)
    let s = reasons(suite::ir(), "suite::arith::gcd");
    assert_eq!(s.len(), 35, "bb6, bb8 and 33 copies of bb11: {s:?}");
    let bb6 = "`%9`: the exit's form is not one a lifted loop has yet (it leaves when the compare is false), and it reads `%_6`, no counter's next value";
    assert_eq!(s[0], at("bb6", bb6.to_string()));
    for (b, e) in &s[1..] {
        let want = format!("no phi of `%{b}` starts at a constant and steps by a constant");
        assert_eq!(*e, want);
    }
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
    let l = lift(ir::ir(), ROUNDS);
    let w = l.memory.as_ref().expect("the data memory");
    let costs = infer(&w.module);
    let u = under(&w.module, &costs, &[(l.trips[0].counter, 10)]).expect("bounded");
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
