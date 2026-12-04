//! Real RV32IM LLVM IR of `poly1305::clamp_r` (#964: the four-word `i128`
//! lane), its one-line near misses, and its mask. Shared
//! between `recant-lift/tests/lift/wide128.rs` and
//! `recant-smt/tests/certs/wide128.rs`.

use super::beachhead_12_ir::{compile_workloads, find_symbol};

/// The IR of the workloads crate at debuginfo 0 (`compile_workloads`),
/// once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| compile_workloads(manifest_dir, tmp_dir, 0))
}

/// The symbol of `poly1305::clamp_r` in `ir`.
pub fn symbol(ir: &str) -> String {
    find_symbol(ir, "poly1305", "clamp_r")
}

/// `ir` with the one line of `clamp_r` that holds `needle` changed by `f`.
pub fn edit(ir: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    let sym = symbol(ir);
    let at = ir
        .find(&format!("@{sym}("))
        .and_then(|i| ir[..i].rfind('\n'))
        .map_or(0, |i| i + 1);
    let end = at + ir[at..].find("\n}\n").expect("the function's end");
    let lines: Vec<&str> = ir[at..end].lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(lines.len(), 1, "one line of `clamp_r` holds `{needle}`");
    let body = ir[at..end].replacen(lines[0], &f(lines[0]), 1);
    format!("{}{body}{}", &ir[..at], &ir[end..])
}

/// A one-line edit of `clamp_r`'s real IR and the construct both readers'
/// refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The construct both refusals name.
    pub names: &'static str,
}

/// The near misses of `clamp_r`: an `i128` line the form does not take in
/// place of one it does, each refused by name by both readers' gates.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let and = "= and i128 %.sroa.0.0.copyload, ";
    let with = |what, names, op: &'static str| NearMiss {
        what,
        names,
        ir: edit(ir, and, |l| {
            let (head, _) = l.split_once(" = ").expect("a definition");
            format!("{head} = {op}")
        }),
    };
    vec![
        with(
            "a variable shift",
            "`lshr i128`",
            "lshr i128 %.sroa.0.0.copyload, %.sroa.0.0.copyload",
        ),
        with(
            "a left shift by a value",
            "`shl i128`",
            "shl i128 %.sroa.0.0.copyload, %.sroa.0.0.copyload",
        ),
        with(
            "a quotient of two values (#1211: a product of two values lifts)",
            "`udiv i128`",
            "udiv i128 %.sroa.0.0.copyload, %.sroa.0.0.copyload",
        ),
        with(
            "a product with constant lhs",
            "`mul i128`",
            "mul i128 5, %.sroa.0.0.copyload",
        ),
        with(
            "a difference",
            "`sub i128`",
            "sub i128 %.sroa.0.0.copyload, 1",
        ),
        with(
            "an `or` with a constant",
            "`or i128`",
            "or i128 %.sroa.0.0.copyload, 7",
        ),
        with(
            "an `and` of two values",
            "`and i128`",
            "and i128 %.sroa.0.0.copyload, %.sroa.0.0.copyload",
        ),
    ]
}

/// The clamp's mask.
pub const MASK: u128 = 0x0fff_fffc_0fff_fffc_0fff_fffc_0fff_ffff;
