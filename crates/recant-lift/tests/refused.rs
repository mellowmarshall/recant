//! Real Rust outside the subset (the fixture's `refused_*`, compiled by
//! rustc): each gives a clear error that names the construct, never a
//! lift.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/ir.rs"]
mod ir;

use recant_lift::{Error, lift};

fn refusal(name: &str) -> Error {
    match lift(ir::ir_host(), name) {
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

/// The gate (#509) names the line of a call of a function that is no
/// intrinsic and no panic: no production takes it.
#[test]
fn calls_are_refused() {
    let e = refusal("kernels::refused_call");
    let c = construct(&e);
    assert!(
        c.starts_with("a line of no allowed shape: `%_2 = tail call fastcc noundef i32 @")
            && c.contains("crc32_step_set"),
        "{e}"
    );
}

/// The gate (#509) names the `define` line of a function of floats: no
/// parameter production takes `float`.
#[test]
fn floats_are_refused() {
    let e = refusal("kernels::refused_float");
    assert!(
        construct(&e).starts_with("a line of no allowed shape: `define noundef float @"),
        "{e}"
    );
}

/// `refused_wide` inlines gemmlowp's doubling high multiply, whose 64-bit
/// words the lifter refused before #496; it lifts now as two-word `i64`
/// values (`tests/two64_mul.rs` runs it). Its IR with the `sdiv` by `2^31`
/// changed to a division by -3 is refused as before: `type i64` (a
/// division by 3 is in the form since #498).
#[test]
fn wide_words_lift_as_two_words() {
    assert!(lift(ir::ir_host(), "kernels::refused_wide").is_ok());
    let by3 = edit::edited(
        ir::ir_host(),
        "refused_wide",
        "%_8.i = sdiv i64 %_9.i, 2147483648",
        "%_8.i = sdiv i64 %_9.i, -3",
    );
    let e = lift(&by3, "kernels::refused_wide").expect_err("refused");
    assert_eq!(construct(&e), "type `i64`");
}

/// A loop whose update drops a bit (the CRC shift) is not reversible in
/// place, and its trip count is a run-time `n`, so there is no bound to
/// unroll it by: it is refused, not lifted with garbage or lifted wrong.
#[test]
fn irreversible_loops_are_refused() {
    let e = refusal("kernels::refused_loop");
    assert!(matches!(e, Error::NotInPlace { .. }), "{e}");
    assert!(e.to_string().contains("not an in-place update"), "{e}");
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
