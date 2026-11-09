//! The checker's reading of arrays passed by reference
//! (`recant_smt::llvm_mem`, #360) on hand-written IR in rustc's form:
//! the well-formed reading (touched words as parameters, stored words as
//! results, the layout), and each rule's near miss refused with its own
//! message. The lifter's twin refusals are in
//! `crates/recant-lift/tests/arrays.rs`.

use recant_smt::llvm_ir::{self, Arg, Term};

/// A function `@f` on the arrays `a` (8 bytes, written) and `b` (8
/// bytes, read) and the word `y`, with the body `body`, and the
/// `noreturn` panic function it may call.
fn arrays(body: &str) -> String {
    format!(
        "define void @f(ptr noalias noundef align 4 dereferenceable(8) %a, ptr noalias noundef readonly align 4 dereferenceable(8) %b, i32 noundef %y) {{\n{body}}}\n\ndeclare void @panic() noreturn\n"
    )
}

/// The refusal of `ir`; it must contain `want`.
fn refused(ir: &str, want: &str) {
    let e = llvm_ir::read(ir, "f").expect_err("refused");
    assert!(e.contains(want), "{want:?} not in {e:?}");
}

#[test]
fn touched_words_are_parameters_and_stored_words_results() {
    let f = llvm_ir::read(
        &arrays(
            "start:\n  %p = getelementptr inbounds nuw i8, ptr %b, i64 4\n  %x = load i32, ptr %p, align 4\n  %s = add i32 %x, %y\n  %q = getelementptr inbounds nuw i8, ptr %a, i64 4\n  store i32 %s, ptr %q, align 4\n  ret void\n",
        ),
        "f",
    )
    .expect("reads");
    let names: Vec<&str> = f.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["y", "a@4", "x"], "a[1] is stored, never loaded");
    assert_eq!(f.rets, [32]);
    assert_eq!(f.blocks[0].term, Term::Ret(vec![Arg::Local("s".into())]));
    let m = f.memory.expect("arrays");
    let bases: Vec<u32> = m.arrays.iter().map(|a| a.base).collect();
    assert_eq!((bases, m.msize), (vec![0, 2], 4));
}

#[test]
fn near_misses_of_the_memory_rules_are_refused() {
    let gep = |v: &str, p: &str, k: u64| {
        format!("  %{v} = getelementptr inbounds nuw i8, ptr %{p}, i64 {k}\n")
    };
    // a load of a word after its store
    refused(
        &arrays(
            "start:\n  store i32 %y, ptr %a, align 4\n  %x = load i32, ptr %a, align 4\n  ret void\n",
        ),
        "a load of a word after its store",
    );
    // a word loaded twice
    refused(
        &arrays(
            "start:\n  %x = load i32, ptr %b, align 4\n  %z = load i32, ptr %b, align 4\n  ret void\n",
        ),
        "a word loaded twice",
    );
    // a store in a block that branches
    refused(
        &arrays(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %t, label %done\nt:\n  store i32 %y, ptr %a, align 4\n  br label %done\ndone:\n  ret void\n",
        ),
        "a store into an array in a block that branches",
    );
    // a panic block's store (a[1] = 7) never reaches the return that
    // stores a[0]: it must not be read as that return's result
    refused(
        &arrays(&format!(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %bad, label %ok\nbad:\n{}  store i32 7, ptr %p, align 4\n  call void @panic()\n  unreachable\nok:\n  store i32 %y, ptr %a, align 4\n  ret void\n",
            gep("p", "a", 4)
        )),
        "a store into an array in a block that ends with no return (a panic block)",
    );
    // two returns that store different words
    refused(
        &arrays(&format!(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %t, label %e\nt:\n  store i32 %y, ptr %a, align 4\n  ret void\ne:\n{}  store i32 %y, ptr %q, align 4\n  ret void\n",
            gep("q", "a", 4)
        )),
        "two returns store different words",
    );
    // a pointer that may alias another: no `noalias`
    refused(
        "define void @f(ptr noundef align 4 dereferenceable(8) %a, ptr noundef align 4 dereferenceable(8) %b) {\nstart:\n  store i32 1, ptr %a, align 4\n  %x = load i32, ptr %b, align 4\n  ret void\n}\n",
        "is not `noalias` with `dereferenceable`",
    );
    // an offset that wraps past 2^32 bytes
    refused(
        &arrays(&format!(
            "start:\n{}{}  %x = load i32, ptr %q, align 4\n  ret void\n",
            gep("p", "a", 4_294_967_292),
            gep("q", "p", 8)
        )),
        "at 2^32 bytes or more",
    );
    // an access past the array
    refused(
        &arrays(&format!(
            "start:\n{}  %x = load i32, ptr %p, align 4\n  ret void\n",
            gep("p", "b", 8)
        )),
        "an `i32` access at byte 8 of `%b` (8 bytes)",
    );
    // a store at a run-time index is read (#387, `llvm_store`), its bound
    // claimed by the lift certificate, never assumed
    let f = llvm_ir::read(
        &arrays(
            "start:\n  %i = zext i32 %y to i64\n  %p = getelementptr inbounds nuw [4 x i8], ptr %a, i64 %i\n  store i32 %y, ptr %p, align 4\n  ret void\n",
        ),
        "f",
    )
    .expect("reads");
    assert_eq!(f.memory.expect("arrays").arrays[0].shadow, Some(4));
    // a widening to `i64` that no `getelementptr` reads is outside the
    // subset
    refused(
        &arrays(
            "start:\n  %i = zext i32 %y to i64\n  %t = trunc i64 %i to i32\n  store i32 %t, ptr %a, align 4\n  ret void\n",
        ),
        "i64",
    );
}
