//! Poison word by word in `lift-sim`'s memory (#459,
//! `recant_smt::sim_lift_mem`): the reading's memory at each cut has the
//! poison of each word, so the claims at a loop's arrival and at the end
//! waive exactly the words LLVM leaves poison.
//!
//! - **At the end** (no loop): #443's cases of `lift`
//!   (`stores_poison.rs`) against `lift-sim`. The waived word proves, and
//!   main's `lift-sim` (no poison in its memory) refuted it; the arm's
//!   word, a word stored again and another word are refuted.
//! - **At a loop's entry:** `t[i & 7] = v +nuw u[0]`, then a loop of `i`
//!   passes that touches no memory ([`looped_poison_ir`]). The lifted
//!   program (of the same function with a plain `add`) stores the sum `^
//!   z`, `z` 1 where the add wraps: its store's `h ^= x`, and the mirror's,
//!   made `h ^= x ^ z` ([`stored`]), so every variable stays the reading's
//!   value and only the stored word changes. The claim at the loop's entry
//!   waives the poison word, so it proves (main refuted it). The near
//!   miss stores the sum `^ z ^ 1`, changed where the add does not wrap:
//!   the word is defined there, and only the claim at the loop's entry
//!   sees it (the segment from the top starts from one memory on both
//!   sides).
//! - **Outside the shadows:** the lifted `looped_ir` with its history word
//!   exchanged with data word 0 (an array word, not a shadow word) after
//!   the store before the loop, and back before that store's mirror: the
//!   memory at the loop's entry is the reading's in every shadow word, but
//!   not outside, which only the claim's first part sees.
//! - **At a back edge** the top has no word poison, so its claim waives
//!   no word unless the segment made it poison itself (no store runs in a
//!   loop): `stores_sim.rs`'s near miss of an exchange on each pass but
//!   the last stays refuted.
//! - **No poison at a loop's top** (#459's review): `t[i & 7] = v`, a loop
//!   of `i` passes, then `t[j] = u[t[j] & 7]` with `j = (i >> 3) & 7`
//!   ([`loaded_index_ir`]), against its own lifted program. No store
//!   writes poison, so it must prove, as on main: with a free poison flag
//!   for each shadow word at the top, the loaded index is poison where a
//!   flag is set, and the `oob` claim refuted it.

use crate::stores::{at_run_time, both_in, edited};
use crate::stores_poison::{V, poison_arm, poison_tail_ir};
use crate::support::stores_ir::{at, looped_ir, store_fn};
use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_lift::ops::{bin, lit, var};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::sim_lift;
use recant_syntax::ast::{BinOp, Expr, ExprKind, MemOp, Stmt, StmtKind, UpdateOp};

/// `t[i & 7] = v +nuw u[0]` (`+` without `nuw`), then a loop of `i`
/// passes that touches no memory, then `ret void`; `%z` is 1 where the
/// add wraps.
fn looped_poison_ir(nuw: bool) -> String {
    let add = if nuw { "add nuw" } else { "add" };
    store_fn(&format!(
        "  %w = load i32, ptr %u, align 4\n  %a = {add} i32 %v, %w\n{}  %c = icmp ult i32 %a, %v\n  %z = zext i1 %c to i32\n  %x = xor i32 %a, 0\n  store i32 %x, ptr %p, align 4\n  br label %l\nl:\n  %n = phi i32 [ 0, %start ], [ %n1, %l ]\n  %n1 = add i32 %n, 1\n  %e = icmp eq i32 %n1, %i\n  br i1 %e, label %done, label %l\ndone:\n  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// `t[i & 7] = v`, a loop of `i` passes that touches no memory, then
/// `t[j] = u[t[j] & 7]` for `j = (i >> 3) & 7`: an index loaded from a
/// written word after a loop (#459's review).
fn loaded_index_ir() -> String {
    store_fn(&format!(
        "{}  store i32 %v, ptr %p, align 4\n  br label %l\nl:\n  %n0 = phi i32 [ 0, %start ], [ %n1, %l ]\n  %n1 = add i32 %n0, 1\n  %ee = icmp eq i32 %n1, %i\n  br i1 %ee, label %done, label %l\ndone:\n  %h2 = lshr i32 %i, 3\n  %n2 = and i32 %h2, 7\n  %j2 = zext nneg i32 %n2 to i64\n  %r2 = getelementptr inbounds nuw [4 x i8], ptr %t, i64 %j2\n  %o = load i32, ptr %r2, align 4\n  %g = and i32 %o, 7\n  %gj = zext nneg i32 %g to i64\n  %q = getelementptr inbounds nuw [4 x i8], ptr %u, i64 %gj\n  %y = load i32, ptr %q, align 4\n  store i32 %y, ptr %r2, align 4\n  ret void\n",
        at(7, "[4 x i8]")
    ))
}

/// `l` (of `looped_poison_ir(false)`) with its store's word `^ change`:
/// each `h ^= e` into the history word `h` of the store (in `C` and in
/// its mirror) made `h ^= e ^ change`.
fn stored(l: &Lifted, change: &Expr) -> Lifted {
    edited(l, |body: &mut Vec<Stmt>| {
        let h = body
            .iter()
            .find(|s| at_run_time(s, MemOp::Exch))
            .and_then(|s| match &s.kind {
                StmtKind::Mem { x, .. } => Some(x.text.clone()),
                _ => None,
            })
            .expect("a store");
        let mut n = 0;
        for s in body.iter_mut() {
            if let StmtKind::Update {
                op: UpdateOp::Xor,
                x,
                e,
            } = &mut s.kind
                && x.text == h
            {
                *e = bin(BinOp::Xor, e.clone(), change.clone());
                n += 1;
            }
        }
        assert_eq!(n, 2, "{h}");
    })
}

fn sim(f: &Func, l: &Lifted, what: &str) -> Certificate {
    sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}"))
}

fn read(ir: &str) -> Func {
    llvm_ir::read(ir, "f").unwrap_or_else(|e| panic!("{e}"))
}

/// `l` (of `looped_ir(false)`) with its first store's history word
/// exchanged with data word 0 after the store, and back before the
/// store's mirror: at the loop's entry, data word 0 is the old shadow
/// word, and every shadow word is the reading's.
fn outside_shadow(l: &Lifted) -> Lifted {
    edited(l, |body: &mut Vec<Stmt>| {
        let at: Vec<usize> = (0..body.len())
            .filter(|i| at_run_time(&body[*i], MemOp::Exch))
            .collect();
        let (Some(&c), Some(&u)) = (at.first(), at.last()) else {
            panic!("no store")
        };
        assert!(c < u, "{at:?}");
        let StmtKind::Mem { x, .. } = &body[c].kind else {
            unreachable!()
        };
        let swap = Stmt {
            kind: StmtKind::Mem {
                op: MemOp::Exch,
                x: x.clone(),
                e: Expr {
                    kind: ExprKind::Lit(0),
                    span: body[c].span,
                },
            },
            span: body[c].span,
        };
        body.insert(u, swap.clone());
        body.insert(c + 1, swap);
    })
}

/// The cases: what, the reading, the lifted program, and whether it
/// proves.
fn cases() -> Vec<(&'static str, Func, Lifted, bool)> {
    let (looped, plain) = (
        read(&looped_poison_ir(true)),
        both_in(&looped_poison_ir(false), "f").1,
    );
    // the carry indicator `%z = zext (icmp ult %a, %v)` (since #672 dead `%z`
    // folds away without allocating an ancilla, so read `%a < %v` directly)
    let a_var = plain.values["a"].clone();
    let v_var = plain
        .program
        .vars
        .iter()
        .find(|n| n.text.ends_with("_v"))
        .expect("parameter `%v`")
        .text
        .clone();
    let z = || bin(BinOp::Lt, var(&a_var), var(&v_var));
    let tail = |t: &str| read(&poison_tail_ir(true, t));
    let tail_lifted = |t: &str| both_in(&poison_tail_ir(false, t), "f").1;
    let joined = poison_arm(V);
    let waived = format!(
        "  %y = xor i32 %a, %z\n  store i32 %y, ptr %p, align 4\n{}",
        poison_arm(V)
    );
    let other = "  %o = load i32, ptr %r, align 4\n  %x = xor i32 %o, %z\n  store i32 %x, ptr %r, align 4\n";
    let (f, l) = both_in(&looped_ir(false), "f");
    let loaded = both_in(&loaded_index_ir(), "f");
    vec![
        (
            "waived at the end",
            tail(&joined),
            tail_lifted(&waived),
            true,
        ),
        (
            "the arm's word",
            tail(&joined),
            tail_lifted(&poison_arm("  %x = xor i32 %v, %z\n")),
            false,
        ),
        (
            "stored again",
            tail("  store i32 %v, ptr %p, align 4\n"),
            tail_lifted("  %x = xor i32 %v, %z\n  store i32 %x, ptr %p, align 4\n"),
            false,
        ),
        ("another word", tail(""), tail_lifted(other), false),
        (
            "waived at a loop's entry",
            looped.clone(),
            stored(&plain, &z()),
            true,
        ),
        (
            "a defined word at a loop's entry",
            looped,
            stored(&plain, &bin(BinOp::Xor, z(), lit(1))),
            false,
        ),
        ("a word outside the shadows", f, outside_shadow(&l), false),
        ("a loaded index after a loop", loaded.0, loaded.1, true),
    ]
}

/// The loop's segment from its top starts from a memory with no word
/// poison (the module documentation), and every case reads (no solver).
#[test]
fn lift_sim_poison_cases_read() {
    for (what, f, l, _) in cases() {
        let c = sim(&f, &l, what);
        let tops = l.headers.len();
        // the top's poison: no word poison, and no free flag
        let top = c.query.lines().find(|t| t.starts_with("(define-fun tp"));
        assert_eq!(top.is_some(), tops > 0, "{what}");
        if let Some(t) = top {
            let defined =
                "() (Array (_ BitVec 32) Bool) ((as const (Array (_ BitVec 32) Bool)) false))";
            assert!(t.ends_with(defined), "{what}: {t}");
        }
        assert!(!c.query.contains("h0_z"), "{what}");
        assert!(
            c.query
                .contains("At C's end, a result word M leaves poison is waived."),
            "{what}"
        );
    }
}

/// Needs Z3 (scripts/smt/setup.sh): each waived case proves, and each
/// near miss is refuted (the module documentation).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lift_sim_waives_exactly_the_poison_words() {
    let z3 = z3();
    for (what, f, l, proves) in cases() {
        let v = prove(&z3, &sim(&f, &l, what)).unwrap_or_else(|e| panic!("{what}: {e}"));
        println!(
            "lift-sim poison {what}: {:?} rlimit {}",
            v.outcome, v.rlimit
        );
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
