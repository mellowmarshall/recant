//! The suite's `isqrt_newton` (#240): its Newton loop unrolled by the
//! lifter's bound rule 4, and its bound lemma checked in pieces of the
//! input (`lift_pieces`, trusted). With no solver: the unrolling the
//! lifter states, and the lemma's top pieces. With Z3: the coverage
//! claims prove at every width (8 to 64 bits), the top pieces and each
//! split down to the last; an undecided piece that cannot be split leaves
//! the claim undecided; and two near misses are refuted on the piece that
//! holds a counterexample, which native code confirms: the bound one too
//! small (4 iterations), and the exit test `ule` for `ult` (the loop then
//! goes on at its fixed point).

use crate::support::{accepted, z3};
use recant_lift::Unrolled;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
#[cfg(feature = "opt-in")]
use recant_smt::cert_cache::Cache;
#[cfg(feature = "opt-in")]
use recant_smt::lift_pieces::Piece;
use recant_smt::lift_pieces::{self, MAX_SPLIT_BITS};
use recant_smt::llvm_ir::Func;
#[cfg(feature = "opt-in")]
use recant_smt::llvm_ir::Kind;
#[cfg(feature = "opt-in")]
use recant_smt::model::Val;
use recant_smt::smtlib::Script;
use recant_smt::{lift_marks, llvm_summary, llvm_unroll};

/// The algorithm's Rust path.
const PATH: &str = "suite::arith::isqrt_newton";

/// The iterations the lifter states for the Newton loop (rule 4, 32-bit
/// words), the most any input needs (#240, counted by machine).
const TIMES: usize = 5;

/// The function and the unrolling the lifter states.
fn fixture() -> (Func, Vec<Unrolled>) {
    let x = accepted()
        .iter()
        .find(|x| x.algo.path == PATH)
        .unwrap_or_else(|| panic!("{PATH} lifts"));
    (x.func.clone(), x.lifted.unrolled.clone())
}

/// The header entries of the IR's Newton loop on `x`, by native
/// arithmetic (the function's own code, `x / g`, stepped by hand).
fn entries(x: u32) -> usize {
    if x <= 1 {
        return 0;
    }
    let (mut s, mut x1) = (1, x - 1);
    for (over, by, add) in [(65535, 16, 8), (255, 8, 4), (15, 4, 2)] {
        if x1 > over {
            (s, x1) = (s + add, x1 >> by);
        }
    }
    s += u32::from(x1 > 3);
    let g0 = 1u32 << s;
    let mut g = (g0 + (x >> s)) >> 1;
    if g >= g0 {
        return 0;
    }
    let mut n = 0;
    loop {
        n += 1;
        let next = (x / g + g) >> 1;
        if next >= g {
            return n;
        }
        g = next;
    }
}

/// The bound lemma of `f` unrolled `times` times, as the structural check
/// states it.
fn bound(f: &Func, block: &str, times: usize) -> Certificate {
    let stated = [Unrolled {
        block: block.to_string(),
        times,
        steps: None,
    }];
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("built")
}

/// The top piece of `c` that holds the 32-bit word `x`.
#[cfg(feature = "opt-in")]
fn top_of(c: &Certificate, x: u32) -> &Certificate {
    let at = match x {
        0 => Piece::Zero,
        _ => Piece::Top {
            k: 31 - x.leading_zeros(),
            len: 0,
            m: 0,
        },
    };
    let name = format!("({} {})", c.lemmas[0].inputs[0], at.label());
    c.lemmas
        .iter()
        .find(|l| l.name.ends_with(&name))
        .unwrap_or_else(|| panic!("no piece {name}"))
}

/// The top piece of `c` that holds `x`, refuted (split as needed), with
/// the counterexample's `x`.
#[cfg(feature = "opt-in")]
fn refuted_on(c: &Certificate, x: u32) -> u32 {
    let piece = top_of(c, x);
    match cert::prove(&z3(), piece).expect("ran").outcome {
        Outcome::Refuted(cex) => match cex.first() {
            Some((_, Val::Bv(v))) => *v as u32,
            other => panic!("not a word: {other:?}"),
        },
        other => panic!("{}: not refuted: {other:?}", piece.name),
    }
}

/// The lifter unrolls the Newton loop 5 times (rule 4), and the bound
/// lemma is in pieces of `x`: its lemmas are the 33 top pieces (`x = 0`
/// and each top set bit), each split only when undecided, and its own
/// query is their coverage.
#[test]
fn the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces() {
    let _budget = recant_meter_budgets::budget!();
    let (f, plan) = fixture();
    assert_eq!(
        plan,
        [Unrolled {
            block: "bb16".into(),
            times: TIMES,
            steps: Some(recant_lift::Steps::Newton {
                g: "g1.sroa.0.021".into(),
                x: "x".into(),
                levels: vec![Some(2), Some(5), Some(11), Some(23), None],
            }),
        }]
    );
    let c = bound(&f, "bb16", TIMES);
    assert_eq!(c.claim, Claim::LiftBound);
    assert_eq!(c.lemmas.len(), 33);
    assert!(c.refine.is_none(), "the coverage claim is no piece");
    assert!(
        c.lemmas
            .iter()
            .all(|l| l.refine.is_some() && l.claim == Claim::LiftBound)
    );
    // the native count agrees with the machine count of #240 on its worst
    // case, and no edge word needs more
    assert_eq!(entries(16_785_408), TIMES);
    for x in [0, 1, 2, 3, 4, 0xffff_ffff, 0xfffe_0001, 0x8000_0000] {
        assert!(entries(x) <= TIMES, "{x}");
    }
}

/// `c`'s own query alone (its lemmas left out), proved.
fn alone_proves(c: &Certificate) {
    let own = Certificate {
        lemmas: Vec::new(),
        ..c.clone()
    };
    let v = cert::prove(&z3(), &own).expect("ran");
    assert_eq!(v.outcome, Outcome::Proved, "{}", c.name);
}

/// With Z3: at each width, the top pieces cover every word, and each
/// split of the top piece, down to the last, covers its piece.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_pieces_cover_every_word_at_each_width() {
    for w in [8, 16, 32, 64] {
        let mut s = Script::new();
        let x = s.declare("x", recant_smt::smtlib::Sort::Bv(w));
        let c = lift_pieces::bound(&s, "true", &x, w, &format!("w{w}"));
        alone_proves(&c);
        assert_eq!(c.lemmas.len() as u32, w + 1);
        let mut at = c.lemmas.last().expect("the top bit's piece").clone();
        let mut splits = 0;
        while let Some(parts) = lift_pieces::split(&at) {
            let (cover, halves) = parts.split_last().expect("a coverage claim");
            alone_proves(cover);
            assert!(cover.refine.is_none() && halves.len() == 2);
            at = halves[0].clone();
            splits += 1;
        }
        assert_eq!(splits, MAX_SPLIT_BITS.min(w - 1), "w{w}");
    }
}

/// With Z3: a piece that stays undecided down to its last split leaves
/// the claim undecided (at a limit too low for any piece).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: extended lift_newton bound proof"]
fn opt_in_an_undecided_piece_leaves_the_bound_undecided() {
    let (f, _) = fixture();
    let c = bound(&f, "bb16", TIMES);
    let piece = top_of(&c, 0x8000_0000);
    let v = cert::prove_in(&z3(), &Cache::standard(), piece, 10_000).expect("ran");
    assert!(matches!(v.outcome, Outcome::Unknown(_)), "{:?}", v.outcome);
}

/// With Z3: the bound one too small is refuted on the piece of the worst
/// case, by an input that needs a fifth iteration.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: extended lift_newton bound proof"]
fn opt_in_a_bound_one_too_small_is_refuted() {
    let (f, _) = fixture();
    let c = bound(&f, "bb16", TIMES - 1);
    let x = refuted_on(&c, 16_785_408);
    assert_eq!(entries(x), TIMES, "the counterexample {x}");
}
/// With Z3: the exit test `ule` for `ult` (the loop goes on at its fixed
/// point, so no bound holds) is refuted at `x = 2`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: extended lift_newton bound proof"]
fn opt_in_a_wrong_exit_test_is_refuted() {
    let (mut f, _) = fixture();
    let latch = f
        .blocks
        .iter_mut()
        .find(|b| b.label == "bb17")
        .expect("the latch");
    let Some(Kind::Icmp { pred, .. }) = latch.insts.last_mut().map(|i| &mut i.kind) else {
        panic!("the exit test is the latch's last instruction");
    };
    assert_eq!(pred, "ult");
    *pred = "ule".into();
    let c = bound(&f, "bb16", TIMES);
    assert!(refuted_on(&c, 2) >= 2);
}
