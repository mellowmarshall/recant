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

/// The labels of `g`'s blocks summarized as shift loops (an `.in` phi).
fn shifts(g: &Func) -> Vec<String> {
    g.blocks
        .iter()
        .filter(|b| b.phis.iter().any(|p| p.name.ends_with(".in")))
        .map(|b| b.label.clone())
        .collect()
}

/// The fixture's inner loop's block, and its copies in the unrolling of
/// `l`.
fn copies(l: &Lifted) -> Vec<String> {
    let times = l.unrolled[0].times;
    (0..times).map(|j| llvm_unroll::label("bb3", j)).collect()
}

/// The bound lemma the structural check states for the fixture is the
/// lemma of the function unrolled by the lifter's statement, each copy of
/// the shift loop summarized (no cycle is left for the encoding).
#[test]
fn the_bound_reads_each_shift_loop_as_its_summary() {
    let _budget = recant_meter::budget!();
    let (f, l) = fixture();
    let un = llvm_unroll::by(&f, &l.unrolled).expect("unrolls");
    let s = llvm_summary::summarized(&un);
    assert_eq!(shifts(&s), copies(&l), "each copy a shift loop");
    assert!(shifts(&un).is_empty());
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
/// `y == 1`: after a shift by 31 only (`y`'s top bit is set).
fn on_at_one(f: &Func) -> Func {
    let mut g = f.clone();
    let y = g
        .blocks
        .iter()
        .find(|b| b.label == "bb3")
        .map(|b| b.phis[0].name.clone())
        .expect("bb3's phi");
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
        name: Some("near.ne1".into()),
        width: 1,
        kind: Kind::Icmp {
            pred: "ne".into(),
            samesign: false,
            w: 32,
            a: Arg::Local(y),
            b: Arg::Int(1),
        },
    });
    latch.insts.push(Ins {
        name: Some("near.leaves".into()),
        width: 1,
        kind: Kind::Bin {
            op: "and".into(),
            flags: Vec::new(),
            a: leaves,
            b: Arg::Local("near.ne1".into()),
        },
    });
    *c = Arg::Local("near.leaves".into());
    g
}

/// The bound lemma of `f` unrolled `times` times, its shift loops
/// summarized, each summary's shifts narrowed under `hi`
/// (`None`: as summarized), proved; with the names of its parameters
/// (a counterexample's inputs, in order).
fn bound(f: &Func, l: &Lifted, times: usize, hi: Option<u64>) -> (Outcome, Vec<String>) {
    let stated = [Unrolled {
        block: l.unrolled[0].block.clone(),
        times,
    }];
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    let mut s = llvm_summary::summarized(&un);
    assert_eq!(shifts(&s).len(), times, "each copy summarized");
    if let Some(hi) = hi {
        for p in s
            .params
            .iter_mut()
            .filter(|p| p.name.starts_with("summary.n."))
        {
            p.range = Some(Range { lo: 0, hi });
        }
    }
    let c = lift_marks::bound(&s, &un.name).expect("built");
    let names = s.params.iter().map(|p| p.name.clone()).collect();
    (cert::prove(&z3(), &c).expect("ran").outcome, names)
}

/// With Z3: the fixture's bound proves through the summary, at the
/// lifter's 5 iterations and at the true 4 (`x >>= 8` four times is 0).
/// The near miss [`on_at_one`] goes past 4 iterations only when the shift
/// loop of the last one shifts by 31: it is refuted, by a counterexample
/// with that shift. Narrowed to shifts under 31 (a wrong summary, built
/// here), the summary hides the refutation and the bound proves: so a
/// summary narrower than the loop fails this test.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_bound_past_a_shift_by_31_is_refuted_through_the_summary() {
    let (f, l) = fixture();
    let stated = bound(&f, &l, l.unrolled[0].times, None).0;
    assert_eq!(stated, Outcome::Proved, "the lifter's bound");
    assert_eq!(bound(&f, &l, 4, None).0, Outcome::Proved, "4 iterations");
    let g = on_at_one(&f);
    let (Outcome::Refuted(cex), names) = bound(&g, &l, 4, None) else {
        panic!("the near miss is not refuted");
    };
    // the last iteration's shift loop shifts by 31
    let last = format!("summary.n.{}", llvm_unroll::label("bb3", 3));
    let at = names.iter().position(|n| *n == last).expect("its shift");
    assert_eq!(cex.get(at).map(|(_, v)| v), Some(&Val::Bv(31)), "{cex:?}");
    let narrowed = bound(&g, &l, 4, Some(31)).0;
    assert_eq!(narrowed, Outcome::Proved, "the summary narrowed under 31");
    println!("lift-summary: {PATH}: proved; the near miss refuted by {cex:?}");
}
