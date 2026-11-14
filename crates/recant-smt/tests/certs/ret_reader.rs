//! The checker's reading of result words (`recant_smt::llvm_ret`, #263)
//! on hand-written IR in rustc's two forms: a return slot (`sret`, a store
//! per word) and an aggregate in registers (`insertvalue`). Each near
//! miss is refused with its own message; the well-formed forms read.

use recant_smt::llvm_ir::{self, Arg, Term};

/// A function `@f` returning through a return slot of `bytes` bytes with
/// the body `body`, and the `noreturn` panic function it may call, as
/// rustc declares it (#509).
fn slot(bytes: u32, body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef writable sret([{bytes} x i8]) align 4 %s, i32 noundef %a, i32 noundef %b) {{\n{body}}}\n\ndeclare void @panic() unnamed_addr #0\n\nattributes #0 = {{ cold noinline noreturn nonlazybind uwtable \"probe-stack\"=\"inline-asm\" \"target-cpu\"=\"x86-64\" }}\n"
    )
}

/// A function `@f` returning `{ i32, i32 }` with the body `body`.
fn pair(body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine {{ i32, i32 }} @f(i32 noundef %a, i32 noundef %b) {{\n{body}}}\n"
    )
}

/// The refusal of `ir`; it must contain `want`.
fn refused(ir: &str, want: &str) {
    let e = llvm_ir::read(ir, "f").expect_err("refused");
    assert!(e.contains(want), "{want:?} not in {e:?}");
}

#[test]
fn the_two_result_forms_read() {
    let f = llvm_ir::read(
        &slot(
            8,
            "start:\n  store i32 %b, ptr %s, align 4\n  %p = getelementptr inbounds nuw i8, ptr %s, i64 4\n  store i32 %a, ptr %p, align 4\n  ret void\n",
        ),
        "f",
    )
    .expect("reads");
    assert_eq!(f.rets, [32, 32]);
    assert_eq!(f.params.len(), 2, "the slot is no input");
    let ret = |n: &str| Arg::Local(n.to_string());
    assert_eq!(f.blocks[0].term, Term::Ret(vec![ret("b"), ret("a")]));
    let g = llvm_ir::read(
        &pair(
            "start:\n  %x = xor i32 %a, %b\n  %0 = insertvalue { i32, i32 } poison, i32 %x, 1\n  %1 = insertvalue { i32, i32 } %0, i32 %a, 0\n  ret { i32, i32 } %1\n",
        ),
        "f",
    )
    .expect("reads");
    assert_eq!(g.rets, [32, 32]);
    assert_eq!(g.blocks[0].term, Term::Ret(vec![ret("a"), ret("x")]));
}

#[test]
fn near_misses_of_the_return_slot_are_refused() {
    let gep = |k: u32| format!("  %p = getelementptr inbounds nuw i8, ptr %s, i64 {k}\n");
    // two stores at one offset
    refused(
        &slot(
            8,
            &format!(
                "start:\n  store i32 %a, ptr %s, align 4\n{}  store i32 %b, ptr %p, align 4\n  ret void\n",
                gep(0)
            ),
        ),
        "the return slot's words overlap at byte 0",
    );
    // a gap
    refused(
        &slot(
            8,
            &format!(
                "start:\n  %h = trunc i32 %a to i16\n  store i16 %h, ptr %s, align 4\n{}  store i32 %b, ptr %p, align 4\n  ret void\n",
                gep(4)
            ),
        ),
        "the return slot has a gap at bytes 2..4",
    );
    // a slot not covered
    refused(
        &slot(
            12,
            &format!(
                "start:\n  store i32 %a, ptr %s, align 4\n{}  store i32 %b, ptr %p, align 4\n  ret void\n",
                gep(4)
            ),
        ),
        "the return slot is not covered: 12 bytes, 8 written",
    );
    // a store in a block that branches (a conditional arm)
    refused(
        &slot(
            8,
            "start:\n  %c = icmp eq i32 %a, 0\n  br i1 %c, label %t, label %done\nt:\n  store i32 %a, ptr %s, align 4\n  br label %done\ndone:\n  ret void\n",
        ),
        "a store into the return slot in a block that branches",
    );
    // a store in a panic block, which ends with no return
    refused(
        &slot(
            8,
            "start:\n  %c = icmp eq i32 %a, 0\n  br i1 %c, label %bad, label %done\nbad:\n  store i32 %a, ptr %s, align 4\n  tail call void @panic() #1\n  unreachable\ndone:\n  ret void\n",
        ),
        "a store into the return slot in a block that ends with no return",
    );
}

#[test]
fn near_misses_of_the_returned_aggregate_are_refused() {
    // a field set twice
    refused(
        &pair(
            "start:\n  %0 = insertvalue { i32, i32 } poison, i32 %a, 0\n  %1 = insertvalue { i32, i32 } %0, i32 %b, 0\n  ret { i32, i32 } %1\n",
        ),
        "field 0 is set twice",
    );
    // a field never set
    refused(
        &pair("start:\n  %0 = insertvalue { i32, i32 } poison, i32 %a, 0\n  ret { i32, i32 } %0\n"),
        "field 1 is never set",
    );
    // a field of another width
    // an `i16` field: no production takes it (#509), so the gate refuses
    // the line before the aggregate's reader sees it
    refused(
        &pair("start:\n  %0 = insertvalue { i32, i32 } poison, i16 0, 0\n  ret { i32, i32 } %0\n"),
        "line 4: a line of no allowed shape: `%0 = insertvalue { i32, i32 } poison, i16 0, 0`",
    );
    // an aggregate built before a `br`
    refused(
        &pair(
            "start:\n  %0 = insertvalue { i32, i32 } poison, i32 %a, 0\n  %1 = insertvalue { i32, i32 } %0, i32 %b, 1\n  br label %done\ndone:\n  ret { i32, i32 } %1\n",
        ),
        "a field of the returned aggregate set in a block that branches",
    );
}
