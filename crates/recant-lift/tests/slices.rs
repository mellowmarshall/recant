//! Slice parameters (#466): `&[T]` and `&mut [T]`, rustc's pair `ptr
//! %x.0, i64 %x.1`, are refused by name with both parameters, because the
//! data memory has a fixed size and the length is a run-time `i64`
//! (`recant_lift::memory`). The real programs are the fixture's and the
//! suite's own functions; the near misses are pointer pairs in rustc's
//! form that are not a slice, which keep the refusal of a pointer that
//! is not `noalias` and `dereferenceable`. The checker's twin is in
//! recant-smt's `tests/certs/mem_reader.rs`.

#[path = "support/ir.rs"]
mod ir;

use recant_lift::{Error, lift};

/// The suite crate's root (`adler32` comes from the workloads by
/// `#[path]`).
const SUITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);

/// The refused construct of `name` in `ir`.
fn construct(ir: &str, name: &str) -> String {
    match lift(ir, name) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{name}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{name} lifted"),
    }
}

/// The refusal of a slice whose pointer is `%<stem>.0`.
fn slice(stem: &str) -> String {
    format!("a slice parameter `%{stem}.0` of run-time length `%{stem}.1` (`&[T]` or `&mut [T]`)")
}

/// The refusal of a pointer that is no slice.
const POINTER: &str = "that is not `noalias` and `dereferenceable`";

#[test]
fn real_slices_are_refused_by_name() {
    for name in ["kernels::crc32::checksum", "kernels::crc32::checksum_table"] {
        let c = construct(ir::ir(), name);
        assert!(c.starts_with(&slice("data")), "{name}: {c}");
        assert!(c.contains("the backend cannot place the slice"), "{c}");
    }
    let suite = ir::compile_crate(SUITE, "suite", 0);
    for name in ["suite::adler32::update", "suite::adler32::checksum"] {
        let c = construct(&suite, name);
        assert!(c.starts_with(&slice("data")), "{name}: {c}");
    }
}

/// `define i32 @f(<params>)` that loads byte 0 of `%p.0` or `%p`.
fn hand(params: &str, p: &str) -> String {
    format!(
        "define i32 @f({params}) {{\nstart:\n  %b = load i8, ptr %{p}, align 1\n  %w = zext i8 %b to i32\n  ret i32 %w\n}}\n"
    )
}

/// rustc's `&mut [T]` and `&[T]` are slices; each near miss changes one
/// part of the pair and is a pointer that is no slice.
#[test]
fn only_rustcs_pair_is_a_slice() {
    let len = "i64 noundef range(i64 0, -9223372036854775808)";
    let ptr = "ptr noalias noundef nonnull align 1";
    let read = format!("ptr noalias noundef nonnull readonly align 1 %x.0, {len} %x.1");
    assert!(construct(&hand(&read, "x.0"), "f").starts_with(&slice("x")));
    let write = format!("{ptr} %x.0, {len} %x.1");
    assert!(construct(&hand(&write, "x.0"), "f").starts_with(&slice("x")));
    // a slice after an integer parameter, as `adler32::update`'s
    let after = format!("i32 noundef %a, {ptr} %x.0, {len} %x.1");
    assert!(construct(&hand(&after, "x.0"), "f").starts_with(&slice("x")));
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
        let c = construct(&hand(&params, p), "f");
        assert!(c.contains(POINTER) && !c.contains("slice"), "{params}: {c}");
    }
    // the length before the pointer: no slice (the `i64` stops the
    // signature before the pointer, so the body's load is refused first)
    let c = construct(&hand(&format!("{len} %x.1, {ptr} %x.0"), "x.0"), "f");
    assert_eq!(c, "instruction `load`");
}
