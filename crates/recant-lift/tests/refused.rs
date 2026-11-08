//! Real Rust outside the subset (the fixture's `refused_*`, compiled by
//! rustc): each gives a clear error that names the construct, never a
//! lift.

#[path = "support/ir.rs"]
mod ir;

use recant_lift::{Error, lift};

fn refusal(name: &str) -> Error {
    match lift(ir::ir(), name) {
        Ok(_) => panic!("{name} lifted"),
        Err(e) => e,
    }
}

fn construct(e: &Error) -> &str {
    match e {
        Error::Unsupported { construct, .. } => construct,
        e => panic!("not an unsupported construct: {e}"),
    }
}

#[test]
fn memory_is_refused() {
    let e = refusal("kernels::refused_load");
    assert!(
        construct(&e).starts_with("a run-time index into an array"),
        "{e}"
    );
    assert!(e.to_string().contains("kernels::refused_load"), "{e}");
}

#[test]
fn calls_are_refused() {
    let e = refusal("kernels::refused_call");
    let c = construct(&e);
    assert!(
        c.starts_with("call to `@") && c.contains("crc32_step_set"),
        "{e}"
    );
}

#[test]
fn floats_are_refused() {
    let e = refusal("kernels::refused_float");
    assert_eq!(construct(&e), "instruction `fmul`");
}

#[test]
fn wide_words_are_refused() {
    let e = refusal("kernels::refused_wide");
    assert_eq!(construct(&e), "type `i64`");
}

/// A loop whose update drops a bit (the CRC shift) is not reversible in
/// place, and its trip count is a run-time `n`, so there is no bound to
/// unroll it by: it is refused, not lifted with garbage or lifted wrong.
/// The first step the in-place lift meets is `data >> (i & 31)`, a shift
/// by a value, which is stepped (#367), so no in-place step.
#[test]
fn irreversible_loops_are_refused() {
    let e = refusal("kernels::refused_loop");
    assert!(matches!(e, Error::NotInPlace { .. }), "{e}");
    assert!(
        e.to_string()
            .contains("shift by a value `%_14` is no in-place step"),
        "{e}"
    );
    assert!(e.to_string().contains("no trip-count bound"), "{e}");
}

#[test]
fn a_missing_function_is_named() {
    let e = refusal("kernels::no_such_kernel");
    assert_eq!(e, Error::NoFunction("kernels::no_such_kernel".to_string()));
}

/// A loop that reads a state word after updating it would read the new
/// word in place: refused, not lifted wrong.
#[test]
fn stale_reads_in_loops_are_refused() {
    let e = refusal("kernels::refused_stale");
    assert!(matches!(e, Error::NotInPlace { .. }), "{e}");
    assert!(e.to_string().contains("is read after"), "{e}");
}
