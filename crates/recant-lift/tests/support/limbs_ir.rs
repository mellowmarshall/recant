//! `poly1305::limbs` (#1011, slice S3 of #962) in the RV32IM IR of the
//! whole `recant-workloads` library (`key_gen_ir::ir`): its symbol, its
//! one-line near misses and its IR mutants. Shared between
//! `recant-lift/tests/lift/limbs.rs` (the inputs, against the native
//! function) and `recant-smt/tests/certs/limbs.rs`.

use super::key_gen_ir;

/// The IR of the whole library, once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    key_gen_ir::ir(manifest_dir, tmp_dir)
}

/// `poly1305::limbs`' symbol in `ir`.
pub fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "poly1305", "limbs")
}

/// `ir` with the one line of `limbs` that holds `needle` changed to `to`.
pub fn edit(ir: &str, needle: &str, to: &str) -> String {
    key_gen_ir::edit(ir, &symbol(ir), needle, |l| l.replacen(needle, to, 1))
}

/// The shift of limb 4, `v >> 104`.
const TOP: &str = "lshr i128 %0, 104";

/// A one-line edit of `limbs`' real IR and the construct both readers'
/// refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The construct both refusals name.
    pub names: &'static str,
}

/// The near misses of `limbs`: an `i128` line the form does not take in
/// place of one it does, each refused by name by both readers' gates.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, to, names| NearMiss {
        what,
        ir: edit(ir, TOP, to),
        names,
    };
    let sym = symbol(ir);
    let void = format!("define dso_local void @{sym}(");
    vec![
        nm(
            "a shift by a value",
            "lshr i128 %0, %0",
            "a line of no allowed shape: `%_15 = lshr i128 %0, %0` (`lshr i128`)",
        ),
        nm(
            "an arithmetic shift by a value",
            "ashr i128 %0, %0",
            "a line of no allowed shape: `%_15 = ashr i128 %0, %0` (`ashr i128`)",
        ),
        nm(
            "a quotient of two values (#1211: a product of two values lifts)",
            "udiv i128 %0, %0",
            "a line of no allowed shape: `%_15 = udiv i128 %0, %0` (`udiv i128`)",
        ),
        nm(
            "a product with constant lhs",
            "mul i128 104, %0",
            "a line of no allowed shape: `%_15 = mul i128 104, %0` (`mul i128`)",
        ),
        nm(
            "a shift by 128 (poison)",
            "lshr i128 %0, 128",
            "a line of no allowed shape: `%_15 = lshr i128 %0, 128` (`lshr i128`)",
        ),
        NearMiss {
            what: "an `i128` return",
            ir: key_gen_ir::edit(ir, &sym, &void, |l| {
                l.replacen(&void, &format!("define dso_local i128 @{sym}("), 1)
            }),
            names: "(a `i128` result)",
        },
    ]
}

/// IR mutants of `limbs` that both readers take, and the inputs tell
/// apart from the real function: limb 4's shift by 103, limb 0's mask one
/// short, `top` shifted to bit 25.
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    vec![
        ("v >> 103 for v >> 104", edit(ir, TOP, "lshr i128 %0, 103")),
        (
            "limb 0's mask 67108862",
            edit(
                ir,
                "%_0.i = and i64 %_3.i, 67108863",
                "%_0.i = and i64 %_3.i, 67108862",
            ),
        ),
        (
            "top << 25 for top << 24",
            edit(ir, "shl i64 %top, 24", "shl i64 %top, 25"),
        ),
    ]
}
