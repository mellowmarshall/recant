//! The summary of an in-place shift loop (`llvm_summary`, trusted) pinned
//! on `gaps::shift_in_loop` (#204): a shift loop inside an unrolled loop,
//! as `gcd`'s. With no solver, its bound lemma is the lemma of the
//! function with each copy of the shift loop summarized. With Z3, the
//! bound proves through the summary, and a near miss whose bound fails
//! only after a shift by 31 is refuted, by a counterexample with that
//! shift; the summary narrowed to shifts under 31 would prove it.

use crate::support::{demangled, gaps_lifted, z3};
use recant_lift::{Lifted, Unrolled};
use recant_smt::cert::{self, Claim, Outcome};
use recant_smt::lift_struct::check;
use recant_smt::llvm_ir::{Arg, Func, Ins, Kind, Range, Term};
use recant_smt::model::Val;
use recant_smt::{lift_marks, llvm_summary, llvm_unroll};

/// The fixture's Rust path.
const PATH: &str = "gaps::shift_in_loop";

/// The fixture: its LLVM function and its lift.
fn fixture() -> (Func, Lifted) {
    let (_, f, l) = gaps_lifted()
        .into_iter()
        .find(|(s, _, _)| demangled(s) == PATH)
        .unwrap_or_else(|| panic!("{PATH} lifts"));
    (f, l)
}

/// The parameters a summary of `g` adds that bound a shift loop's
/// shift (they have a range; `g`'s own have none): one per shift loop, in
/// the order of the blocks.
fn shifts(g: &Func, s: &Func) -> Vec<usize> {
    let own = g.params.len();
    assert!(g.params.iter().all(|p| p.range.is_none()));
    (own..s.params.len())
        .filter(|i| s.params[*i].range.is_some())
        .collect()
}

/// The bound lemma the structural check states for the fixture is the
/// lemma of the function unrolled by the lifter's statement, each copy of
/// the shift loop summarized (no cycle is left for the encoding).
#[test]
fn the_bound_reads_each_shift_loop_as_its_summary() {
    let _budget = recant_meter_budgets::budget!();
    let (f, l) = fixture();
    let un = llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
    let s = llvm_summary::summarized(&un);
    let n = shifts(&un, &s).len();
    assert_eq!(n, l.unrolled[0].times, "each copy a shift loop");
    let found = check(&f, &l).expect("the structural check passes");
    let bound = found
        .lemmas
        .iter()
        .find(|c| c.claim == Claim::LiftBound)
        .expect("a bound lemma");
    let of = lift_marks::bound(&s, &un.name).expect("built");
    assert_eq!(bound.query, of.query, "the bound is the summary's");
    assert!(lift_marks::bound(&un, &un.name).is_err(), "a cycle");
}

/// `f` whose outer loop also goes on when its shift loop leaves with
/// `y == to(y.in)` (`y.in` the loop's value from its entry edge).
fn goes_on_at(f: &Func, to: fn(Arg) -> Arg) -> Func {
    let mut g = f.clone();
    let phi = &g
        .blocks
        .iter()
        .find(|b| b.label == "bb3")
        .expect("bb3")
        .phis[0];
    let input = phi.incoming.iter().find(|(_, from)| from != "bb3");
    let (y, input) = (phi.name.clone(), input.expect("an entry").0.clone());
    // the latch: the back edge to `bb2` (the entry block enters it too)
    let latch = g
        .blocks
        .iter_mut()
        .skip(1)
        .find(|b| matches!(&b.term, Term::CondBr(_, t, e) if *e == "bb2" && *t != "bb2"))
        .expect("the outer loop's latch");
    let Term::CondBr(c, ..) = &mut latch.term else {
        unreachable!()
    };
    let leaves = c.clone();
    latch.insts.push(Ins {
        name: Some("near.ne".into()),
        width: 1,
        kind: Kind::Icmp {
            pred: "ne".into(),
            samesign: false,
            w: 32,
            a: Arg::Local(y),
            b: to(input),
        },
    });
    latch.insts.push(Ins {
        name: Some("near.leaves".into()),
        width: 1,
        kind: Kind::Bin {
            op: "and".into(),
            flags: Vec::new(),
            a: leaves,
            b: Arg::Local("near.ne".into()),
        },
    });
    *c = Arg::Local("near.leaves".into());
    g
}

/// The bound lemma of `f` unrolled `times` times, its shift loops
/// summarized, each summary's shifts narrowed to `range` (`None`: as
/// summarized), proved; with the place of the last shift loop's shift
/// among its inputs (a counterexample's, in order).
fn bound(f: &Func, l: &Lifted, times: usize, range: Option<Range>) -> (Outcome, usize) {
    let stated = [Unrolled {
        block: l.unrolled[0].block.clone(),
        times,
        steps: None,
    }];
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    let mut s = llvm_summary::summarized(&un);
    let at = shifts(&un, &s);
    assert_eq!(at.len(), times, "each copy summarized");
    if let Some(r) = range {
        for i in &at {
            s.params[*i].range = Some(r);
        }
    }
    let c = lift_marks::bound(&s, &un.name).expect("built");
    let last = *at.last().expect("a shift loop");
    (cert::prove(&z3(), &c).expect("ran").outcome, last)
}

/// The near miss `g` refuted at 4 iterations, by a counterexample whose
/// last shift loop shifts by `n`; with the summary's shifts narrowed to
/// `range` (no `n`), proved.
fn refuted_only_at(g: &Func, l: &Lifted, n: u64, range: Range) -> Vec<(String, Val)> {
    let (Outcome::Refuted(cex), at) = bound(g, l, 4, None) else {
        panic!("the near miss (a shift by {n}) is not refuted");
    };
    assert_eq!(
        cex.get(at).map(|(_, v)| v),
        Some(&Val::Bv(u128::from(n))),
        "{cex:?}"
    );
    let narrowed = bound(g, l, 4, Some(range)).0;
    assert_eq!(
        narrowed,
        Outcome::Proved,
        "the summary narrowed to {range:?}"
    );
    cex.to_vec()
}

/// With Z3: the fixture's bound proves through the summary, at the
/// lifter's 5 iterations and at the true 4 (`x >>= 8` four times is 0).
/// Two near misses go past 4 iterations only when the last iteration's
/// shift loop shifts by 31 (it leaves with `y == 1`: `y`'s top bit is
/// set), or by 0 (`y == y.in`). Each is refuted, by a counterexample with
/// that shift; with the summary narrowed to leave that shift out (a wrong
/// summary, built here), each proves. So a summary that leaves out either
/// end of the loop's shifts fails this test.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_bound_past_a_shift_by_31_or_0_is_refuted_through_the_summary() {
    let (f, l) = fixture();
    let stated = bound(&f, &l, l.unrolled[0].times, None).0;
    assert_eq!(stated, Outcome::Proved, "the lifter's bound");
    assert_eq!(bound(&f, &l, 4, None).0, Outcome::Proved, "4 iterations");
    let top = goes_on_at(&f, |_| Arg::Int(1));
    let a = refuted_only_at(&top, &l, 31, Range { lo: 0, hi: 31 });
    let bottom = goes_on_at(&f, |input| input);
    let b = refuted_only_at(&bottom, &l, 0, Range { lo: 1, hi: 32 });
    println!("lift-summary: {PATH}: proved; the near misses refuted by {a:?} and {b:?}");
}
