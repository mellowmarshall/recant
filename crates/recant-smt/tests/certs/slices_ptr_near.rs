//! Near-miss Z3 refutations for pointer-iterator slice certificates (#477):
//! dereferencing `%end`, off-by-one latch load, unguarded empty slice, short
//! unroll bound (including `Outside::min` arrival bound), stored-memory poison,
//! poison pointer offset, and R-MIR back-edge step corruption.

use crate::slices::both_with;
use crate::slices_ptr::{ptr_prol_step2_ir, unrolled_func};
use crate::support::{prove, suite, z3};
use recant_lift::Lifted;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::{cert_split, lift_marks, lift_struct, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_syntax::span::Span;

fn lit(n: u32) -> Expr {
    Expr {
        kind: ExprKind::Lit(n),
        span: Span::new(0, 0),
    }
}

fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr {
        kind: ExprKind::Bin(op, Box::new(a), Box::new(b)),
        span: Span::new(0, 0),
    }
}

fn edited(l: &Lifted, f: impl FnOnce(&mut [Stmt])) -> Lifted {
    let mut bad_prog = l.program.clone();
    let main = bad_prog
        .procs
        .iter_mut()
        .find(|p| p.name.text == "main")
        .expect("main");
    f(&mut main.body);
    let bad_mod = recant_mir::lower::lower(&bad_prog).expect("lower");
    let mut out = l.clone();
    out.program = bad_prog;
    out.module = bad_mod;
    out
}

fn corrupt_out(stmts: &mut [Stmt], out: &str) -> usize {
    let mut hits = 0;
    for s in stmts {
        match &mut s.kind {
            StmtKind::Update {
                op: UpdateOp::Xor,
                x,
                e,
            } if x.text == out => {
                *e = bin(BinOp::Xor, e.clone(), lit(0xdead_beef));
                hits += 1;
            }
            StmtKind::If { t, f, .. } => {
                hits += corrupt_out(t, out) + corrupt_out(f, out);
            }
            _ => {}
        }
    }
    hits
}

fn corrupt_step2(stmts: &mut [Stmt]) -> usize {
    let mut hits = 0;
    for s in stmts {
        match &mut s.kind {
            StmtKind::Update { e, .. } => {
                if let ExprKind::Bin(BinOp::Add, _, rhs) = &mut e.kind
                    && matches!(rhs.kind, ExprKind::Lit(2))
                {
                    rhs.kind = ExprKind::Lit(1);
                    hits += 1;
                }
            }
            StmtKind::If { t, f, .. } => {
                hits += corrupt_step2(t) + corrupt_step2(f);
            }
            StmtKind::Loop { b, r, .. } => {
                hits += corrupt_step2(b) + corrupt_step2(r);
            }
            _ => {}
        }
    }
    hits
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_pointer_iterator_slices_are_refuted() {
    let z3 = z3();

    // 3a. Dereferencing `%end = gep %s.0, %s.1` directly (even when
    // `%s.1 == 1 < capacity == 4`, so `at64 < slice_len` refutes it).
    let deref_end_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %keep = icmp eq ptr %s.0, %end
  %one = icmp eq i64 %s.1, 1
  tail call void @llvm.assume(i1 %one)
  %b = load i8, ptr %end, align 1
  %w = zext i8 %b to i32
  %k = zext i1 %keep to i32
  %r = or i32 %w, %k
  ret i32 %r
}
";
    let (ef, el) = both_with(deref_end_ir, "f", &[("s.0", 4)]);
    let echecked = el.checked().expect("checked");
    let elift = cert_lift::lift(&ef, &echecked, &Io::of(&el), "deref-end").expect("lift");
    assert!(matches!(
        prove(&z3, &elift).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let esim = sim_lift::lift(&ef, &el, "deref-end").expect("lift-sim");
    assert!(matches!(
        prove(&z3, &esim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let est = lift_struct::check(&ef, &el).expect("lift-struct");
    let eload = est
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice load bound")
        .expect("slice load bound");
    assert!(matches!(
        prove(&z3, eload).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 3b. Off-by-one pointer-iterator loop loading `%np` (reaches `%end` on
    // the final iteration).
    let off_by_one_loop_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %np = getelementptr inbounds nuw i8, ptr %p, i64 1
  %b = load i8, ptr %np, align 1
  %w = zext i8 %b to i32
  %nacc = xor i32 %acc, %w
  %done = icmp eq ptr %np, %end
  br i1 %done, label %exit, label %loop
exit:
  %r = phi i32 [ 0, %start ], [ %nacc, %loop ]
  ret i32 %r
}
";
    let (of, ol) = both_with(off_by_one_loop_ir, "f", &[("s.0", 4)]);
    let osim = sim_lift::lift(&of, &ol, "off-by-one-loop").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &osim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let ost = lift_struct::check(&of, &ol).expect("lift-struct");
    let oload = ost
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice load bound")
        .expect("slice load bound");
    assert!(matches!(
        prove(&z3, oload).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 4. Unguarded pointer-iterator load when `%s.1 == 0`: refuted by
    // `lift-bound`, `lift-sim`, and `lift-rule slice load bound`.
    let unguarded_ptr_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  br label %loop
loop:
  %p = phi ptr [ %s.0, %start ], [ %np, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %b = load i8, ptr %p, align 1
  %w = zext i8 %b to i32
  %nacc = xor i32 %acc, %w
  %np = getelementptr inbounds nuw i8, ptr %p, i64 1
  %done = icmp eq ptr %np, %end
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %nacc
}
";
    let (uf, ul) = both_with(unguarded_ptr_ir, "f", &[("s.0", 3)]);
    let ubnd =
        lift_marks::bound(&unrolled_func(&uf, &ul.unrolled), "unguarded-ptr").expect("lift-bound");
    assert!(matches!(
        prove(&z3, &ubnd).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let usim = sim_lift::lift(&uf, &ul, "unguarded-ptr").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &usim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let ust = lift_struct::check(&uf, &ul).expect("lift-struct");
    let uload = ust
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice load bound")
        .expect("slice load bound");
    assert!(matches!(
        prove(&z3, uload).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 5a. Short unroll bound (`times - 1`) on `suite::adler32::update`
    // (lifted with `times = 1` from `cap = 3`, then claiming `capacity = 4`
    // where `times = 2` is needed): refuted by `lift-bound` and `lift-sim`.
    let (af, _) = both_with(suite::ir(), "suite::adler32::update", &[("data.0", 4)]);
    let (_, mut al) = both_with(suite::ir(), "suite::adler32::update", &[("data.0", 3)]);
    assert_eq!(al.unrolled[0].times, 1);
    al.slices[0].capacity = 4;
    al.memory.as_mut().expect("mem").memory.arrays[0].bytes = 4;
    let ast_short = lift_struct::check(&af, &al).expect("builds with short bound");
    let abnd = ast_short
        .lemmas
        .iter()
        .find(|c| c.name.starts_with("lift-bound "))
        .expect("bound lemma");
    assert!(matches!(
        prove(&z3, abnd).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let sim_short = sim_lift::lift(&af, &al, "adler-short").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &sim_short).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 5b. Arrival `Outside::min` near miss on `ptr_prol_step2` at even cap=8
    // (lifting with `times = 3` from `cap = 7`, then claiming `capacity = 8`,
    // matching `max(0, 1) = 1` -> `(8 - 1) / 2 = 3`): refuted by `lift-bound`
    // and `lift-sim` at `len == 8`.
    let (pf, _) = both_with(ptr_prol_step2_ir(), "f", &[("s.0", 8)]);
    let (_, mut pl) = both_with(ptr_prol_step2_ir(), "f", &[("s.0", 7)]);
    assert_eq!(pl.unrolled[0].times, 3);
    pl.slices[0].capacity = 8;
    pl.memory.as_mut().expect("mem").memory.arrays[0].bytes = 8;
    let pst_short = lift_struct::check(&pf, &pl).expect("builds with short bound");
    let pbnd = pst_short
        .lemmas
        .iter()
        .find(|c| c.name.starts_with("lift-bound "))
        .expect("bound lemma");
    assert!(matches!(
        prove(&z3, pbnd).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let psim = sim_lift::lift(&pf, &pl, "prol-short").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &psim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 6a. Stored-memory poison indexing `%s.0` after a pointer-iterator loop
    // (both uncorrupted and with `0xdead_beef`-corrupted output).
    let stored_poison_ptr_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1, ptr noalias noundef nonnull align 1 dereferenceable(1) %arr, i8 noundef %x, i32 noundef %k) {
start:
  %k0 = and i32 %k, 0
  %zk = zext nneg i32 %k0 to i64
  %ap = getelementptr inbounds nuw i8, ptr %arr, i64 %zk
  %v255 = or i8 %x, -1
  %p = add nuw i8 %v255, 1
  store i8 %p, ptr %ap, align 1
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %cur = phi ptr [ %s.0, %start ], [ %ncur, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %b = load i8, ptr %cur, align 1
  %wb = zext i8 %b to i32
  %nacc = add i32 %acc, %wb
  %ncur = getelementptr inbounds nuw i8, ptr %cur, i64 1
  %done = icmp eq ptr %ncur, %end
  br i1 %done, label %after, label %loop
after:
  %ld = load i8, ptr %ap, align 1
  %m = and i8 %ld, 0
  %zi = zext nneg i8 %m to i64
  %sp = getelementptr inbounds nuw i8, ptr %s.0, i64 %zi
  %sb = load i8, ptr %sp, align 1
  %sw = zext i8 %sb to i32
  %res = xor i32 %nacc, %sw
  br label %exit
exit:
  %ret = phi i32 [ 0, %start ], [ %res, %after ]
  ret i32 %ret
}
";
    let (spf, spl) = both_with(stored_poison_ptr_ir, "f", &[("s.0", 4)]);
    let spsim = sim_lift::lift(&spf, &spl, "stored-poison-ptr").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &spsim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let out_name = spl.module.vars[spl.outputs[0]].clone();
    let corrupt_l = edited(&spl, |body| {
        assert!(corrupt_out(body, &out_name) >= 1);
    });
    let csim = sim_lift::lift(&spf, &corrupt_l, "stored-poison-ptr-corrupt").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &csim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 6b. Poison pointer offset (`phi i64 [ poison, ... ]` -> `gep` -> `phi ptr` -> `load`):
    // refuted by `lift-sim` and `lift-rule slice load bound`.
    let poison_off_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {
start:
  %end = getelementptr inbounds nuw i8, ptr %s.0, i64 %s.1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %cur = phi ptr [ %s.0, %start ], [ %ncur, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %b = load i8, ptr %cur, align 1
  %wb = zext i8 %b to i32
  %nacc = add i32 %acc, %wb
  %ncur = getelementptr inbounds nuw i8, ptr %cur, i64 1
  %done = icmp eq ptr %ncur, %end
  br i1 %done, label %after, label %loop
after:
  %pk = phi i64 [ poison, %loop ]
  %pp = getelementptr inbounds nuw i8, ptr %s.0, i64 %pk
  br label %load_blk
load_blk:
  %qp = phi ptr [ %pp, %after ]
  %sb = load i8, ptr %qp, align 1
  %sw = zext i8 %sb to i32
  %res = xor i32 %nacc, %sw
  br label %exit
exit:
  %ret = phi i32 [ 0, %start ], [ %res, %load_blk ]
  ret i32 %ret
}
";
    let (pof, pol) = both_with(poison_off_ir, "f", &[("s.0", 4)]);
    let posim = sim_lift::lift(&pof, &pol, "poison-ptr-off").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &posim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let post = lift_struct::check(&pof, &pol).expect("lift-struct");
    let poload = post
        .lemmas
        .iter()
        .find(|c| c.name == "lift-rule slice load bound")
        .expect("slice load bound");
    assert!(matches!(
        prove(&z3, poload).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 7. Corrupted R-MIR back-edge step (`+ 2` -> `+ 1` on `ptr_prol_step2`):
    // refuted by `lift-sim` and `lift-struct`.
    let (bf, bl) = both_with(ptr_prol_step2_ir(), "f", &[("s.0", 5)]);
    let bad_bl = edited(&bl, |body| {
        assert!(corrupt_step2(body) >= 1);
    });
    let bsim = sim_lift::lift(&bf, &bad_bl, "bad-backedge-step").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &bsim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let bst = lift_struct::check(&bf, &bad_bl);
    assert!(
        bst.is_err()
            || bst.unwrap().lemmas.iter().any(|lem| matches!(
                prove(&z3, lem).expect("z3").outcome,
                Outcome::Refuted { .. }
            ))
    );
}
