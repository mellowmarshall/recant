//! Z3 near-miss refutations for slice certificates (#471): `pre_slice` width
//! and presence, Rule 6 counted-loop off-by-one, unguarded slice load, mutated
//! slice copy-in offset, 64-bit `lemmas_64` overflow, and stored-memory poison
//! indexing a slice after an unrolled counted loop (`sim_lift::Query::bound`).

use crate::slices::{both_with, head_ir, two_slices_ir};
use crate::stores::edited;
use crate::support::{arrays_ir, prove, z3};
use recant_lift::ops::{bin, lit};
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::{cert_split, lift_struct, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, MemOp, Stmt, StmtKind, UpdateOp};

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

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn near_misses_of_slice_certificates_are_refuted() {
    let z3 = z3();
    let ir = head_ir("i8", 1, i64::MIN);
    let (f, l) = both_with(&ir, "f", &[("s.0", 4)]);
    let checked = l.checked().expect("checked");

    // 1. Replacing the full 64-bit `(bvule p0 (_ bv4 64))` precondition
    //    with a low-32-bit check `(bvule ((_ extract 31 0) p0) (_ bv4 32))`
    //    lets `p0 = 2^32` satisfy the R-MIR low-word check (`0 <= 4`) while
    //    LLVM takes `p0 != 0`: refuted by both `lift` and `lift-sim`!
    for (p_var, mut c) in [
        (
            "p0",
            cert_lift::lift(&f, &checked, &Io::of(&l), "low32-lift").expect("lift"),
        ),
        (
            "e_p0",
            sim_lift::lift(&f, &l, "low32-sim").expect("lift-sim"),
        ),
    ] {
        let from = format!("(bvule {p_var} (_ bv4 64))");
        let to = format!("(bvule ((_ extract 31 0) {p_var}) (_ bv4 32))");
        assert!(c.query.contains(&from), "{}", c.name);
        c.query = c.query.replace(&from, &to);
        let v = prove(&z3, &c).expect("z3");
        assert!(
            matches!(v.outcome, Outcome::Refuted { .. }),
            "{}: {:?}",
            c.name,
            v.outcome
        );
    }

    // 2. Dropping `pre_slice` altogether is refuted (`len > capacity`).
    let mut no_pre = cert_lift::lift(&f, &checked, &Io::of(&l), "no-pre").expect("lift");
    assert!(no_pre.query.contains("(bvule p0 (_ bv4 64))"));
    no_pre.query = no_pre.query.replace("(bvule p0 (_ bv4 64))", "true");
    assert!(matches!(
        prove(&z3, &no_pre).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 3. Counted-loop `times - 1` on `crc32::checksum` (lifting with `times = 3`
    //    from `cap = 3`, then claiming `capacity = 4` where `times` must be 4):
    //    refuted by both `lift-bound` and `lift-sim` at `len == 4`.
    let (cf, _) = both_with(arrays_ir(), "arrays::crc32::checksum", &[("data.0", 4)]);
    let (_, mut cl) = both_with(arrays_ir(), "arrays::crc32::checksum", &[("data.0", 3)]);
    cl.slices[0].capacity = 4;
    cl.memory.as_mut().expect("mem").memory.arrays[0].bytes = 4;
    let st_short = lift_struct::check(&cf, &cl).expect("builds with short bound");
    let bound_lem = st_short
        .lemmas
        .iter()
        .find(|c| c.name.starts_with("lift-bound "))
        .expect("bound lemma");
    assert!(matches!(
        prove(&z3, bound_lem).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let sim_short = sim_lift::lift(&cf, &cl, "short-bound").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &sim_short).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 4. Unguarded load of `s[0]` (reads `[len, capacity)` when `len == 0`):
    //    refuted by `lift` (`oob`), `lift-sim` (`oob`), and `lift-struct`'s
    //    `lift-rule slice load bound` (`0 < len` fails at `len == 0`).
    let unguarded_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {\nstart:\n  %b = load i8, ptr %s.0, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}\n";
    let (uf, ul) = both_with(unguarded_ir, "f", &[("s.0", 4)]);
    let uchecked = ul.checked().expect("checked");
    let ulift = cert_lift::lift(&uf, &uchecked, &Io::of(&ul), "unguarded").expect("lift");
    assert!(matches!(
        prove(&z3, &ulift).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let usim = sim_lift::lift(&uf, &ul, "unguarded").expect("lift-sim");
    assert!(matches!(
        prove(&z3, &usim).expect("z3").outcome,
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

    // 5. Mutated MXOR offset in two-slice R-MIR (`m[4]` -> `m[3]`): refused
    //    by `lift-struct`, and refuted by `lift` and `lift-sim`.
    let (tf, tl) = both_with(&two_slices_ir(), "f", &[("a.0", 4), ("b.0", 4)]);
    let mut bad_prog = tl.program.clone();
    let main = bad_prog
        .procs
        .iter_mut()
        .find(|p| p.name.text == "main")
        .expect("main");
    fn edit_mxor(stmts: &mut [Stmt]) {
        for s in stmts {
            match &mut s.kind {
                StmtKind::Mem {
                    op: MemOp::Xor, e, ..
                } => relit(e, 4, 3),
                StmtKind::If { t, f, .. } => {
                    edit_mxor(t);
                    edit_mxor(f);
                }
                _ => {}
            }
        }
    }
    edit_mxor(&mut main.body);
    let bad_mod = recant_mir::lower::lower(&bad_prog).expect("lower");
    let mut bad_l = tl.clone();
    bad_l.program = bad_prog;
    bad_l.module = bad_mod;
    assert!(lift_struct::check(&tf, &bad_l).is_err());
    let bad_checked = bad_l.checked().expect("checked");
    let bad_lift = cert_lift::lift(&tf, &bad_checked, &Io::of(&bad_l), "bad-mxor").expect("lift");
    assert!(matches!(
        prove(&z3, &bad_lift).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
    let bad_sim = sim_lift::lift(&tf, &bad_l, "bad-mxor").expect("lift-sim");
    assert!(matches!(
        prove(&z3, &bad_sim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 6. 64-bit wraparound near miss on the `lemmas_64` correspondence:
    //    without the slice-derived `< 2^32` sum bound, `add i64`'s `lemmas_64`
    //    is refuted at `a = 2^32 - 1, b = 1`.
    let add_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1) {\nstart:\n  %n = add i64 %s.1, 1\n  %c = icmp eq i64 %n, 2\n  %r = zext i1 %c to i32\n  ret i32 %r\n}\n";
    let (af, al) = both_with(add_ir, "f", &[("s.0", 4)]);
    let ast = lift_struct::check(&af, &al).expect("lift-struct");
    let mut add_lem = ast
        .lemmas
        .iter()
        .find(|c| c.name.contains("add") && c.query.contains("(_ BitVec 64)"))
        .expect("64-bit add rule lemma")
        .clone();
    add_lem.query = add_lem.query.replace("(_ bv4 64)", "(_ bv4294967295 64)");
    assert!(matches!(
        prove(&z3, &add_lem).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));

    // 7. Stored-memory poison indexing a slice after an unrolled counted loop:
    //    `%v255 = or i8 %x, -1` is 255, so `%p = add nuw i8 %v255, 1` is always
    //    `(bits = 0, poison = true)`, stored into `%arr[0]`, loaded after the
    //    counted loop when `%s.1 != 0`, masked `& 0` (`bits = 0 < %s.1`,
    //    `poison = true`), and used to index `%s.0`. `sim_lift::Query::bound`
    //    must use `encode_poison` so `not oob` refutes both the uncorrupted
    //    program and a program whose `len != 0` arm is corrupted with
    //    `0xdead_beef` (which `encode` without poison vacuously proved!).
    let poison_idx_ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, i64 noundef range(i64 0, -9223372036854775808) %s.1, ptr noalias noundef nonnull align 1 dereferenceable(1) %arr, i8 noundef %x, i32 noundef %k) {
start:
  %k0 = and i32 %k, 0
  %zk = zext nneg i32 %k0 to i64
  %ap = getelementptr inbounds nuw i8, ptr %arr, i64 %zk
  %v255 = or i8 %x, -1
  %p = add nuw i8 %v255, 1
  store i8 %p, ptr %ap, align 1
  %e = icmp eq i64 %s.1, 0
  br i1 %e, label %exit, label %loop
loop:
  %i = phi i64 [ 0, %start ], [ %ni, %loop ]
  %acc = phi i32 [ 0, %start ], [ %nacc, %loop ]
  %ni = add nuw nsw i64 %i, 1
  %nacc = add i32 %acc, 1
  %done = icmp eq i64 %ni, %s.1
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
    let (pf, pl) = both_with(poison_idx_ir, "f", &[("s.0", 4)]);
    let psim = sim_lift::lift(&pf, &pl, "stored-poison-idx").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &psim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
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
    let out_name = pl.module.vars[pl.outputs[0]].clone();
    let corrupt_l = edited(&pl, |body| {
        assert!(corrupt_out(body, &out_name) >= 1);
    });
    let csim = sim_lift::lift(&pf, &corrupt_l, "stored-poison-corrupt").expect("lift-sim");
    assert!(matches!(
        cert_split::prove(&z3, &csim).expect("z3").outcome,
        Outcome::Refuted { .. }
    ));
}
