//! The checker's reading of arrays passed by reference
//! (`recant_smt::llvm_mem`, #360) on hand-written IR in rustc's form:
//! the well-formed reading (touched words as parameters, stored words as
//! results, the layout), and each rule's near miss refused with its own
//! message. The lifter's twin refusals are in
//! `crates/recant-lift/tests/arrays.rs`.

use crate::support::{arrays_ir, demangled};
use recant_smt::llvm_ir::{self, Arg, Term};

/// A function `@f` on the arrays `a` (8 bytes, written) and `b` (8
/// bytes, read) and the word `y`, with the body `body`, and the
/// `noreturn` panic function it may call, as rustc declares it (#509).
fn arrays(body: &str) -> String {
    format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noalias noundef align 4 dereferenceable(8) %a, ptr noalias noundef readonly align 4 dereferenceable(8) %b, i32 noundef %y) {{\n{body}}}\n\ndeclare void @panic() unnamed_addr #0\n\nattributes #0 = {{ cold noinline noreturn nonlazybind uwtable \"probe-stack\"=\"inline-asm\" \"target-cpu\"=\"x86-64\" }}\n"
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
        // the walk of fixed arrays takes it (#1031): `%a`'s word is the
        // caller's on the other arm
        "a byte of `%a` stored on one arm of a branch only",
    );
    // a panic block's store (a[1] = 7) never reaches the return that
    // stores a[0]: it must not be read as that return's result
    refused(
        &arrays(&format!(
            "start:\n  %c = icmp eq i32 %y, 0\n  br i1 %c, label %bad, label %ok\nbad:\n{}  store i32 %y, ptr %p, align 4\n  tail call void @panic() #1\n  unreachable\nok:\n  store i32 %y, ptr %a, align 4\n  ret void\n",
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
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine void @f(ptr noundef align 4 dereferenceable(8) %a, ptr noundef align 4 dereferenceable(8) %b) {\nstart:\n  %x = load i32, ptr %b, align 4\n  store i32 %x, ptr %a, align 4\n  ret void\n}\n",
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
    // a widening of `i1` to `i64` is outside the subset (#1229: a `zext
    // i32` that no `getelementptr` reads is a two-word value)
    refused(
        &arrays(
            "start:\n  %c = trunc i32 %y to i1\n  %i = zext i1 %c to i64\n  %t = trunc i64 %i to i32\n  store i32 %t, ptr %a, align 4\n  ret void\n",
        ),
        "i64",
    );
}

/// The refusal of a slice whose pointer is `%<stem>.0` (#466).
fn slice(stem: &str) -> String {
    format!("slice parameter `%{stem}.0` with the run-time length `%{stem}.1`")
}

/// Slices (`&[T]`, `&mut [T]`: rustc's `ptr %x.0, i64 %x.1`) are refused
/// by name: the real programs of the fourth fixture (`crc32`'s two
/// checksums, and `huffman` and `chacha20` with a slice after the return
/// slot), and hand-written pairs. Each near miss changes one part of the
/// pair and keeps the refusal of a pointer that is no slice. The lifter's
/// twin is `crates/recant-lift/tests/slices.rs`.
#[test]
fn slices_are_refused_by_name() {
    let text = arrays_ir();
    for (path, stem) in [
        ("arrays::crc32::checksum", "data"),
        ("arrays::crc32::checksum_table", "data"),
        ("arrays::huffman::canonical_codes", "lengths"),
        ("arrays::chacha20::encrypt", "data"),
    ] {
        let sym = llvm_ir::defines(text)
            .into_iter()
            .find(|s| demangled(s) == path)
            .unwrap_or_else(|| panic!("no symbol for {path}"));
        let e = llvm_ir::read(text, &sym).expect_err(path);
        // since #509 the gate refuses `canonical_codes` and `encrypt` first,
        // at their `define` line (a parameter attribute no taken function's
        // parameter has, as `captures(address, read_provenance)`)
        if matches!(
            path,
            "arrays::huffman::canonical_codes" | "arrays::chacha20::encrypt"
        ) {
            assert!(
                e.contains("a line of no allowed shape: `define void @"),
                "{e}"
            );
            assert!(e.contains(&format!("%{stem}.0")), "{e}");
            continue;
        }
        assert!(e.starts_with(&slice(stem)), "{path}: {e}");
        assert!(e.contains("no layout places the slice"), "{e}");
    }
    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let ptr = "ptr noalias noundef nonnull align 1";
    let f = |params: &str, p: &str| {
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ndefine i32 @f({params}) {{\nstart:\n  %b = load i8, ptr %{p}, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}}\n"
        )
    };
    let read = format!("ptr noalias noundef nonnull readonly align 1 %x.0, {len} %x.1");
    refused(&f(&read, "x.0"), &slice("x"));
    refused(&f(&format!("{ptr} %x.0, {len} %x.1"), "x.0"), &slice("x"));
    refused(
        &f(&format!("i32 noundef %a, {ptr} %x.0, {len} %x.1"), "x.0"),
        &slice("x"),
    );
    for (params, p) in [
        // another value's length
        (format!("{ptr} %x.0, {len} %y.1"), "x.0"),
        // a length that is no `i64`
        (format!("{ptr} %x.0, i32 noundef %x.1"), "x.0"),
        // no `.0` on the pointer
        (format!("{ptr} %x, {len} %x.1"), "x"),
        // the pointer last
        (format!("i32 noundef %a, {ptr} %x.0"), "x.0"),
    ] {
        let e = llvm_ir::read(&f(&params, p), "f").expect_err("refused");
        assert!(
            e.contains("is not `noalias` with `dereferenceable`"),
            "{params}: {e}"
        );
    }
    // the length before the pointer: its `i64` is refused first
    refused(&f(&format!("{len} %x.1, {ptr} %x.0"), "x.0"), "i64");
}

/// Goal 1 (#471, from #466's review): unnamed slice bindings (`%0, i64 %1`
/// as in `core::slice::sort::stable::quicksort::quicksort`) are caught as
/// slices; `{*const u8, u64}` by value (`ptr noundef %s.0, i64 noundef %s.1`)
/// and `Option<&[u8]>` (`captures(address_is_null) %x.0, i64 %x.1`) keep the
/// non-slice pointer refusal; and `(&u8, usize)` (`noalias` +
/// `dereferenceable(1) %t.0, i64 ... %t.1`) is read as a 1-byte fixed array
/// first even when `slices` is active, refusing `%t.1` as a non-slice `i64`
/// parameter.
#[test]
fn unnamed_slices_and_non_slice_pairs_keep_their_distinct_refusals() {
    let text = arrays_ir();
    let qsort = llvm_ir::defines(text)
        .into_iter()
        .find(|s| s.contains("9quicksort9quicksort"))
        .expect("quicksort symbol in arrays IR");
    // since #509 the gate refuses quicksort first, at its `define` line
    let e = llvm_ir::read(text, &qsort).expect_err("quicksort refused");
    assert!(
        e.contains("a line of no allowed shape: `define void @"),
        "quicksort: {e}"
    );

    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let f = |params: &str, p: &str| {
        format!(
            "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f({params}) {{
start:
  %b = load i8, ptr %{p}, align 1
  %w = zext i8 %b to i32
  ret i32 %w
}}
"
        )
    };
    // unnamed immutable and mutable slices (`%0, %1`, and `%1, %2` after `%0`)
    for (params, p, want_ptr, want_len) in [
        (
            format!("ptr noalias noundef nonnull readonly align 1 %0, {len} %1"),
            "0",
            "0",
            "1",
        ),
        (
            format!("ptr noalias noundef nonnull align 1 %0, {len} %1"),
            "0",
            "0",
            "1",
        ),
        (
            format!("i32 noundef %0, ptr noalias noundef nonnull align 1 %1, {len} %2"),
            "1",
            "1",
            "2",
        ),
    ] {
        let want = format!("slice parameter `%{want_ptr}` with the run-time length `%{want_len}`");
        refused(&f(&params, p), &want);
    }
    // `{*const u8, u64}` by value and `Option<&[u8]>` are NOT slices
    // `Option<&[u8]>`: since #509 the gate refuses its `define` line first
    // (`captures(address_is_null)` is no parameter attribute of a taken
    // function), so the slice rules are not reached
    let opt = "ptr noalias nofree noundef readonly captures(address_is_null) %x.0, i64 %x.1";
    let e = llvm_ir::read(&f(opt, "x.0"), "f").expect_err("refused");
    assert!(
        e.contains("a line of no allowed shape: `define i32 @f("),
        "{e}"
    );
    for (params, p) in [
        ("ptr noundef %s.0, i64 noundef %s.1", "s.0"),
        // non-consecutive unnamed indices `%0, %2`
        (
            &format!("ptr noalias noundef nonnull align 1 %0, {len} %2"),
            "0",
        ),
        (
            &format!("ptr noalias noundef readonly align 1 %x.0, {len} %x.1"),
            "x.0",
        ),
    ] {
        let e = llvm_ir::read(&f(params, p), "f").expect_err("refused");
        assert!(
            e.contains("is not `noalias` with `dereferenceable`") && !e.contains("slice"),
            "{params}: {e}"
        );
    }
    // `(&u8, usize)` beside an active slice `("s.0", 4)`: `%t.0` has
    // `noalias` + `dereferenceable(1)` so it is a 1-byte fixed array first,
    // and `%t.1` is refused as a non-slice `i64` parameter (kills a mutant
    // that tests slice pairs before `noalias` + `dereferenceable`)
    let tuple_beside_slice = format!(
        "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define i32 @f(ptr noalias noundef nonnull readonly align 1 %s.0, {len} %s.1, ptr noalias noundef nonnull readonly align 1 dereferenceable(1) %t.0, {len} %t.1) {{
start:
  %b = load i8, ptr %t.0, align 1
  %w = zext i8 %b to i32
  ret i32 %w
}}
"
    );
    let e = llvm_ir::read_with(&tuple_beside_slice, "f", &[("s.0", 4)]).expect_err("refused");
    assert!(
        e.contains("i64") && !e.contains("has no capacity"),
        "tuple (&u8, usize): {e}"
    );
}
