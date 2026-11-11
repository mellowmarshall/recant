//! `ops_loops`' pass counts under the entry contract (#452,
//! `recant_lift::trips`' third form: a remainder loop): the count and the
//! facts the lifter states for each copy of its remainder loops, and the
//! reason for its main loops; the same copies refused when a path fact
//! that the count needs is taken away or changed (near misses of the
//! premise); runs of the lifted program on the R-MIR interpreter that pass
//! each copy exactly `n & 7` or `(n >> 1) & 7` times, 7 at most and 7 on
//! some run; the bound each copy that skips the main loop reads, against
//! the range of its word on the runs (#455); and the worst case under
//! the contract (energy.lock's column), within which the runs stay. Z3 proves the counts
//! (crates/recant-smt/tests/certs/lift_trips.rs).

#[path = "support/edit.rs"]
mod edit;
#[path = "support/ir.rs"]
#[allow(dead_code)] // ir.rs serves the kernels' tests too
mod ir;
#[path = "support/passes.rs"]
mod passes;

use recant_lift::Lifted;
use recant_lift::relation::Header;
use recant_lift::trips::{Count, Form, restate};
use recant_mir::cost::{Events, infer, under};
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::Dir;

const OPS: &str = "kernels::ops_loops";

/// `ops_loops`' `main` under the contract: energy.lock's column.
const UNDER: Events = Events([86973087873, 0, 38654705765, 0, 0, 9663676491]);

fn lifted() -> Lifted {
    recant_lift::lift(ir::ir(), OPS).expect("ops_loops lifts")
}

/// The loops in the lifter's order: `bb6.epil` on the arm that skips the
/// main loop `bb6` (`n <u 8`), `bb6`, `bb6.epil` after it, and the same
/// for `bb14` (`a` odd, the count `n >> 1`).
const BLOCKS: [&str; 6] = [
    "bb6.epil",
    "bb6",
    "bb6.epil",
    "bb14.epil",
    "bb14",
    "bb14.epil",
];

/// Each copy of a remainder loop: a counter from 0 by 1 to `%xtraiter58 =
/// and n, 7` (or `%xtraiter = and (n >> 1), 7`), not 0 by the path's
/// facts: 7 passes. The main loops (counters by 8 to `and n, -8`) have
/// none, and the reason names each part that is not the form.
#[test]
fn the_lifter_states_7_for_each_remainder_copy_and_why_its_bound_is_not_0() {
    let l = lifted();
    let blocks: Vec<&str> = l.trips.iter().map(|t| t.block.as_str()).collect();
    assert_eq!(blocks, BLOCKS);
    let rem = |exit: &str, phi: &str, bound: &str, nonzero: String, below| {
        Ok(Count {
            n: 7,
            exit: exit.into(),
            form: Form::Remainder {
                phi: phi.into(),
                bound: bound.into(),
                nonzero,
                below,
            },
        })
    };
    let six = ("epil.iter59.cmp.not", "epil.iter59", "xtraiter58");
    let fourteen = ("epil.iter.cmp.not", "epil.iter", "xtraiter");
    let want = [
        (
            six,
            "`%xtraiter58` is `%n`, not 0 (`%_0.i.i.i41.not` is false) and below 8 (`%2` is true)",
        ),
        (six, "`%xtraiter58` (`%lcmp.mod60.not` is false)"),
        (
            fourteen,
            "`%xtraiter` is `%_15`, not 0 (`%_0.i.i.i1938.not` is false) and below 8 (`%_15` is `%n >> 1`, and `%n` is below 16: `%3` is true)",
        ),
        (fourteen, "`%xtraiter` (`%lcmp.mod.not` is false)"),
    ];
    // the bound of `x` that way 2 reads: below 8 (loops 0 and 3)
    let below = [Some(8), None, Some(8), None];
    for ((k, ((exit, phi, bound), why)), b) in [0, 2, 3, 5].into_iter().zip(want).zip(below) {
        let stated = &l.trips[k].passes;
        assert_eq!(stated, &rem(exit, phi, bound, why.into(), b), "loop {k}");
    }
    let main = |c: &str, next: &str, phi: &str, bound: &str| {
        format!(
            "`%{c}`: it compares `%{next}` with `%{bound}`, no constant, and no remainder bound: `%{phi}` is no counter from 0 by 1, `%{bound}` is no `and` of a word with 7"
        )
    };
    let bb6 = main(
        "niter64.ncmp.7",
        "niter64.next.7",
        "niter64",
        "unroll_iter63",
    );
    assert_eq!(l.trips[1].passes, Err(bb6));
    let bb14 = main("niter.ncmp.7", "niter.next.7", "niter", "unroll_iter");
    assert_eq!(l.trips[4].passes, Err(bb14));
}

/// The reason the lifter gives for loop `k` of `ops_loops` when `change`
/// changes the headers (the path facts).
fn without(k: usize, change: impl FnOnce(&mut Vec<Header>)) -> String {
    let l = lifted();
    let mut headers = l.headers.clone();
    change(&mut headers);
    let t = restate(ir::ir(), OPS, &l, &headers).expect("restated");
    t[k].passes
        .clone()
        .expect_err(&format!("loop {k}: a count"))
}

/// Header `k`'s fact on `c` taken away.
fn drop(k: usize, c: &'static str) -> impl FnOnce(&mut Vec<Header>) {
    move |h| h[k].facts.retain(|(x, _)| x != c)
}

/// Header `k`'s fact on `c` set to `taken`, in its place or added.
fn set(k: usize, c: &'static str, taken: bool) -> impl FnOnce(&mut Vec<Header>) {
    move |h| {
        let f = &mut h[k].facts;
        f.retain(|(x, _)| x != c);
        f.push((c.to_string(), taken));
    }
}

/// Each count needs its facts: the same real loops with one taken away,
/// turned to the other arm, or put in place of a fact of another value,
/// state none. Each changed fact is a branch of `ops_loops` itself.
#[test]
fn a_copy_whose_bound_may_be_0_states_no_count() {
    let six = "`%epil.iter59.cmp.not`: it compares `%epil.iter59.next` with `%xtraiter58`, no constant, and no remainder bound: `%xtraiter58` is not known to be not 0";
    let fourteen = "`%epil.iter.cmp.not`: it compares `%epil.iter.next` with `%xtraiter`, no constant, and no remainder bound: `%xtraiter` is not known to be not 0";
    // after the main loop: `n & 7` may be 0 without `%lcmp.mod60.not`
    assert_eq!(without(2, drop(2, "lcmp.mod60.not")), six);
    assert_eq!(without(2, set(2, "lcmp.mod60.not", true)), six);
    assert_eq!(without(5, drop(5, "lcmp.mod.not")), fourteen);
    // the arm that skips the main loop: `n` may be 0, or 8
    assert_eq!(without(0, drop(0, "_0.i.i.i41.not")), six);
    assert_eq!(without(0, drop(0, "2")), six);
    assert_eq!(without(0, set(0, "2", false)), six);
    // `n <u 16` (`%3`, a fact of the other arm) leaves `n = 8`
    let wider = |h: &mut Vec<Header>| {
        drop(0, "2")(h);
        set(0, "3", true)(h);
    };
    assert_eq!(without(0, wider), six);
    // `n >> 1` may be 0 or 8
    assert_eq!(without(3, drop(3, "_0.i.i.i1938.not")), fourteen);
    assert_eq!(without(3, drop(3, "3")), fourteen);
    // `n` not 0 (`%_0.i.i.i41.not` false) gives no fact of `n >> 1`
    let other = |h: &mut Vec<Header>| {
        drop(3, "_0.i.i.i1938.not")(h);
        set(3, "_0.i.i.i41.not", false)(h);
    };
    assert_eq!(without(3, other), fourteen);
}

/// The passes of each loop on the inputs `(a, b, n)`, as the IR gives
/// them: `a` even runs `bb6` `n >> 3` times and one remainder copy `n &
/// 7` times (the first copy when `n < 8`); `a` odd the same with `n >>
/// 1`, by `bb14`.
fn want(a: u32, n: u32) -> [u64; 6] {
    let (m, at) = if a & 1 == 0 { (n, 0) } else { (n >> 1, 3) };
    let mut out = [0; 6];
    if m != 0 {
        let rem = if m < 8 { at } else { at + 2 };
        out[at + 1] = u64::from(m >> 3);
        out[rem] = u64::from(m & 7);
    }
    out
}

/// Runs on real inputs pass each loop as the IR gives (`want`): each
/// remainder copy at most 7 times, and exactly 7 on a run.
#[test]
fn runs_pass_each_remainder_copy_at_most_7_and_some_7() {
    let l = lifted();
    let mut most = [0; 6];
    for a in [2, 1] {
        for n in (0..=80).chain([255, 1000, 1023]) {
            let ran = passes::passes(&l, &[a, 0x9e37_79b9, n]).expect("the run ends");
            let blocks: Vec<&str> = ran.iter().map(|(b, _)| b.as_str()).collect();
            assert_eq!(blocks, BLOCKS);
            let got: Vec<u64> = ran.iter().map(|(_, p)| *p).collect();
            assert_eq!(got, want(a, n), "a {a}, n {n}");
            for (m, p) in most.iter_mut().zip(got) {
                *m = (*m).max(p);
            }
        }
    }
    assert_eq!([most[0], most[2], most[3], most[5]], [7; 4], "{most:?}");
}

/// A bound one past the form's boundary (#455's review, F1): `ops_loops`'
/// real IR with its guard `%2` as `icmp ult %n, 9`, in place of 8. Then
/// `n = 8` reaches loop 0 with `%xtraiter58 = and 8, 7 = 0`, so the copy
/// does not leave within 7 passes, and the lifter states no count for
/// it. The other copies keep 7: `%2` false still gives `n >= 9`, and
/// their facts do not read `%2`'s constant.
#[test]
fn a_bound_past_8_states_no_count() {
    let text = edit::edited(
        ir::ir(),
        "9ops_loops(",
        "%2 = icmp ult i32 %n, 8",
        "%2 = icmp ult i32 %n, 9",
    );
    let l = recant_lift::lift(&text, OPS).expect("the near miss lifts");
    let blocks: Vec<&str> = l.trips.iter().map(|t| t.block.as_str()).collect();
    assert_eq!(blocks, BLOCKS);
    let six = "`%epil.iter59.cmp.not`: it compares `%epil.iter59.next` with `%xtraiter58`, no constant, and no remainder bound: `%xtraiter58` is not known to be not 0";
    assert_eq!(l.trips[0].passes, Err(six.to_string()));
    for k in [2, 3, 5] {
        let n = l.trips[k].passes.as_ref().map(|c| c.n);
        assert_eq!(n, Ok(7), "loop {k}");
    }
}

/// The bound `K` that remainder copy `k` of `l` reads (`x <u K`, way 2 of
/// the form), if any.
fn below(l: &Lifted, k: usize) -> Option<u64> {
    match &l.trips[k].passes {
        Ok(Count {
            form: Form::Remainder { below, .. },
            ..
        }) => *below,
        other => panic!("loop {k}: {other:?}"),
    }
}

/// The bound each copy that skips the main loop reads (way 2: `x` not 0
/// and `x <u K`, with `x = n` for loop 0 and `x = n >> 1` for loop 3) is
/// the range of `x` that the runs give (#455, F2): on every run into the
/// copy, `x` is below `K` and the copy passes `x` times (`and x, 7` is
/// `x`), and on some run `x` is `K - 1`. So a bound one too small (the
/// `lshr` bound without its `+ 1` gives `K = 7` for loop 3) fails on the
/// run `n = 14`, not on the facts' text. The copies after the main loops
/// read no bound (way 1). The check `K <= 8` has no real loop at its
/// boundary (`trips/rem.rs`): [`a_bound_past_8_states_no_count`] reads a
/// near miss of the real IR there.
#[test]
fn the_bound_each_skipping_copy_reads_is_the_range_its_runs_give() {
    let l = lifted();
    assert_eq!([below(&l, 2), below(&l, 5)], [None, None]);
    let mut most = [0; 2];
    for a in [2, 1] {
        for n in (0..=40).chain([1023]) {
            let ran = passes::passes(&l, &[a, 0x9e37_79b9, n]).expect("the run ends");
            for (j, (k, x)) in [(0, n), (3, n >> 1)].into_iter().enumerate() {
                if ran[k].1 == 0 {
                    continue;
                }
                let bound = below(&l, k).expect("way 2");
                assert!(u64::from(x) < bound, "loop {k}: x {x}, n {n}");
                assert_eq!(ran[k].1, u64::from(x), "loop {k} passes x, n {n}");
                most[j] = most[j].max(u64::from(x));
            }
        }
    }
    assert_eq!(most, [7, 7], "the most x into each copy");
    let range = most.map(|m| Some(m + 1));
    assert_eq!([below(&l, 0), below(&l, 3)], range);
}

/// The events of a run of `c` from `start`, and its end.
fn measure(c: &recant_mir::wf::Checked, dir: Dir, start: State) -> (Events, Result<State, Stop>) {
    let mut total = Events::default();
    let end = run_seen(c, dir, recant_lift::FUEL, u32::MAX, start, |s| {
        total = total.plus(match s.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(_) => Events::end(),
        });
    });
    (total, end)
}

/// The worst case under the contract: each remainder copy capped at 7,
/// the main loops at their general bound. It is below the general count,
/// and runs on real inputs, forward and backward, stay within it.
#[test]
fn runs_under_the_contract_stay_within_its_worst_case() {
    let l = lifted();
    let costs = infer(&l.module);
    let caps: Vec<(usize, u64)> = l
        .trips
        .iter()
        .filter_map(|t| t.passes.as_ref().ok().map(|c| (t.counter, c.n)))
        .collect();
    assert_eq!(caps.len(), 4, "the remainder copies");
    let u = under(&l.module, &costs, &caps, &[]).expect("bounded");
    assert_eq!(u, UNDER);
    let general = costs.main.expect("bounded from every store");
    assert!(u.within(general) && u != general, "{general:?}");
    let c = l.checked().expect("checked");
    let n = l.module.vars.len();
    for args in [[2, 7, 7], [2, 7, 15], [1, 7, 14], [1, 7, 31], [0, 1, 1023]] {
        let start = State::flat(n, &l.store(&args)).expect("a store");
        let (fwd, end) = measure(&c, Dir::Forward, start);
        assert!(fwd.within(u), "{args:x?}: {fwd:?}");
        let (back, start) = measure(&c, Dir::Backward, end.expect("the run ends"));
        assert_eq!(back, fwd, "{args:x?}: backward");
        assert_eq!(start.expect("it ends").words(), l.store(&args));
    }
}
