//! Soundness regression tests for local-array bounds, signed/unsigned loop
//! wraparound, self-recursion base-case validation, pointer provenance at
//! call sites, multi-latch input-bounded loops, and multi-return label
//! hygiene (#507, #483, #462).

use crate::alloca_arrays::ir_rv32;
use crate::edit::edited;
use recant_lift::Error;

const LAYOUT: &str = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"";
const ATTRS: &str = "attributes #0 = { nounwind \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\nattributes #1 = { nounwind }";

fn with_fn(extra: &str) -> String {
    let base = ir_rv32();
    let at = base
        .find("\nattributes #")
        .expect("attributes block in rv32 IR");
    let mut out = String::with_capacity(base.len() + extra.len() + 4);
    out.push_str(&base[..at]);
    out.push('\n');
    out.push_str(extra.trim());
    out.push('\n');
    out.push_str(&base[at..]);
    out
}

fn standalone(body: &str) -> String {
    format!("{LAYOUT}\n\n{}\n\n{ATTRS}\n", body.trim())
}

#[test]
fn loop_header_phi_not_bounded_by_current_iteration_branch_guard() {
    let ir = with_fn(
        r#"
define dso_local noundef i32 @prev_phi_oob(i32 noundef %x, i32 noundef %n) unnamed_addr #0 {
start:
  %buf = alloca [16 x i8], align 4
  call void @llvm.memset.p0.i32(ptr noundef nonnull align 4 dereferenceable(16) %buf, i8 0, i32 16, i1 false)
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 4)
  %empty = icmp eq i32 %lim, 0
  br i1 %empty, label %exit, label %loop
loop:
  %k = phi i32 [ 0, %start ], [ %k1, %latch ]
  %i = phi i32 [ %x, %start ], [ %next, %latch ]
  %prev = phi i32 [ 0, %start ], [ %i, %latch ]
  %acc = phi i32 [ 0, %start ], [ %acc1, %latch ]
  %inb = icmp ult i32 %i, 4
  br i1 %inb, label %body, label %latch
body:
  %p = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %prev
  %v = load i32, ptr %p, align 4
  %s = add i32 %acc, %v
  br label %latch
latch:
  %acc1 = phi i32 [ %acc, %loop ], [ %s, %body ]
  %next = and i32 %i, 3
  %k1 = add nuw nsw i32 %k, 1
  %more = icmp ult i32 %k1, %lim
  br i1 %more, label %loop, label %exit
exit:
  %res = phi i32 [ 0, %start ], [ %acc1, %latch ]
  ret i32 %res
}
"#,
    );
    let e = recant_lift::lift(&ir, "prev_phi_oob")
        .expect_err("prev phi must not inherit current-iteration guard on %i")
        .to_string();
    assert!(e.contains("no static upper bound"), "{e}");
}

#[test]
fn local_bounds_refuses_signed_wraparound_in_i32_and_i8_loops() {
    let ir32 = with_fn(
        r#"
define dso_local noundef i32 @wrap_i32_slt(i32 noundef %n) unnamed_addr #0 {
start:
  %buf = alloca [16 x i8], align 4
  call void @llvm.memset.p0.i32(ptr noundef nonnull align 4 dereferenceable(16) %buf, i8 0, i32 16, i1 false)
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 4)
  br label %loop
loop:
  %i = phi i32 [ 1, %start ], [ %next, %loop ]
  %acc = phi i32 [ 0, %start ], [ %acc1, %loop ]
  %p = getelementptr inbounds nuw [4 x i8], ptr %buf, i32 %i
  %v = load i32, ptr %p, align 4
  %acc1 = add i32 %acc, %v
  %next = add i32 %i, 2147483647
  %c = icmp slt i32 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %acc1
}
"#,
    );
    let e = recant_lift::lift(&ir32, "wrap_i32_slt")
        .expect_err("i32 step=i32::MAX slt 4 must be refused")
        .to_string();
    assert!(e.contains("no static upper bound"), "{e}");

    let ir8 = with_fn(
        r#"
define dso_local noundef i32 @wrap_i8_sle(i32 noundef %n) unnamed_addr #0 {
start:
  %buf = alloca [64 x i8], align 1
  call void @llvm.memset.p0.i32(ptr noundef nonnull align 1 dereferenceable(64) %buf, i8 0, i32 64, i1 false)
  %n8 = trunc i32 %n to i8
  %lim = and i8 %n8, 127
  br label %loop
loop:
  %i = phi i8 [ 0, %start ], [ %next, %loop ]
  %acc = phi i32 [ 0, %start ], [ %acc1, %loop ]
  %h = lshr i8 %i, 1
  %idx = zext i8 %h to i32
  %p = getelementptr inbounds nuw i8, ptr %buf, i32 %idx
  %b = load i8, ptr %p, align 1
  %bz = zext i8 %b to i32
  %acc1 = add i32 %acc, %bz
  %next = add i8 %i, 1
  %c = icmp sle i8 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %acc1
}
"#,
    );
    let e = recant_lift::lift(&ir8, "wrap_i8_sle")
        .expect_err("i8 step=1 sle 127 must be refused")
        .to_string();
    assert!(e.contains("out of bounds"), "{e}");
}

#[test]
fn self_recursion_with_range_attr_wrong_or_missing_base_case_is_refused() {
    let wrong_base = standalone(
        r#"
define dso_local noundef i32 @rec_wrong_base(i32 noundef range(i32 1, 5) %n, i32 noundef %x) unnamed_addr #0 {
start:
  %c = icmp eq i32 %n, 2
  br i1 %c, label %base, label %rec
base:
  ret i32 %x
rec:
  %d = add i32 %n, -1
  %r = call noundef i32 @rec_wrong_base(i32 noundef %d, i32 noundef %x) #1
  %s = add i32 %r, %n
  ret i32 %s
}
"#,
    );
    let e = recant_lift::lift(&wrong_base, "rec_wrong_base")
        .expect_err("wrong base case with range(1, 5) must fail");
    assert!(!matches!(e, Error::Internal(_)), "unexpected internal: {e}");
    assert!(e.to_string().contains("a recursive call of"), "{e}");

    let no_base = standalone(
        r#"
define dso_local noundef i32 @rec_no_base(i32 noundef range(i32 1, 5) %n) unnamed_addr #0 {
start:
  %d = add i32 %n, -1
  %r = call noundef i32 @rec_no_base(i32 noundef %d) #1
  %s = add i32 %r, %n
  ret i32 %s
}
"#,
    );
    let e = recant_lift::lift(&no_base, "rec_no_base")
        .expect_err("missing base case with range(1, 5) must fail cleanly");
    assert!(!matches!(e, Error::Internal(_)), "unexpected internal: {e}");
    assert!(e.to_string().contains("a recursive call of"), "{e}");
}

#[test]
fn call_with_array_refuses_oob_gep_select_null_and_subslice_select() {
    let ir = ir_rv32();

    let oob_gep = edited(
        ir,
        "14local_call_arr",
        "  %buf = alloca [16 x i8], align 4",
        "  %buf = alloca [16 x i8], align 4\n  %bad = getelementptr inbounds nuw i8, ptr %buf, i32 32",
    );
    let oob_gep = edited(
        &oob_gep,
        "14local_call_arr",
        "dereferenceable(16) %buf, i32",
        "dereferenceable(16) %bad, i32",
    );
    let e = recant_lift::lift(&oob_gep, "arrays_recur::k::local_call_arr")
        .expect_err("OOB inbounds GEP to call must fail")
        .to_string();
    assert!(
        e.contains("no statically bounded array base or constant offset"),
        "{e}"
    );

    let sel_null = edited(
        ir,
        "14local_call_arr",
        "  %buf = alloca [16 x i8], align 4",
        "  %buf = alloca [16 x i8], align 4\n  %sel_c = icmp eq i32 %a, 0\n  %bad = select i1 %sel_c, ptr null, ptr %buf",
    );
    let sel_null = edited(
        &sel_null,
        "14local_call_arr",
        "dereferenceable(16) %buf, i32",
        "dereferenceable(16) %bad, i32",
    );
    let e = recant_lift::lift(&sel_null, "arrays_recur::k::local_call_arr")
        .expect_err("select with null to call must fail")
        .to_string();
    assert!(
        e.contains("no statically bounded array base or constant offset"),
        "{e}"
    );

    let sub_sel = edited(
        ir,
        "14local_call_arr",
        "  %buf = alloca [16 x i8], align 4",
        "  %buf = alloca [32 x i8], align 4\n  %p8 = getelementptr inbounds nuw i8, ptr %buf, i32 8\n  %sel_c = icmp eq i32 %a, 0\n  %bad = select i1 %sel_c, ptr %buf, ptr %p8",
    );
    let sub_sel = edited(
        &sub_sel,
        "14local_call_arr",
        "dereferenceable(16) %buf, i32",
        "dereferenceable(16) %bad, i32",
    );
    let e = recant_lift::lift(&sub_sel, "arrays_recur::k::local_call_arr")
        .expect_err("differing-offset sub-slice select to call must fail")
        .to_string();
    assert!(
        e.contains("no statically bounded array base or constant offset"),
        "{e}"
    );
}

#[test]
fn input_bounded_loops_refuse_multilatch_underflow_ne_skip_and_wraparound() {
    let assert_no_bound = |ir: &str, sym: &str, what: &str| {
        let e = recant_lift::lift(ir, sym).expect_err(what).to_string();
        assert!(
            e.contains("no trip-count bound") || e.contains("has no bound"),
            "{what}: expected loop-bound refusal, got {e}"
        );
    };

    let multi_underflow = with_fn(
        r#"
define dso_local noundef i32 @ml_underflow(i32 noundef %n) unnamed_addr #0 {
start:
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 10)
  br label %head
head:
  %p = phi i32 [ %lim, %start ], [ %p1, %l1 ], [ %p2, %l2 ]
  %a = phi i32 [ 0, %start ], [ %a1, %l1 ], [ %a2, %l2 ]
  %done = icmp eq i32 %p, 0
  br i1 %done, label %exit, label %chk
chk:
  %ge2 = icmp uge i32 %p, 2
  br i1 %ge2, label %l2, label %l1
l1:
  %p1 = add i32 %p, -1
  %a1 = add i32 %a, 1
  br label %head
l2:
  %p2 = add i32 %p, -3
  %a2 = add i32 %a, 3
  br label %head
exit:
  ret i32 %a
}
"#,
    );
    assert_no_bound(&multi_underflow, "ml_underflow", "multi-latch underflow");

    let ne_skip = with_fn(
        r#"
define dso_local noundef i32 @ne_skip(i32 noundef %n) unnamed_addr #0 {
start:
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 10)
  %z = icmp eq i32 %lim, 0
  br i1 %z, label %exit, label %loop
loop:
  %i = phi i32 [ 0, %start ], [ %next, %loop ]
  %a = phi i32 [ 1, %start ], [ %a1, %loop ]
  %a1 = mul i32 %a, %i
  %next = add i32 %i, 2
  %c = icmp ne i32 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  %r = phi i32 [ 0, %start ], [ %a1, %loop ]
  ret i32 %r
}
"#,
    );
    assert_no_bound(&ne_skip, "ne_skip", "Pred::Ne with step=2");

    let ne_zero_wrap = with_fn(
        r#"
define dso_local noundef i32 @ne_zero_wrap(i32 noundef %n) unnamed_addr #0 {
start:
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 10)
  br label %loop
loop:
  %i = phi i32 [ 0, %start ], [ %next, %loop ]
  %a = phi i32 [ 1, %start ], [ %a1, %loop ]
  %a1 = mul i32 %a, %i
  %next = add i32 %i, 1
  %c = icmp ne i32 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %a1
}
"#,
    );
    assert_no_bound(&ne_zero_wrap, "ne_zero_wrap", "Pred::Ne latch lim=0 wrap");

    let wrap_i8 = standalone(
        r#"
define dso_local noundef i32 @up_wrap_i8(i32 noundef %n) unnamed_addr #0 {
start:
  %n8 = trunc i32 %n to i8
  %lim = and i8 %n8, 127
  br label %loop
loop:
  %i = phi i8 [ 0, %start ], [ %next, %loop ]
  %a = phi i32 [ 1, %start ], [ %a1, %loop ]
  %iz = zext i8 %i to i32
  %a1 = mul i32 %a, %iz
  %next = add i8 %i, 1
  %c = icmp sle i8 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %a1
}
"#,
    );
    assert_no_bound(&wrap_i8, "up_wrap_i8", "i8 sle 127 wraparound");

    let wrap_i32 = with_fn(
        r#"
define dso_local noundef i32 @up_wrap_i32(i32 noundef %n) unnamed_addr #0 {
start:
  %lim = tail call i32 @llvm.umin.i32(i32 %n, i32 4)
  br label %loop
loop:
  %i = phi i32 [ 1, %start ], [ %next, %loop ]
  %a = phi i32 [ 1, %start ], [ %a1, %loop ]
  %a1 = mul i32 %a, %i
  %next = add i32 %i, 2147483647
  %c = icmp slt i32 %next, %lim
  br i1 %c, label %loop, label %exit
exit:
  ret i32 %a1
}
"#,
    );
    assert_no_bound(&wrap_i32, "up_wrap_i32", "i32 step=i32::MAX slt 4 wrap");
}

#[test]
fn multi_return_callee_with_ret_label_refuses_cleanly() {
    let ir = standalone(
        r#"
define internal fastcc noundef i32 @callee_ret(ptr noalias nofree noundef readonly align 4 dereferenceable(4) %p, i32 noundef %x) unnamed_addr #0 {
start:
  %c = icmp eq i32 %x, 0
  br i1 %c, label %ret, label %other
ret:
  %v0 = load i32, ptr %p, align 4
  ret i32 %v0
other:
  %v1 = load i32, ptr %p, align 4
  %s = add i32 %v1, 1
  ret i32 %s
}

define dso_local noundef i32 @caller_ret(i32 noundef %x) unnamed_addr #0 {
start:
  %buf = alloca [4 x i8], align 4
  store i32 %x, ptr %buf, align 4
  %r = call fastcc noundef i32 @callee_ret(ptr noalias nofree noundef align 4 dereferenceable(4) %buf, i32 noundef %x) #1
  ret i32 %r
}
"#,
    );
    let e = recant_lift::lift(&ir, "caller_ret")
        .expect_err("multi-return callee with `ret:` label must refuse cleanly")
        .to_string();
    assert!(e.contains("clashes with the callee"), "{e}");
}
