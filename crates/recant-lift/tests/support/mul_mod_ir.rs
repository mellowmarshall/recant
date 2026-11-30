//! `poly1305::mul_mod` (#998, slice S1 of #962) in the RV32IM IR of the
//! whole `recant-workloads` library (`key_gen_ir::ir`): its symbol, its
//! one-line near misses and its IR mutants. Shared between
//! `recant-lift/tests/lift/mul_mod.rs` (which holds the inputs, against
//! the native function) and `recant-smt/tests/certs/mul_mod.rs`.

use super::key_gen_ir;

/// The IR of the whole library, once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    key_gen_ir::ir(manifest_dir, tmp_dir)
}

/// `poly1305::mul_mod`'s symbol in `ir`.
pub fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "poly1305", "mul_mod")
}

/// `ir` with the one line of `mul_mod` that holds `needle` changed to `to`.
pub fn edit(ir: &str, needle: &str, to: &str) -> String {
    key_gen_ir::edit(ir, &symbol(ir), needle, |l| l.replacen(needle, to, 1))
}

/// A one-line edit of `mul_mod`'s real IR and the construct both
/// readers' refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The construct both refusals name.
    pub names: &'static str,
}

/// The near misses of `mul_mod`: each a line of rustc's IR changed so
/// that the fold or the local array's words no longer hold.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, (needle, to), names| NearMiss {
        what,
        ir: edit(ir, needle, to),
        names,
    };
    let exit = "%_0.i.i.i = icmp samesign ult i32 %spec.select23, 5";
    let fill = "%t, i8 0, i32 40, i1 false";
    let arm = "%_21.1 = icmp samesign ult i32 %iter.sroa.0.022, 4";
    let past = "%15 = getelementptr [8 x i8], ptr %t, i32 %_22.2";
    vec![
        nm(
            "70 trips, past the fold's 64",
            (exit, "%_0.i.i.i = icmp samesign ult i32 %spec.select23, 70"),
            "a constant trip count above 64",
        ),
        nm(
            "a fill of 32 of `%t`'s 40 bytes (`t[4]` unset)",
            (fill, "%t, i8 0, i32 32, i1 false"),
            "a load of 64 bits at byte 32 before a 64-bit store or a fill sets it",
        ),
        nm(
            "an arm past `%t` (`i + 1 < 5` as `i < 5`)",
            (arm, "%_21.1 = icmp samesign ult i32 %iter.sroa.0.022, 5"),
            "a load of 64 bits at byte 40 of 40",
        ),
        nm(
            "`inbounds` on the pointer that leaves `%t`",
            (
                past,
                "%15 = getelementptr inbounds nuw [8 x i8], ptr %t, i32 %_22.2",
            ),
            "a pointer `%u4.15` at a run-time or outside offset",
        ),
    ]
}

/// IR mutants of `mul_mod` that both readers take, and the inputs tell
/// apart from the real function: the wrap's 5 as 4, a cross term's limb
/// of `r` wrong, a product added to the wrong limb of `t`.
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "2^130 = 4",
            edit(ir, "%_24.1 = mul i64 %p.1, 5", "%_24.1 = mul i64 %p.1, 4"),
        ),
        (
            "r[2] for r[3]",
            edit(
                ir,
                "%p.3 = mul i64 %_19.3, %_17",
                "%p.3 = mul i64 %_19.2, %_17",
            ),
        ),
        (
            "h[i] r[1] added to t[i + 2] (for h[i] r[2])",
            edit(ir, "%21 = add i64 %20, %p.2", "%21 = add i64 %20, %p.1"),
        ),
    ]
}
