//! Stores at a run-time index in the structural lift check (#403,
//! `recant_smt::lift_store`): the store template `h ^= v; h <=> m[base +
//! x]`, the fill of each written array's shadow, and the copies out of
//! it, with the store, history and bound lemmas and the value lemma of a
//! load of a written array. The near misses: lifted programs changed (a
//! store one word off, an exchange made an MXOR, the shadow not filled, a
//! copy out of the array in place of its shadow, a history word used
//! twice), a store in an in-place loop and a store in an unrolled loop's
//! iteration are refused by name; a store bound one past its array is
//! refuted by its bound lemma.

use crate::stores::{KERNEL, at_run_time, both_in, edited};
use crate::support::stores_ir::{at, branch_ir, poison_ir, put_ir, scoped_ir, store_fn, update_ir};
use crate::support::{arrays_ir, prove, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::lift_struct;
use recant_smt::llvm_ir::{self, Func};
use recant_syntax::ast::{Expr, ExprKind, MemOp, Stmt, StmtKind};

/// The structural check's refusal of `l` against `f`, which must name
/// `want`.
fn refused(f: &Func, l: &Lifted, want: &str) {
    let e = lift_struct::check(f, l).expect_err("refused");
    assert!(e.contains(want), "{want:?} not in {e:?}");
}

/// Each literal `from` of `e` made `to`.
fn relit(e: &mut Expr, from: u32, to: u32) {
    match &mut e.kind {
        ExprKind::Lit(v) if *v == from => *v = to,
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => relit(a, from, to),
        ExprKind::Bin(_, a, b) => {
            relit(a, from, to);
            relit(b, from, to);
        }
        _ => {}
    }
}

/// The variable of each store's exchange (its history word), in order.
fn histories(l: &Lifted) -> Vec<String> {
    let main = l.program.procs.iter().find(|p| p.name.text == "main");
    let body = &main.expect("main").body;
    let n = body.len() / 2;
    let exch = body[..n].iter().filter(|s| at_run_time(s, MemOp::Exch));
    exch.filter_map(|s| match &s.kind {
        StmtKind::Mem { x, .. } => Some(x.text.clone()),
        _ => None,
    })
    .collect()
}

/// Each variable `from` of `s` renamed `to`.
fn renamed(s: &mut Stmt, from: &str, to: &str) {
    match &mut s.kind {
        StmtKind::Update { x, .. } | StmtKind::Mem { x, .. } if x.text == from => {
            x.text = to.to_string();
        }
        _ => {}
    }
}

/// The structural check refuses each changed program by name: a store's
/// exchange one word off or made an MXOR, the shadow not filled, a copy
/// out of the array in place of its shadow, one history word for two
/// stores, and a store in an in-place loop (which it would otherwise
/// skip: a store defines no value).
#[test]
fn near_misses_of_the_store_template_are_refused() {
    let (f, l) = both_in(&update_ir(), "f");
    let off = edited(&l, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Exch)) {
            if let StmtKind::Mem { e, .. } = &mut s.kind {
                relit(e, 16, 17);
            }
        }
    });
    refused(&f, &off, "not its rule store's instance");
    let mxor = edited(&l, |body| {
        for s in body.iter_mut().filter(|s| at_run_time(s, MemOp::Exch)) {
            if let StmtKind::Mem { op, .. } = &mut s.kind {
                *op = MemOp::Xor;
            }
        }
    });
    refused(&f, &mxor, "not its rule store's instance");
    let lit_exch = |s: &Stmt| matches!(&s.kind, StmtKind::Mem { op: MemOp::Exch, e, .. } if matches!(e.kind, ExprKind::Lit(_)));
    let unfilled = edited(&l, |body| body.retain(|s| !lit_exch(s)));
    refused(&f, &unfilled, "the fill of `%t@0`");
    let from_array = edited(&l, |body| {
        for s in body.iter_mut() {
            if let StmtKind::Mem {
                op: MemOp::Xor, e, ..
            } = &mut s.kind
                && let ExprKind::Lit(a) = &mut e.kind
                && *a >= 16
            {
                *a -= 16;
            }
        }
    });
    refused(&f, &from_array, "the copies of the result words");
    let h = histories(&l);
    assert_eq!(h.len(), 3, "{h:?}");
    let shared = edited(&l, |body| {
        body.iter_mut().for_each(|s| renamed(s, &h[1], &h[0]))
    });
    refused(
        &f,
        &shared,
        &format!("history word `{}` is not a fresh", h[0]),
    );
    // a store in an in-place loop, against the program lifted from the
    // same function without it
    let done = at(7, "[4 x i8]")
        .replace("%m", "%dm")
        .replace("%k", "%dk")
        .replace("%p", "%dp")
        + "  store i32 %v, ptr %dp, align 4\n";
    let looped = |body: &str| {
        store_fn(&format!(
            "{}  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n{body}  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, %v\n  br i1 %c, label %done, label %l\ndone:\n{done}  ret void\n",
            at(7, "[4 x i8]")
        ))
    };
    let inner = "  store i32 %n, ptr %p, align 4\n";
    let (g, without) = both_in(&looped(""), "f");
    // without it, the loop and the store after it are checked (the
    // lifter's relation at the loop's top holds no filled input)
    lift_struct::check(&g, &without).unwrap_or_else(|e| panic!("{e}"));
    // a store before the loop: its history word holds no LLVM value at
    // the loop's top
    let before = looped("").replacen(
        "  br label %l\n",
        "  store i32 %v, ptr %p, align 4\n  br label %l\n",
        1,
    );
    let (g, l) = both_in(&before, "f");
    lift_struct::check(&g, &l).unwrap_or_else(|e| panic!("{e}"));
    let with = llvm_ir::read(&looped(inner), "f").expect("reads");
    refused(
        &with,
        &without,
        "a store at a run-time index in an in-place loop",
    );
}

/// A store in an unrolled loop's iteration (a loop of two blocks and 4
/// passes, which the lifter unrolls) is refused by name, against the
/// program lifted from the same function without it. Without the refusal
/// the checker would take each copy as a store with a history word of its
/// own, which no certificate covers yet (#423).
#[test]
fn a_store_in_an_unrolled_iteration_is_refused() {
    let done = at(7, "[4 x i8]")
        .replace("%m", "%dm")
        .replace("%k", "%dk")
        .replace("%p", "%dp")
        + "  store i32 %v, ptr %dp, align 4\n";
    let looped = |body: &str| {
        store_fn(&format!(
            "{}  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %b ]\n  br label %b\nb:\n{body}  %n1 = add i32 %n, 1\n  %c = icmp eq i32 %n1, 4\n  br i1 %c, label %done, label %l\ndone:\n{done}  ret void\n",
            at(7, "[4 x i8]")
        ))
    };
    let (g, without) = both_in(&looped(""), "f");
    assert_eq!(without.unrolled.len(), 1, "{:?}", without.unrolled);
    lift_struct::check(&g, &without).unwrap_or_else(|e| panic!("{e}"));
    let with = llvm_ir::read(&looped("  store i32 %n, ptr %p, align 4\n"), "f").expect("reads");
    refused(&with, &without, "a store in an unrolled loop's iteration");
}

/// Needs Z3 (scripts/smt/setup.sh): the structural certificate of the
/// kernel and of every store form proves (its store, history, bound and
/// load lemmas among its rule lemmas).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn structural_store_certificates_are_proved() {
    let z3 = z3();
    let mut all = vec![(KERNEL.to_string(), both_in(arrays_ir(), KERNEL))];
    for (n, ir) in [
        ("put", put_ir(7)),
        ("update", update_ir()),
        ("branch", branch_ir()),
        ("scoped", scoped_ir()),
        ("poison", poison_ir(true, false)),
    ] {
        all.push((format!("stores::{n}"), both_in(&ir, "f")));
    }
    for (name, (f, l)) in &all {
        let c = lift_struct::certificate(f, l, name).unwrap_or_else(|e| panic!("{e}"));
        for lemma in &c.lemmas {
            let v = prove(&z3, lemma).unwrap_or_else(|e| panic!("{name}: {e}"));
            println!("{name} {}: {:?} rlimit {}", lemma.name, v.outcome, v.rlimit);
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{name} {}: {:?}",
                lemma.name,
                v.outcome
            );
        }
    }
}

/// Needs Z3 (scripts/smt/setup.sh): a store bound one past its array.
/// The reading of `t[i & 15] = v` (`t` of 8 words), against the lifted
/// `t[i & 7] = v` with its mask made 15: the template matches, and the
/// store's bound lemma is refuted while every other lemma proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_store_past_its_array_is_refuted_by_its_bound_lemma() {
    let z3 = z3();
    let (_, l) = both_in(&put_ir(7), "f");
    let wide = edited(&l, |body| {
        for s in body.iter_mut() {
            if let StmtKind::Update { e, .. } = &mut s.kind {
                relit(e, 7, 15);
            }
        }
    });
    let f = llvm_ir::read(&put_ir(15), "f").expect("reads");
    let c = lift_struct::certificate(&f, &wide, "past").unwrap_or_else(|e| panic!("{e}"));
    let mut outcomes = Vec::new();
    for lemma in &c.lemmas {
        let v = prove(&z3, lemma).expect("ran");
        println!("past {}: {:?} rlimit {}", lemma.name, v.outcome, v.rlimit);
        outcomes.push((lemma.name.clone(), matches!(v.outcome, Outcome::Proved)));
    }
    for (name, proved) in &outcomes {
        assert_eq!(
            *proved,
            name != "lift-rule store bound",
            "{name}: {outcomes:?}"
        );
    }
    assert!(outcomes.iter().any(|(n, _)| n == "lift-rule store bound"));
}
