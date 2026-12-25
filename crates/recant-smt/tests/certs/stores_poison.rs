//! Poison word by word in the whole-run reading (#443,
//! `recant_smt::llvm_store`): the `lift` certificate waives exactly the
//! result words LLVM leaves poison. Each reading stores `v +nuw u[0]`
//! (poison where the add wraps) at `t[i & 7]`; each lifted program is the
//! lift of the same function with a plain `add` and a word changed where
//! the add wraps (`^ z`, `z` 1 there).
//!
//! - **Waived:** the word is `v` where bit 6 of `i` is clear, else the
//!   poison sum; the lifted program changes the sum. The word's poison
//!   reaches the end through the join, so `lift` proves it. Main's
//!   reading (no poison in the memory) refuted it.
//! - **Near misses**, each refuted: the word stored again with `v` after
//!   the poison sum (a store clears its word's poison), against a program
//!   that changes it; the same join with the arm's `v` changed (the join
//!   keeps the arm's defined word); another word, which no store reaches
//!   in the reading, changed where the add wraps (the poison of one word
//!   reaches no other); and #412's near miss, a second word stored after
//!   the poison store (`stores.rs`).
//! - **A range on the return** (#443's review): `range` makes only the
//!   returned value poison, never a stored word. The reading returns
//!   `i & 7` under `range(i32 0, 10)` and stores `v`; the lifted program
//!   stores `v ^ (v >u 9)`, wrong for every `v` of 10 or more. It is
//!   refuted; before the fix the range waived the stored word too, and
//!   `lift` proved it. The same reading against a program that stores `v`
//!   proves.

use crate::stores::both_in;
use crate::support::stores_ir::{at, store_fn};
use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Term};

/// `t[i & 7] = v + u[0]` (`%a`, an `add nuw` with `nuw`, so poison where
/// it wraps), then `tail`, then `ret void`: poison word by word in the
/// whole-run reading (#443). `tail` may use `%p` (`i & 7`), `%r` (`(i >>
/// 3) & 7`), `%z` (1 where the add wraps) and `%e` (bit 6 of `i` clear,
/// which no index reads).
pub(crate) fn poison_tail_ir(nuw: bool, tail: &str) -> String {
    let add = if nuw { "add nuw" } else { "add" };
    store_fn(&format!(
        "  %w = load i32, ptr %u, align 4\n  %a = {add} i32 %v, %w\n{}  store i32 %a, ptr %p, align 4\n  %h = lshr i32 %i, 3\n  %n = and i32 %h, 7\n  %j = zext nneg i32 %n to i64\n  %r = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j\n  %c = icmp ult i32 %a, %v\n  %z = zext i1 %c to i32\n  %b6 = and i32 %i, 64\n  %e = icmp eq i32 %b6, 0\n{tail}  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// A tail for [`poison_tail_ir`]: where `%e`, `t[i & 7] = x` (`x` the text
/// of `arm`, defining `%x`), with a store at a run-time index in the arm.
pub(crate) fn poison_arm(arm: &str) -> String {
    format!(
        "  br i1 %e, label %s, label %done\ns:\n{arm}  store i32 %x, ptr %p, align 4\n  br label %done\ndone:\n"
    )
}

/// The reading of `poison_tail_ir(true, tail)`.
fn reading(tail: &str) -> Func {
    llvm_ir::read(&poison_tail_ir(true, tail), "f").unwrap_or_else(|e| panic!("{e}"))
}

/// The lifted program of `poison_tail_ir(false, tail)`.
fn lifted(tail: &str) -> Lifted {
    both_in(&poison_tail_ir(false, tail), "f").1
}

fn lift(f: &Func, l: &Lifted, what: &str) -> Certificate {
    let c = l.checked().expect("checked");
    cert_lift::lift(f, &c, &Io::of(l), what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

/// The arm's `x = v`.
pub(crate) const V: &str = "  %x = xor i32 %v, 0\n";

/// `t[i & 7] = x` (`val` defines `%x`), then `ret i32 (i & 7)`, with
/// `ret` (a `range`, or none) before the return type.
fn ranged_ir(ret: &str, val: &str) -> String {
    let body = format!(
        "{}{val}  store i32 %x, ptr %p, align 4\n  ret i32 %m\n",
        at(7, "[4 x i8]")
    );
    store_fn(&body).replacen("define void", &format!("define {ret}i32"), 1)
}

/// Needs Z3 (scripts/smt/setup.sh): a `range` on the return waives no
/// stored word (the module documentation), and the correct program still
/// proves under it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_return_range_waives_no_stored_word() {
    let z3 = z3();
    let ranged = "noundef range(i32 0, 10) ";
    let f = llvm_ir::read(&ranged_ir(ranged, V), "f").unwrap_or_else(|e| panic!("{e}"));
    let wrong = "  %c = icmp ugt i32 %v, 9\n  %z = zext i1 %c to i32\n  %x = xor i32 %v, %z\n";
    let cases = [
        ("the stored word wrong", wrong, false),
        ("correct", V, true),
    ];
    for (what, val, proves) in cases {
        let l = both_in(&ranged_ir("noundef ", val), "f").1;
        let v = prove(&z3, &lift(&f, &l, what)).unwrap_or_else(|e| panic!("{what}: {e}"));
        println!("return range, {what}: {:?} rlimit {}", v.outcome, v.rlimit);
        match proves {
            true => assert!(
                matches!(v.outcome, Outcome::Proved),
                "{what}: {:?}",
                v.outcome
            ),
            false => assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{what}: {:?}",
                v.outcome
            ),
        }
    }
}

/// Needs Z3 (scripts/smt/setup.sh): the waived word proves, and each
/// near miss is refuted (the module documentation).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_waives_exactly_the_poison_words() {
    let z3 = z3();
    let joined = reading(&poison_arm(V));
    let changed = format!(
        "  %y = xor i32 %a, %z\n  store i32 %y, ptr %p, align 4\n{}",
        poison_arm(V)
    );
    let arm = poison_arm("  %x = xor i32 %v, %z\n");
    let again = "  store i32 %v, ptr %p, align 4\n";
    let changed_again = "  %x = xor i32 %v, %z\n  store i32 %x, ptr %p, align 4\n";
    let other = "  %o = load i32, ptr %r, align 4\n  %x = xor i32 %o, %z\n  store i32 %x, ptr %r, align 4\n";
    let cases = [
        ("waived", &joined, lifted(&changed), true),
        ("the arm's word", &joined, lifted(&arm), false),
        (
            "stored again",
            &reading(again),
            lifted(changed_again),
            false,
        ),
        ("another word", &reading(""), lifted(other), false),
    ];
    for (what, f, l, proves) in cases {
        let v = prove(&z3, &lift(f, &l, what)).unwrap_or_else(|e| panic!("{what}: {e}"));
        println!("poison {what}: {:?} rlimit {}", v.outcome, v.rlimit);
        match proves {
            true => assert!(
                matches!(v.outcome, Outcome::Proved),
                "{what}: {:?}",
                v.outcome
            ),
            false => assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{what}: {:?}",
                v.outcome
            ),
        }
    }
}

fn multi_ir(ret: &str, nuw: bool, early: &str, late: &str, split_ret: bool) -> String {
    let add = if nuw { "add nuw" } else { "add" };
    let end = if split_ret {
        format!("early:\n{early}  ret i32 %m\nlate:\n{late}  ret i32 %m\n")
    } else {
        let j = "  br label %done\n";
        format!("early:\n{early}{j}late:\n{late}{j}done:\n  ret i32 %m\n")
    };
    let body = format!(
        "  %w = load i32, ptr %u, align 4\n  %a = {add} i32 %v, %w\n{}  %b6 = and i32 %i, 64\n  %e = icmp eq i32 %b6, 0\n  br i1 %e, label %early, label %late\n{end}",
        at(7, "[4 x i8]")
    );
    store_fn(&body).replacen("define void", &format!("define {ret}i32"), 1)
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn multi_return_poison_and_return_range_merge_per_word() {
    let z3 = z3();
    let ranged = "noundef range(i32 0, 10) ";
    let store_v = "  store i32 %v, ptr %p, align 4\n";
    let store_a = "  store i32 %a, ptr %p, align 4\n";
    let f_ir = multi_ir(ranged, true, store_v, store_a, true);
    let f = llvm_ir::read(&f_ir, "f").unwrap_or_else(|e| panic!("{e}"));
    let rets = f
        .blocks
        .iter()
        .filter(|b| matches!(b.term, Term::Ret(_)))
        .count();
    assert_eq!(rets, 2);
    let late_waived = "  %c = icmp ult i32 %a, %v\n  %z = zext i1 %c to i32\n  %x = xor i32 %a, %z\n  store i32 %x, ptr %p, align 4\n";
    let early_wrap = "  %c = icmp ult i32 %a, %v\n  %z = zext i1 %c to i32\n  %x = xor i32 %v, %z\n  store i32 %x, ptr %p, align 4\n";
    let early_gt9 = "  %c = icmp ugt i32 %v, 9\n  %z = zext i1 %c to i32\n  %x = xor i32 %v, %z\n  store i32 %x, ptr %p, align 4\n";
    let cases = [
        ("waived on late", store_v, late_waived, true),
        ("near miss on early", early_wrap, store_a, false),
        ("near miss v > 9 on early", early_gt9, store_a, false),
    ];
    for (what, early, late, proves) in cases {
        let ir = multi_ir("noundef ", false, early, late, false);
        let l = both_in(&ir, "f").1;
        let v = prove(&z3, &lift(&f, &l, what)).unwrap_or_else(|e| panic!("{what}: {e}"));
        println!("multi-return {what}: {:?} rlimit {}", v.outcome, v.rlimit);
        match proves {
            true => assert!(
                matches!(v.outcome, Outcome::Proved),
                "{what}: {:?}",
                v.outcome
            ),
            false => assert!(
                matches!(v.outcome, Outcome::Refuted(_)),
                "{what}: {:?}",
                v.outcome
            ),
        }
    }
}
