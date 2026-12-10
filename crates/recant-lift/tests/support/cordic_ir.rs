//! Production `recant_workloads::cordic::vector` and `cordic::atan2` (#1184)
//! on RV32IM LLVM IR from the whole `recant-workloads` library
//! (`key_gen_ir::ir`, `opt-level=1`, `debuginfo=0`) and standalone `cordic.rs`
//! (`debuginfo=2`), its sound near misses, and its semantic IR mutants. All IR
//! lookups are structural (zero hardcoded compiler-chosen SSA temporary names)
//! so every test behaves identically under `CARGO_INCREMENTAL=0` and `1`.
//! Shared between `recant-lift/tests/lift/cordic.rs` and
//! `recant-smt/tests/certs/cordic.rs`.

use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

/// Standalone `crates/recant-workloads/src/cordic.rs` (with `q16.rs`) compiled
/// for RV32IM at `opt-level=1` with `debuginfo=2`, once per test binary.
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::ir::cached_build(
            "cordic-standalone-d2",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes()],
            || {
                let dir = Path::new(tmp_dir).join(format!("cordic-dbg2-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let q16 = Path::new(manifest_dir)
                    .join("../recant-workloads/src/q16.rs")
                    .canonicalize()
                    .expect("q16.rs");
                let cordic = Path::new(manifest_dir)
                    .join("../recant-workloads/src/cordic.rs")
                    .canonicalize()
                    .expect("cordic.rs");
                let lib = dir.join("lib.rs");
                let root = format!(
                    "#![no_std]\n#[path = {q16:?}]\npub mod q16;\n#[path = {cordic:?}]\npub mod cordic;\n"
                );
                std::fs::write(&lib, root).expect("write lib.rs");
                let out = dir.join("cordic_dbg2.ll");
                let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
                let status = Command::new(rustc)
                    .current_dir(Path::new(manifest_dir).join("../.."))
                    .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
                    .args([
                        "--emit=llvm-ir",
                        "--target",
                        recant_lift::llvm::RUSTC_TARGET,
                    ])
                    .args(recant_lift::llvm::RUSTC_FLAGS)
                    .args(["-C", "debuginfo=2", "-o"])
                    .arg(&out)
                    .arg(&lib)
                    .status()
                    .expect("rustc runs");
                assert!(status.success(), "rustc --emit=llvm-ir (dbg2) failed");
                let text = std::fs::read_to_string(&out).expect("read dbg2 IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

/// `cordic::vector`'s symbol in `ir`.
pub fn vector(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "cordic", "vector")
}

/// `cordic::atan2`'s symbol in `ir`.
pub fn atan2(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "cordic", "atan2")
}

fn unique_line<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let lines: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(
        lines.len(),
        1,
        "expected one `{what}` line, found {}",
        lines.len()
    );
    lines[0]
}

fn edit_fn(ir: &str, sym: &str, needle: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn atan_table_symbol(body: &str) -> String {
    let gep = unique_line(body, "ATAN_TABLE GEP", |l| {
        l.contains("getelementptr i8, ptr @")
    });
    gep.split_once("ptr @")
        .and_then(|(_, r)| r.split_once(','))
        .expect("ATAN_TABLE symbol")
        .0
        .trim()
        .to_string()
}

/// A one-line edit of the real IR, the function both readers read, and the
/// words both refusals name.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
}

/// Sound near misses covering every new production added for `cordic::vector`
/// and `cordic::atan2`, each refused by name in BOTH readers
/// (`recant_lift::lift` and `recant_smt::llvm_ir::read`).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let vec_sym = vector(ir);
    let atan_sym = atan2(ir);
    let body = key_gen_ir::body(ir, &vec_sym);
    let atan_body = key_gen_ir::body(ir, &atan_sym);
    let table_sym = atan_table_symbol(body);

    let mul_line = unique_line(body, "INV_GAIN i128 mul", |l| {
        l.contains(" = mul nsw i128 ") && l.contains("667681663044")
    });
    let mul_arg = mul_line
        .split_once(" = mul nsw i128 ")
        .and_then(|(_, r)| r.split_once(','))
        .expect("mul i128 lhs")
        .0
        .trim();

    let sext_line = unique_line(body, "sext i64 to i128", |l| {
        l.contains(" = sext i64 ") && l.contains(" to i128")
    });
    let add_line = unique_line(body, "round_shift add i128", |l| {
        l.contains(" = add nuw nsw i128 ")
    });
    let add_rhs = add_line.rsplit_once(", ").expect("add i128 rhs").1.trim();
    let freeze_line = unique_line(body, "freeze i64", |l| l.contains(" = freeze i64 "));
    let freeze_arg = freeze_line
        .split_once(" = freeze i64 ")
        .expect("freeze i64 operand")
        .1
        .trim();
    let loop_cmp = unique_line(body, "ATAN_TABLE loop bound 160", |l| {
        l.contains(" = icmp ne i32 ") && l.trim_end().ends_with(", 160")
    });
    let angle_gep = unique_line(body, "sret angle GEP +8", |l| {
        l.contains("getelementptr inbounds nuw i8, ptr %_0, i32 8")
    });
    let angle_ptr = angle_gep
        .trim_start()
        .split_once(" = ")
        .expect("angle ptr")
        .0;
    let angle_store = unique_line(body, "sret angle store", |l| {
        l.trim_start().starts_with("store i32 ") && l.contains(&format!(", ptr {angle_ptr},"))
    });
    let vec_def = unique_line(body, "vector define", |l| l.starts_with("define "));
    let abs_line = unique_line(body, "llvm.abs.i64", |l| l.contains("@llvm.abs.i64(i64 "));
    let atan_call = unique_line(atan_body, "atan2 call to vector", |l| {
        l.contains(&format!("call void @{vec_sym}("))
    });
    let atan_slot_arg = atan_call
        .split_once("dereferenceable(16) ")
        .and_then(|(_, r)| r.split_once(','))
        .expect("atan2 sret local")
        .0
        .trim();

    let nm_vec = |what, edited: String, names: String| NearMiss {
        what,
        ir: edited,
        read: vec_sym.clone(),
        names,
    };
    vec![
        nm_vec(
            "udiv i128 of two locals (#1211: a product of two locals lifts)",
            edit_fn(
                ir,
                &vec_sym,
                mul_line,
                (
                    &format!("mul nsw i128 {mul_arg}, 667681663044"),
                    &format!("udiv i128 {mul_arg}, {mul_arg}"),
                ),
            ),
            "`udiv i128`".into(),
        ),
        nm_vec(
            "mul i128 with constant lhs",
            edit_fn(
                ir,
                &vec_sym,
                mul_line,
                (
                    &format!("{mul_arg}, 667681663044"),
                    &format!("667681663044, {mul_arg}"),
                ),
            ),
            "`mul i128`".into(),
        ),
        nm_vec(
            "sext i16 to i128 (unsupported width)",
            edit_fn(ir, &vec_sym, sext_line, ("sext i64 ", "sext i16 ")),
            "`sext i16`".into(),
        ),
        nm_vec(
            "add i128 with constant lhs",
            edit_fn(
                ir,
                &vec_sym,
                add_line,
                (
                    add_line
                        .split_once("add nuw nsw i128 ")
                        .expect("add i128 operands")
                        .1
                        .trim(),
                    &format!("1, {add_rhs}"),
                ),
            ),
            "`add i128`".into(),
        ),
        nm_vec(
            "freeze i256 (unsupported width; #1730: freeze i128 lifts)",
            edit_fn(ir, &vec_sym, freeze_line, ("freeze i64 ", "freeze i256 ")),
            "`freeze i256`".into(),
        ),
        nm_vec(
            "freeze i64 poison (non-local operand)",
            edit_fn(
                ir,
                &vec_sym,
                freeze_line,
                (&format!("freeze i64 {freeze_arg}"), "freeze i64 poison"),
            ),
            "`freeze i64`".into(),
        ),
        nm_vec(
            "out-of-bounds ATAN_TABLE loop past 160 bytes",
            edit_fn(ir, &vec_sym, loop_cmp, (", 160", ", 168")),
            format!("an access of 8 bytes at offset 160 of `@{table_sym}`, past its 160 bytes"),
        ),
        nm_vec(
            "missing angle store leaves 8 of 16 sret bytes written",
            edit_fn(ir, &vec_sym, angle_store, (angle_store, "")),
            "type `i64`".into(),
        ),
        nm_vec(
            "oversized sret([24 x i8]) with only 12 bytes written",
            edit_fn(
                ir,
                &vec_sym,
                vec_def,
                ("sret([16 x i8])", "sret([24 x i8])"),
            ),
            "type `i64`".into(),
        ),
        nm_vec(
            "malformed llvm.abs.i64 flag (i1 2)",
            edit_fn(ir, &vec_sym, abs_line, ("i1 true)", "i1 2)")),
            "intrinsic `llvm.abs`".into(),
        ),
        NearMiss {
            what: "atan2 call passes ptr null for sret slot",
            ir: edit_fn(
                ir,
                &atan_sym,
                atan_call,
                (
                    &format!(
                        "ptr noalias nofree noundef sret([16 x i8]) align 8 {} dereferenceable(16) {atan_slot_arg}",
                        if atan_call.contains("captures(none)") {
                            "captures(none)"
                        } else {
                            "captures(address)"
                        }
                    ),
                    "ptr null",
                ),
            ),
            read: atan_sym,
            names: "a call argument `ptr null`".into(),
        },
    ]
}

/// Real semantic IR mutants of `cordic::vector` (which also affect `atan2`
/// through inlining except for the magnitude-only mutants) that lift cleanly,
/// preserve byte-for-byte reader parity, and disagree with native execution.
pub fn mutants(ir: &str) -> Vec<(&'static str, String, bool)> {
    let vec_sym = vector(ir);
    let body = key_gen_ir::body(ir, &vec_sym);
    let table_sym = atan_table_symbol(body);
    let table_line = unique_line(ir, "ATAN_TABLE global definition", |l| {
        l.starts_with(&format!("@{table_sym} = "))
    });
    let bad_table = ir.replacen(
        table_line,
        &table_line.replacen(r#"c"\A2\DA\0F\C9"#, r#"c"\A2\DA\1F\C9"#, 1),
        1,
    );
    assert_ne!(bad_table, ir, "mutated ATAN_TABLE[0] byte");
    let atan_sym = atan2(ir);
    let edit_vec = |line: &str, (from, to): (&str, &str)| {
        key_gen_ir::edit_for(ir, &atan_sym, &vec_sym, line, |l| {
            assert!(l.contains(from), "`{from}` in `{l}`");
            l.replacen(from, to, 1)
        })
    };

    let inv_gain_line = unique_line(body, "INV_GAIN mul i128", |l| {
        l.contains(" = mul nsw i128 ") && l.contains("667681663044")
    });
    let half_pi_line = unique_line(body, "HALF_PI select i64", |l| {
        l.contains("6746518852") && l.contains("-6746518852")
    });
    let mag_shift_line = unique_line(body, "magnitude round_shift lshr 56", |l| {
        l.contains(" = lshr i128 ") && l.trim_end().ends_with(", 56")
    });
    let wrap_add_line = unique_line(body, "wrap_angle +PI add", |l| {
        l.contains(" = add nsw i64 ") && l.trim_end().ends_with(", 205887")
    });

    // `(description, mutated_ir, affects_atan2)`
    vec![
        (
            "corrupted ATAN_TABLE[0] constant",
            key_gen_ir::slice(&bad_table, &[&atan_sym, &vec_sym]),
            true,
        ),
        (
            "altered INV_GAIN multiplier (667681663044 -> 668000000000)",
            edit_vec(inv_gain_line, ("667681663044", "668000000000")),
            false,
        ),
        (
            "altered HALF_PI pre-rotation constant",
            edit_vec(half_pi_line, ("6746518852,", "6746584388,")),
            true,
        ),
        (
            "altered magnitude round_shift amount (56 -> 55)",
            edit_vec(mag_shift_line, (", 56", ", 55")),
            false,
        ),
        (
            "altered wrap_angle PI bias (205887 -> 300000)",
            edit_vec(wrap_add_line, (", 205887", ", 300000")),
            true,
        ),
    ]
}
