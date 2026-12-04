//! `poly1305::mac` (#1017, slice S4 of #962) in the RV32IM IR of the whole
//! `recant-workloads` library (`key_gen_ir::ir`), read at the message's
//! capacity [`CAP`], and at Baseline A's [`RFC_CAP`] (slice S5): its
//! symbol, its one-line near misses and its IR mutants. Shared between `recant-lift/tests/lift/mac.rs` (the inputs,
//! against the native function) and `recant-smt/tests/certs/mac.rs`.

use super::key_gen_ir;

/// The message's capacity: one block, one iteration of the block loop.
pub const CAP: u32 = 16;

/// The slice capacities both readers read `mac` with.
pub const SLICES: [(&str, u32); 1] = [("msg.0", CAP)];

/// RFC 8439 §2.5.2's 34-byte message, Baseline A's `poly1305` input:
/// three iterations of the block loop, the last a 2-byte block.
pub const RFC_CAP: u32 = 34;

/// The slice capacities both readers read `mac` with at [`RFC_CAP`].
pub const RFC_SLICES: [(&str, u32); 1] = [("msg.0", RFC_CAP)];

/// The IR of the whole library, once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    key_gen_ir::ir(manifest_dir, tmp_dir)
}

/// `poly1305::mac`'s symbol in `ir`.
pub fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "poly1305", "mac")
}

/// `ir` with the one line of `mac` that holds `needle` changed to `to`.
pub fn edit(ir: &str, needle: &str, to: &str) -> String {
    key_gen_ir::edit(ir, &symbol(ir), needle, |l| l.replacen(needle, to, 1))
}

/// The tag's sum, `h128 + s`.
const SUM: &str = "%42 = add i128 %41, %_10.sroa.4.sroa.0.0.copyload";
/// Limb 4's shift, `u128::from(h[4]) << 104`.
const TOP: &str = "%_4.i.4.i = shl i128 %40, 104";
/// The block buffer's fill.
const FILL: &str = "dereferenceable(17) %b, i8 0, i32 17, i1 false)";

/// A one-line edit of `mac`'s real IR and the construct both readers'
/// refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The construct both refusals name.
    pub names: &'static str,
}

/// The near misses of `mac`: an `i128` line the form does not take in
/// place of one it does, and the block buffer without its fill, each
/// refused by name by both readers.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, (needle, to), names| NearMiss {
        what,
        ir: edit(ir, needle, to),
        names,
    };
    vec![
        nm(
            "a quotient for the sum (#1211: a two-local product lifts)",
            (SUM, "%42 = udiv i128 %41, %_10.sroa.4.sroa.0.0.copyload"),
            "(`udiv i128`)",
        ),
        nm(
            "a product with constant lhs",
            (SUM, "%42 = mul i128 5, %41"),
            "(`mul i128`)",
        ),
        nm(
            "a remainder for the sum (#1211: a two-local difference lifts)",
            (SUM, "%42 = urem i128 %41, %_10.sroa.4.sroa.0.0.copyload"),
            "(`urem i128`)",
        ),
        nm(
            "a shift by a value",
            (TOP, "%_4.i.4.i = shl i128 %40, %40"),
            "(`shl i128`)",
        ),
        nm(
            "a sum with constant lhs",
            (SUM, "%42 = add i128 1, %41"),
            "(`add i128`)",
        ),
        NearMiss {
            what: "the block buffer's fill dropped",
            ir: key_gen_ir::edit(ir, &symbol(ir), FILL, |_| {
                "  call void @llvm.lifetime.start.p0(ptr nonnull %b)".to_string()
            }),
            names: "a local array `%b`: a store at a run-time byte before a fill sets byte 0",
        },
    ]
}

/// IR mutants of `mac` that both readers take, and the inputs tell apart
/// from the real function: limb 4 shifted by 103, the `or` of limb 4
/// dropped, limb 3 extended for limb 4, the tag's sum an `or`, and the
/// pad byte `b[len]` 2.
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "h4 << 103 for h4 << 104",
            edit(ir, TOP, "%_4.i.4.i = shl i128 %40, 103"),
        ),
        (
            "h128 without limb 4",
            edit(ir, "%41 = or i128 %38, %_4.i.4.i", "%41 = or i128 %38, %38"),
        ),
        (
            "limb 3 extended for limb 4",
            edit(
                ir,
                "%40 = zext i64 %_6.i.4.i to i128",
                "%40 = zext i64 %_6.i.3.i to i128",
            ),
        ),
        (
            "h128 | s for h128 + s",
            edit(ir, SUM, "%42 = or i128 %41, %_10.sroa.4.sroa.0.0.copyload"),
        ),
        (
            "the pad byte 2",
            edit(ir, "store i8 1, ptr %44", "store i8 2, ptr %44"),
        ),
    ]
}

/// `mac` with its byte loop leaving when the count differs from its limit
/// (`icmp ne` for `icmp eq`): no slice-length counter, so the lifter
/// states no bound for the loop and refuses it by name. (The checker
/// reads every loop; a bound is the lifter's claim, its lemma decides.)
pub fn unbounded(ir: &str) -> String {
    edit(
        ir,
        "%exitcond.not = icmp eq i32 %58, %umax",
        "%exitcond.not = icmp ne i32 %58, %umax",
    )
}
