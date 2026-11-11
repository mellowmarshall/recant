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
use recant_lift::trips::{Count, Form, Sum, restate};
use recant_mir::cost::{Events, Joint, Plan, Step, infer, statement, under, writes};
use recant_mir::interp::{Ran, Site, State, Stop, run_seen};
use recant_mir::ir::Dir;

const GCD: &str = "suite::arith::gcd";

/// `gcd`'s `main` under the contract: energy.lock's column.
const UNDER: Events = Events([985, 0, 997, 0, 0, 649]);

fn lifted() -> Lifted {
    recant_lift::lift(suite::ir(), GCD).expect("gcd lifts")
}

/// The count of copy `bb11~k` (#463, `trips/bits.rs`): its start is the
/// difference of the two odd words `u` and `v` that copy `k - 1` leaves,
/// and `u + v` at least halves from each copy to the next: below `2^33`
/// after `bb11~0`, so below `2^(34 - k)` after `bb11~(k - 1)`. The
/// difference is below the sum, so the copy passes at most `34 - k`
/// times, and at most 32, its width.
fn copy(k: u32) -> u64 {
    match k {
        32.. => 0,
        _ => u64::from(32.min(34 - k)),
    }
}

/// The facts the count of `bb11~k` rests on (#463): where `bb11~j` has
/// left, `u + v < 2^(33 - j)` with `u` and `v` odd, for `j = 0 … k - 1`.
/// None while the count is the width (`k <= 2`).
fn sums(k: u32) -> Vec<Sum> {
    let fact = |j: u32| Sum {
        a: format!("u.sroa.0.2.ph~{j}"),
        b: format!("v.sroa.0.1~{j}"),
        at: format!("bb13~{j}"),
        s: 33 - j,
    };
    match k {
        0..=2 => Vec::new(),
        _ => (0..k).map(fact).collect(),
    }
}

/// `bb6`: `u` and `v` shifted until `u | v` is odd, from `%0` (not 0) and
/// `%1`, whose `or` is even: 31 passes. `bb8`: `u` shifted until odd,
/// from `%0` or `bb6`'s `u`: 32. Each copy `bb11~k`: `v` shifted until
/// odd, from `bb8`'s `v` (`k = 0`) or the last copy's difference, not 0
/// by the branch `%15~(k-1)`, and below `2^n` for the count `n` of
/// [`copy`], by the facts of [`sums`].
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
        sums: Vec::new(),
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
        sums: Vec::new(),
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
            sums: sums(k),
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

/// Each rule of `trips/bits.rs` needs its shape (#455's review, #463):
/// `gcd`'s real IR with one instruction changed, so the shape does not
/// hold, gives every copy of `bb11` the count of its width, 32. Each
/// change is a near miss of one rule:
/// - `%14` subtracts the greater word from the lesser one: it wraps to
///   `2^32 - |a - b|`, no small word;
/// - the `umin` reads `bb8`'s word `%u.sroa.0.1` in place of `u`: its
///   pair is not the `umax`'s, so the rule does not read the difference;
/// - `u` takes the greater word (`%spec.select`, a `umax`): no rule
///   gives a `umax`'s parity, and the sum does not halve (`u + v` keeps
///   the greater word);
/// - `u` takes `v`'s odd word (`%v.sroa.0.1`): `u` is odd, but it is not
///   the `umin` that the next start subtracts, so the sum need not halve
///   (a run of that program passes `bb11~22` 15 times, past `34 - 22 =
///   12`);
/// - `u` starts from the input `%0`, not the odd word `bb8` leaves: `u`
///   and each later `umin` have no known parity, so no fact holds (with
///   `u` even, the difference is odd, the loop does not shift it, and the
///   sum does not halve: a run of that program passes `bb11~26` 15 times,
///   past the `34 - 26 = 8` of the facts with no parity).
#[test]
fn a_start_whose_bits_rule_does_not_hold_reads_its_width() {
    let width = vec![Ok(32); 33];
    let near: [(&str, &str); 5] = [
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
        (
            "phi i32 [ %spec.select22, %bb13 ]",
            "phi i32 [ %v.sroa.0.1, %bb13 ]",
        ),
    ];
    for (old, new) in near {
        assert_eq!(copies_with(old, new), width, "`{old}` to `{new}`");
    }
    // runs of two near misses past the facts' counts
    for (k, args, copy, n) in [
        (3, [0x1338_6680, 0xea5e_04e3], 26, 15),
        (4, [0x8913_2b29, 0xca98_e9db], 22, 15),
    ] {
        let (old, new) = near[k];
        let text = edit::edited(suite::ir(), "5arith3gcd(", old, new);
        let l = recant_lift::lift(&text, GCD).expect("the near miss lifts");
        let ran = passes::passes(&l, &args).expect("the run ends");
        let at = &ran[copy + 2];
        assert_eq!((at.0.as_str(), at.1), (format!("bb11~{copy}").as_str(), n));
        assert!(n > 34 - copy as u64, "{at:?}");
    }
}

/// A real input for each copy `bb11~k`, `k = 3 … 31`, that passes it
/// `34 - k` times, its count (#463): each copy before it passes 2 times
/// from `bb11~1` on, so `u + v` halves exactly at each copy, and the
/// difference at `bb11~k` is `2^(33 - k)`. Found by a search back from
/// the copy's words, on the native `gcd`. No run enters `bb11~32`: there
/// `u + v` is below 4, so `u = v = 1`, and the difference is 0.
const TIGHT: [[u32; 2]; 29] = [
    [0x8000_0005, 0x8000_0003],
    [0xc000_000b, 0x4000_0005],
    [0xa000_0015, 0x6000_000b],
    [0xb000_002b, 0x5000_0015],
    [0xa800_0055, 0x5800_002b],
    [0xac00_00ab, 0x5400_0055],
    [0xaa00_0155, 0x5600_00ab],
    [0xab00_02ab, 0x5500_0155],
    [0xaa80_0555, 0x5580_02ab],
    [0xaac0_0aab, 0x5540_0555],
    [0xaaa0_1555, 0x5560_0aab],
    [0xaab0_2aab, 0x5550_1555],
    [0xaaa8_5555, 0x5558_2aab],
    [0xaaac_aaab, 0x5554_5555],
    [0xaaab_5555, 0x5556_aaab],
    [0xaaad_aaab, 0x5556_5555],
    [0xaaaf_d555, 0x5558_2aab],
    [0xaab5_6aab, 0x555a_9555],
    [0xaabf_f555, 0x5560_0aab],
    [0xaad5_5aab, 0x556a_a555],
    [0xaaff_fd55, 0x5580_02ab],
    [0xab55_56ab, 0x55aa_a955],
    [0xabff_ff55, 0x5600_00ab],
    [0xad55_55ab, 0x56aa_aa55],
    [0xafff_ffd5, 0x5800_002b],
    [0xb555_556b, 0x5aaa_aa95],
    [0xbfff_fff5, 0x6000_000b],
    [0xd555_555b, 0x6aaa_aaa5],
    [0xffff_fffd, 0x8000_0003],
];

/// Each copy `bb11~3` … `bb11~31` passes its count `34 - k` on a real
/// run ([`TIGHT`]), so each count is tight, and the run refutes the
/// count one less (#463: Z3 leaves those near misses unknown at the
/// attempt limit). On these runs and on every pair of 4 edge words, no
/// copy passes more than its count.
#[test]
fn runs_pass_each_later_copy_its_count() {
    let l = lifted();
    // the count the lifter states for `bb11~k`
    let stated: Vec<u64> = (l.trips[2..].iter())
        .map(|t| t.passes.as_ref().expect("a count").n)
        .collect();
    let edge = [1, 0x5555_5555, 0x8000_0001, u32::MAX];
    let pairs = edge.iter().flat_map(|u| edge.iter().map(|v| [*u, *v]));
    let tight = (3..).zip(TIGHT).map(|(k, args)| (Some(k), args));
    for (at, args) in tight.chain(pairs.map(|args| (None, args))) {
        let ran = passes::passes(&l, &args).expect("the run ends");
        if let Some(k) = at {
            let n = 34 - k as u64;
            let copy = format!("bb11~{k}");
            assert_eq!((ran[k + 2].0.as_str(), ran[k + 2].1), (copy.as_str(), n));
            assert_eq!(stated[k], n, "bb11~{k}");
        }
        for (k, n) in stated.iter().enumerate() {
            assert!(ran[k + 2].1 <= *n, "bb11~{k} on {args:x?}");
        }
        assert_eq!(ran[34].1, 0, "bb11~32 on {args:x?}");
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
    let joints: Vec<Joint> = l
        .whole
        .iter()
        .map(|w| Joint {
            counters: w.counters.clone(),
            n: w.n,
        })
        .collect();
    let u = under(&l.module, &costs, &caps, &joints).expect("bounded");
    assert_eq!(u, UNDER);
    let own: Vec<[u64; 6]> = l
        .module
        .main
        .blocks
        .iter()
        .enumerate()
        .map(|(b, blk)| {
            let mut e = Events::end();
            for (k, i) in blk.body.iter().enumerate() {
                e = e.plus(
                    statement(i, Site::Instr(b, k), &|q| costs.procs.get(q).cloned()).unwrap(),
                );
            }
            e.0
        })
        .collect();
    let plan = Plan::capped_joint(
        &l.module.main,
        Dir::Forward,
        &writes(&l.module),
        &caps,
        &joints,
    )
    .expect("plan");
    for k in 0..6 {
        let s: u64 = plan
            .heaviest(&own, k)
            .into_iter()
            .map(|st| match st {
                Step::Block(b) => own[b][k],
                Step::Loop { events, .. } => events,
            })
            .sum();
        assert_eq!(s, UNDER.0[k], "gcd heaviest class {k}");
        let bp = plan.block_passes(&own, k, l.module.main.blocks.len());
        let p: u64 = bp.iter().enumerate().map(|(b, &t)| t * own[b][k]).sum();
        assert_eq!(p, UNDER.0[k], "gcd block_passes class {k}");
    }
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

/// The lifter states `gcd`'s whole-run cap of 95 passes across all 35
/// in-place loops (#470), with 34 inductive bit-length steps, and drops
/// `whole` when any link of the Stein prefix (`bb6` -> `bb8` / `bb11~0`)
/// is broken even though every single-loop count still holds.
#[test]
fn the_lifter_states_gcds_whole_run_count_and_checks_its_prefix() {
    let l = lifted();
    let w = l.whole.as_ref().expect("gcd states a whole-run cap");
    assert_eq!(w.n, 95);
    assert_eq!(w.blocks.len(), 35);
    assert_eq!(w.counters.len(), 35);
    assert_eq!(w.steps.len(), 34);
    assert_eq!(
        (
            &w.steps[0].at[..],
            w.steps[0].c,
            &w.steps[0].unroll,
            w.steps[0].from_prev
        ),
        ("bb8.preheader", 64, &("bb6".to_string(), 31), false)
    );
    assert_eq!(
        (
            &w.steps[1].at[..],
            w.steps[1].c,
            &w.steps[1].unroll,
            w.steps[1].from_prev
        ),
        ("bb11.outer~0", 65, &("bb8".to_string(), 32), true)
    );
    assert_eq!(
        (
            &w.steps[2].at[..],
            w.steps[2].c,
            &w.steps[2].unroll,
            w.steps[2].from_prev
        ),
        ("bb13~0", 66, &("bb11~0".to_string(), 32), true)
    );
    assert_eq!(
        (
            &w.steps[33].at[..],
            w.steps[33].c,
            &w.steps[33].unroll,
            w.steps[33].from_prev
        ),
        ("bb13~31", 97, &("bb11~31".to_string(), 3), true)
    );

    let single: Vec<u64> = l
        .trips
        .iter()
        .map(|t| t.passes.as_ref().expect("count").n)
        .collect();
    assert_eq!(single[34], 0, "bb11~32 states 0 passes");

    for (old, new) in [
        (
            "[ %6, %bb8.preheader.loopexit ]",
            "[ %0, %bb8.preheader.loopexit ]",
        ),
        (
            "[ %7, %bb8.preheader.loopexit ]",
            "[ %1, %bb8.preheader.loopexit ]",
        ),
        (
            "[ %u.sroa.0.0.lcssa, %bb8.preheader ]",
            "[ %0, %bb8.preheader ]",
        ),
    ] {
        let text = edit::edited(suite::ir(), "5arith3gcd(", old, new);
        let m = recant_lift::lift(&text, GCD).expect("lifts");
        let got: Vec<u64> = m
            .trips
            .iter()
            .map(|t| t.passes.as_ref().expect("count").n)
            .collect();
        assert_eq!(
            got, single,
            "single-loop counts unchanged on `{old}` -> `{new}`"
        );
        assert_eq!(m.whole, None, "whole-run cap dropped on `{old}` -> `{new}`");
    }
}
