//! `gcd`'s pass counts under the entry contract (#447,
//! `recant_lift::trips`'s second form: a word shifted right by one until
//! it is odd): the count and the facts the lifter states for each of its
//! 35 in-place loops; the same loops refused when a path fact the count
//! needs is taken away (near misses of the premise); and runs of the
//! lifted program on the R-MIR interpreter that pass each loop's first
//! copies exactly their counts, the run of 93 passes and the run of 95
//! (#447's review, the most found), and the worst case
//! under the contract (energy.lock's column), which the runs meet. Z3
//! proves the counts (crates/recant-smt/tests/certs/lift_trips.rs).

#[path = "support/edit.rs"]
mod edit;
#[path = "support/ir.rs"]
#[allow(dead_code)] // ir.rs serves the kernels' tests too
mod ir;
#[path = "support/passes.rs"]
mod passes;
#[path = "support/suite.rs"]
#[allow(dead_code)] // suite.rs serves the suite's own tests
mod suite;

use recant_lift::Lifted;
use recant_lift::relation::Header;
use recant_lift::trips::{Count, Form, restate};
use recant_mir::cost::{Events, infer, under};
use recant_mir::interp::{Ran, State, Stop, run_seen};
use recant_mir::ir::Dir;

const GCD: &str = "suite::arith::gcd";

/// `gcd`'s `main` under the contract: energy.lock's column.
const UNDER: Events = Events([4135, 0, 1027, 0, 0, 3793]);

fn lifted() -> Lifted {
    recant_lift::lift(suite::ir(), GCD).expect("gcd lifts")
}

/// The count of copy `bb11~k` (#455, `trips/bits.rs`): its start is below
/// `2^32` up to the third copy, and from there each two copies take a
/// bit off it. The words of copy `k` are the lesser word `u` and the odd
/// word that copy `k - 1` leaves; the difference of two odd words is
/// even, so the next copy leaves it a bit shorter, and `u` is the lesser
/// of the last pair.
fn copy(k: u32) -> u64 {
    u64::from(if k <= 2 { 32 } else { 32 - (k - 1) / 2 })
}

/// `bb6`: `u` and `v` shifted until `u | v` is odd, from `%0` (not 0) and
/// `%1`, whose `or` is even: 31 passes. `bb8`: `u` shifted until odd,
/// from `%0` or `bb6`'s `u`: 32. Each copy `bb11~k`: `v` shifted until
/// odd, from `bb8`'s `v` (`k = 0`) or the last copy's difference, not 0
/// by the branch `%15~(k-1)`, and below `2^n` for the count `n` of
/// [`copy`].
#[test]
fn the_lifter_states_gcds_counts_and_why_each_word_is_not_0() {
    let l = lifted();
    let t = &l.trips;
    assert_eq!(t.len(), 35, "bb6, bb8 and 33 copies of bb11");
    let count = |n, exit: &str, form| {
        Ok(Count {
            n,
            exit: exit.into(),
            form,
        })
    };
    let s = |x: &str| x.to_string();
    let not0 = "`%0` (`%2` is false)";
    let bb6 = Form::OddOr {
        phis: [s("u.sroa.0.027"), s("v.sroa.0.026")],
        nonzero: s(not0),
        even: s("`%4` is true"),
    };
    assert_eq!(
        (t[0].block.as_str(), &t[0].passes),
        ("bb6", &count(31, "9", bb6))
    );
    let bb8 = Form::Odd {
        phi: s("u.sroa.0.1"),
        nonzero: format!(
            "`%u.sroa.0.0.lcssa` (a phi of {not0} and `%6` (`%u.sroa.0.027` shifted in `%bb6`, from {not0}))"
        ),
        bits: 32,
    };
    assert_eq!(
        (t[1].block.as_str(), &t[1].passes),
        ("bb8", &count(32, "10", bb8))
    );
    let not1 = "`%1` (`%3` is false)";
    let first = Form::Odd {
        phi: s("v.sroa.0.1~0"),
        nonzero: format!(
            "`%v.sroa.0.1.ph~0` (a phi of `%v.sroa.0.0.lcssa` (a phi of {not1} and `%7` (`%v.sroa.0.026` shifted in `%bb6`, from {not1})))"
        ),
        bits: 32,
    };
    assert_eq!(t[2].passes, count(32, "12~0", first));
    for (k, t) in (1..).zip(&t[3..]) {
        let n = copy(k);
        let form = Form::Odd {
            phi: format!("v.sroa.0.1~{k}"),
            nonzero: format!(
                "`%v.sroa.0.1.ph~{k}` (a phi of `%14~{}` (`%15~{}` is false))",
                k - 1,
                k - 1
            ),
            bits: u32::try_from(n).expect("a bit length"),
        };
        assert_eq!(t.block, format!("bb11~{k}"));
        assert_eq!(t.passes, count(n, &format!("12~{k}"), form), "bb11~{k}");
    }
}

/// The reason the lifter gives for loop `block` of `gcd` when `change`
/// changes the headers (the path facts).
fn without(block: &str, change: impl FnOnce(&mut Vec<Header>)) -> String {
    let l = lifted();
    let mut headers = l.headers.clone();
    change(&mut headers);
    let t = restate(suite::ir(), GCD, &l, &headers).expect("restated");
    let t = t.iter().find(|t| t.block == block).expect("the loop");
    t.passes.clone().expect_err(&format!("{block}: a count"))
}

/// The facts of the header of loop `block`.
fn facts<'a>(h: &'a mut [Header], block: &str) -> &'a mut Vec<(String, bool)> {
    let h = h
        .iter_mut()
        .find(|h| h.block == block && h.iteration.is_none());
    &mut h.expect("the header").facts
}

/// Each count needs its facts: the same real loops with one taken away,
/// or turned to the other arm, state none.
#[test]
fn a_loop_whose_word_may_be_0_or_odd_at_the_start_states_no_count() {
    let drop = |f: &mut Vec<(String, bool)>, c: &str| f.retain(|(x, _)| x != c);
    let u = "the start `%u.sroa.0.0.lcssa` of `%u.sroa.0.1` is not known to be not 0";
    // `%0` may be 0: one arm of the start's phi is not known
    assert_eq!(without("bb8", |h| drop(facts(h, "bb8"), "2")), u);
    // `%0` is 0 on the other arm of `%2`
    let flip = |h: &mut Vec<Header>| facts(h, "bb8")[0].1 = true;
    assert_eq!(without("bb8", flip), u);
    // `bb6`'s `u` is not 0 only when `u | v` starts even
    assert_eq!(without("bb8", |h| drop(facts(h, "bb6"), "4")), u);
    let even = "no fact makes the `or` of the starts of `%_7` even";
    assert_eq!(without("bb6", |h| drop(facts(h, "bb6"), "4")), even);
    let both = |h: &mut Vec<Header>| {
        drop(facts(h, "bb6"), "2");
        drop(facts(h, "bb6"), "3");
    };
    let words = "no start of `%_7`'s words is known to be not 0";
    assert_eq!(without("bb6", both), words);
    // the copy's difference may be 0 without the branch `%15~0`
    let v = "the start `%v.sroa.0.1.ph~1` of `%v.sroa.0.1~1` is not known to be not 0";
    assert_eq!(without("bb11~1", |h| drop(facts(h, "bb11~1"), "15~0")), v);
}

/// Runs on real inputs pass each loop's first copies exactly their
/// counts, `bb11~3` too (31, #455: this run refutes the count 30 one
/// less; Z3 leaves that near miss unknown at the attempt limit). One run
/// passes 93 in-place loop tops in all (the IR model's, #447), and one
/// passes 95 (the most found, #447's review: a 3,000-start hill-climb
/// found no more), each loop as many times as the review saw.
#[test]
fn runs_pass_the_first_loops_their_counts_and_one_passes_95() {
    let l = lifted();
    let top = 1 << 31;
    for (args, block, n) in [
        ([top, top], "bb6", 31),
        ([top, 1], "bb8", 32),
        ([1, top], "bb11~0", 32),
        ([1, top + 1], "bb11~1", 32),
        ([top + 1, top + 3], "bb11~2", 32),
        ([top + 3, top + 5], "bb11~3", 31),
    ] {
        let ran = passes::passes(&l, &args).expect("the run ends");
        let at = ran.iter().find(|(b, _)| b == block).expect("its loop");
        assert_eq!(at.1, n, "{block} on {args:x?}");
        let stated = l.trips.iter().find(|t| t.block == block);
        assert_eq!(
            stated.and_then(|t| t.passes.as_ref().ok()).map(|c| c.n),
            Some(n)
        );
    }
    let ran = passes::passes(&l, &[0xffff_fffe, top]).expect("the run ends");
    assert_eq!(ran.iter().map(|(_, n)| n).sum::<u64>(), 93, "{ran:?}");
    // `bb8` 1, `bb11~0` 2, `bb11~1` 32, `bb11~2` … `bb11~31` 2 each
    let ran = passes::passes(&l, &[u32::MAX, u32::MAX - 1]).expect("the run ends");
    let each: Vec<u64> = ran.iter().map(|(_, n)| *n).collect();
    let mut want = vec![0, 1, 2, 32];
    want.extend([2; 30]);
    want.push(0);
    assert_eq!(each, want, "{ran:?}");
    assert_eq!(each.iter().sum::<u64>(), 95);
}

/// The counts `gcd` states for `bb11~0` … `bb11~32` when the one line of
/// its IR that holds `old` has `new` in its place.
fn copies_with(old: &str, new: &str) -> Vec<Result<u64, String>> {
    let text = edit::edited(suite::ir(), "5arith3gcd(", old, new);
    let l = recant_lift::lift(&text, GCD).expect("the near miss lifts");
    assert_eq!(l.trips.len(), 35, "bb6, bb8 and 33 copies of bb11");
    (l.trips[2..].iter())
        .map(|t| t.passes.as_ref().map(|c| c.n).map_err(Clone::clone))
        .collect()
}

/// Each rule of `trips/bits.rs` needs its shape (#455's review): `gcd`'s
/// real IR with one instruction changed, so the shape does not hold,
/// gives every copy of `bb11` the count of its width, 32. Each change is
/// a near miss of one rule:
/// - `%14` subtracts the greater word from the lesser one: it wraps to
///   `2^32 - |a - b|`, no small word;
/// - the `umin` reads `bb8`'s word `%u.sroa.0.1` in place of `u`: its
///   pair is not the `umax`'s, so the rule does not read the difference
///   (here it does not wrap, since the two share `%v.sroa.0.1`; no word
///   of `gcd` with fewer bits can stand in a pair that shares none);
/// - `u` takes the greater word (`%spec.select`, a `umax`): it does not
///   lose bits;
/// - `u` starts from the input `%0`, not the odd word `bb8` leaves: the
///   lesser word and the difference have no known parity, so no copy
///   leaves a bit.
#[test]
fn a_start_whose_bits_rule_does_not_hold_reads_its_width() {
    let width = vec![Ok(32); 33];
    let near = [
        (
            "sub i32 %spec.select, %spec.select22",
            "sub i32 %spec.select22, %spec.select",
        ),
        (
            "@llvm.umin.i32(i32 %u.sroa.0.2.ph, i32 %v.sroa.0.1)",
            "@llvm.umin.i32(i32 %u.sroa.0.1, i32 %v.sroa.0.1)",
        ),
        (
            "phi i32 [ %spec.select22, %bb13 ]",
            "phi i32 [ %spec.select, %bb13 ]",
        ),
        ("[ %u.sroa.0.1, %bb8 ]", "[ %0, %bb8 ]"),
    ];
    for (old, new) in near {
        assert_eq!(copies_with(old, new), width, "`{old}` to `{new}`");
    }
}

/// From `bb11~4` on, the counts of [`copy`] are sound, not tight (#455):
/// the most passes a run is known to give `bb11~4`, `bb11~5` and
/// `bb11~6` (found by a search back from each copy's words, on the IR's
/// steps) are 30, 29 and 28, against counts 31, 30 and 30. A tighter
/// count needs a fact of two words together (their sum, not each one's
/// bit length). On these runs and on every pair of 4 edge words, no copy
/// passes more than its count.
#[test]
fn runs_pass_each_later_copy_at_most_its_count() {
    let l = lifted();
    // the count the lifter states for `bb11~k`
    let stated: Vec<u64> = (l.trips[2..].iter())
        .map(|t| t.passes.as_ref().expect("a count").n)
        .collect();
    for (args, k, n) in [
        ([0x6000_0005, 0xa000_000b], 4, 30),
        ([0x5000_000b, 0xb000_0015], 5, 29),
        ([0x5800_0015, 0xa800_002b], 6, 28),
    ] {
        let ran = passes::passes(&l, &args).expect("the run ends");
        let at = &ran[k + 2];
        assert_eq!((at.0.as_str(), at.1), (format!("bb11~{k}").as_str(), n));
        assert!(n < stated[k], "bb11~{k}: {n} of {}", stated[k]);
    }
    let edge = [1, 0x5555_5555, 0x8000_0001, u32::MAX];
    for u in &edge {
        for v in &edge {
            let ran = passes::passes(&l, &[*u, *v]).expect("the run ends");
            for (k, n) in stated.iter().enumerate() {
                assert!(ran[k + 2].1 <= *n, "bb11~{k} on {u:x}, {v:x}");
            }
        }
    }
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

/// The worst case under the contract: each loop capped at its count. It
/// is far below the general count, and runs on real inputs, forward and
/// backward, stay within it.
#[test]
fn runs_under_the_contract_stay_within_its_worst_case() {
    let l = lifted();
    let costs = infer(&l.module);
    let caps: Vec<(usize, u64)> = l
        .trips
        .iter()
        .map(|t| (t.counter, t.passes.as_ref().expect("a count").n))
        .collect();
    let u = under(&l.module, &costs, &caps).expect("bounded");
    assert_eq!(u, UNDER);
    let general = costs.main.expect("bounded from every store");
    assert!(u.within(general), "{general:?}");
    let c = l.checked().expect("checked");
    let n = l.module.vars.len();
    let top = 1 << 31;
    for args in [
        [top, top],
        [top, 1],
        [1, top],
        [0xffff_fffe, top],
        [48, 180],
        [u32::MAX, u32::MAX - 1],
    ] {
        let start = State::flat(n, &l.store(&args)).expect("a store");
        let (fwd, end) = measure(&c, Dir::Forward, start);
        assert!(fwd.within(u), "{args:x?}: {fwd:?}");
        let (back, start) = measure(&c, Dir::Backward, end.expect("the run ends"));
        assert_eq!(back, fwd, "{args:x?}: backward");
        assert_eq!(start.expect("it ends").words(), l.store(&args));
    }
}
