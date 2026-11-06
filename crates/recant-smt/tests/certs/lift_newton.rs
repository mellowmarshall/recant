//! The suite's `isqrt_newton` (#240): its Newton loop unrolled by the
//! lifter's bound rule 4, and its bound lemma checked in pieces of the
//! input (`lift_marks::pieces`, trusted). With no solver: the unrolling
//! the lifter states, and the lemma's pieces. With Z3: the pieces cover
//! every word exactly once; and two near misses are refuted on the piece
//! that holds a counterexample, which native code confirms: the bound one
//! too small (4 iterations), and the exit test `ule` for `ult` (the loop
//! then goes on at its fixed point).

use crate::support::{accepted, solved};
use recant_lift::Unrolled;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::llvm_ir::{Func, Kind};
use recant_smt::model::{Response, Val, responses};
use recant_smt::smtlib::{Script, Sort, app, lit};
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
    }];
    let un = llvm_unroll::by(f, &stated).expect("unrolls");
    lift_marks::bound(&llvm_summary::summarized(&un), &un.name).expect("built")
}

/// The name of the piece that holds the 32-bit word `x`.
fn piece_of(x: u32) -> String {
    if x == 0 {
        return "= 0".into();
    }
    let k = 31 - x.leading_zeros();
    let j = k.min(lift_marks::SPLIT_BITS);
    match j {
        0 => format!("top bit {k}"),
        _ => format!(
            "top bit {k}, then {:0j$b}",
            (x >> (k - j)) & ((1 << j) - 1),
            j = j as usize
        ),
    }
}

/// The piece of `c` that holds `x`, refuted, with the counterexample's `x`.
fn refuted_on(c: &Certificate, x: u32) -> u32 {
    let at = format!("({} {})", c.lemmas[0].inputs[0], piece_of(x));
    let piece = c
        .lemmas
        .iter()
        .find(|l| l.name.ends_with(&at))
        .unwrap_or_else(|| panic!("no piece {at}"));
    match cert::prove(&crate::support::z3(), piece)
        .expect("ran")
        .outcome
    {
        Outcome::Refuted(cex) => match cex.first() {
            Some((_, Val::Bv(v))) => *v as u32,
            other => panic!("not a word: {other:?}"),
        },
        other => panic!("{at}: not refuted: {other:?}"),
    }
}

/// The lifter unrolls the Newton loop 5 times (rule 4), and the bound
/// lemma is in pieces of `x`: `x = 0`, then each top set bit with the
/// bits below it, 464 pieces for a 32-bit word, each a fresh solve.
#[test]
fn the_newton_loop_is_unrolled_five_times_and_its_bound_is_in_pieces() {
    let _budget = recant_meter::budget!();
    let (f, plan) = fixture();
    assert_eq!(
        plan,
        [Unrolled {
            block: "bb16".into(),
            times: TIMES
        }]
    );
    let c = bound(&f, "bb16", TIMES);
    assert_eq!(c.claim, Claim::LiftBound);
    let n = 1
        + (0..32u32)
            .map(|k| 1 << k.min(lift_marks::SPLIT_BITS))
            .sum::<usize>();
    assert_eq!(c.lemmas.len(), n);
    assert!(c.lemmas.iter().all(|l| l.claim == Claim::LiftBound));
    // the native count agrees with the machine count of #240 on its worst
    // case, and no edge word needs more
    assert_eq!(entries(16_785_408), TIMES);
    for x in [0, 1, 2, 3, 4, 0xffff_ffff, 0xfffe_0001, 0x8000_0000] {
        assert!(entries(x) <= TIMES, "{x}");
    }
}

/// With Z3: every 32-bit word is in exactly one piece.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_pieces_cover_every_word_once() {
    let mut s = Script::new();
    let x = s.declare("x", Sort::Bv(32));
    let ones: Vec<String> = lift_marks::pieces(&x, 32)
        .iter()
        .map(|(_, p)| app("ite", &[p, &lit(16, 1), &lit(16, 0)]))
        .collect();
    let refs: Vec<&str> = ones.iter().map(String::as_str).collect();
    let sum = app("bvadd", &refs);
    s.assert(&app("distinct", &[&sum, &lit(16, 1)]));
    s.raw("(check-sat)");
    let ans = solved(s.text()).expect("z3");
    assert!(
        matches!(responses(&ans.stdout).expect("answers").as_slice(),
            [Response::Status(u)] if u == "unsat"),
        "{}",
        ans.stdout
    );
}

/// With Z3: the bound one too small is refuted on the piece of the worst
/// case, by an input that needs a fifth iteration.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_bound_one_too_small_is_refuted() {
    let (f, _) = fixture();
    let c = bound(&f, "bb16", TIMES - 1);
    let x = refuted_on(&c, 16_785_408);
    assert_eq!(entries(x), TIMES, "the counterexample {x}");
}

/// With Z3: the exit test `ule` for `ult` (the loop goes on at its fixed
/// point, so no bound holds) is refuted at `x = 2`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_exit_test_is_refuted() {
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
