//! Production `recant_workloads::q16::{add,sub,narrow,mul}` and
//! `recant_workloads::cordic::hypot` (#1193) on RV32IM LLVM IR from the whole
//! `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`, `debuginfo=0`)
//! and standalone `q16.rs` + `cordic.rs` (`debuginfo=2`), sound near misses,
//! and semantic IR mutants. All IR lookups are structural (zero hardcoded
//! compiler-chosen SSA names, including the `sret` slot name derived from the
//! `define` signature) so every test behaves identically under
//! `CARGO_INCREMENTAL=0` and `1`.

use crate::key_gen_ir;

pub fn q16_add(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "add")
}

pub fn q16_sub(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "sub")
}

pub fn q16_narrow(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "narrow")
}

pub fn q16_mul(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "mul")
}

pub fn cordic_hypot(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "cordic", "hypot")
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

/// Derive the `sret` parameter name (`%...`) structurally from `define`.
fn sret_param(body: &str) -> String {
    let def = unique_line(body, "define line", |l| l.starts_with("define "));
    let after = def.split_once('(').expect("params").1;
    let mut depth = 0usize;
    let end = after
        .char_indices()
        .find_map(|(i, c)| match c {
            '(' => {
                depth += 1;
                None
            }
            ')' if depth == 0 => Some(i),
            ')' => {
                depth -= 1;
                None
            }
            ',' if depth == 0 => Some(i),
            _ => None,
        })
        .expect("first param");
    let slot = after[..end].split_whitespace().last().expect("slot token");
    assert!(slot.starts_with('%'), "expected local sret slot: `{slot}`");
    slot.to_string()
}

/// A one-line edit of the real IR, the function both readers read, and the
/// text both refusals must name.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
}

/// Sound near misses covering every new production added for `q16::{add,sub,
/// narrow,mul}` and `cordic::hypot`, each refused by name in BOTH readers.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let add_sym = q16_add(ir);
    let narrow_sym = q16_narrow(ir);
    let mul_sym = q16_mul(ir);
    let add_body = key_gen_ir::body(ir, &add_sym);
    let narrow_body = key_gen_ir::body(ir, &narrow_sym);
    let mul_body = key_gen_ir::body(ir, &mul_sym);

    let add_def = unique_line(add_body, "add define", |l| l.starts_with("define "));
    let add_slot = sret_param(add_body);
    let sadd_line = unique_line(add_body, "sadd.with.overflow", |l| {
        l.contains("@llvm.sadd.with.overflow.i32(")
    });
    let ext_flag = unique_line(add_body, "extractvalue 1", |l| {
        l.contains("extractvalue { i32, i1 }") && l.trim_end().ends_with(", 1")
    });
    let ext_val = unique_line(add_body, "extractvalue 0", |l| {
        l.contains("extractvalue { i32, i1 }") && l.trim_end().ends_with(", 0")
    });
    let gep_ok = unique_line(add_body, "sret Ok GEP +4", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {add_slot}, i32 4"
        ))
    });
    let ok_ptr = gep_ok.trim_start().split_once(" = ").expect("ok ptr").0;
    let ok_store = unique_line(add_body, "sret Ok store", |l| {
        l.trim_start().starts_with("store i32 ") && l.contains(&format!(", ptr {ok_ptr},"))
    });
    let gep_err = unique_line(add_body, "sret Err GEP +1", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {add_slot}, i32 1"
        ))
    });
    let err_ptr = gep_err.trim_start().split_once(" = ").expect("err ptr").0;
    let err_store = unique_line(add_body, "sret Err store", |l| {
        l.trim_start().starts_with("store i8 ") && l.contains(&format!(", ptr {err_ptr},"))
    });
    let add_phi = unique_line(add_body, "sret tag phi", |l| l.contains(" = phi i8 "));
    let tag_store = unique_line(add_body, "sret tag store", |l| {
        l.trim_start().starts_with("store i8 ") && l.contains(&format!(", ptr {add_slot},"))
    });
    let add_arg0 = add_def
        .split_once("i32 noundef ")
        .and_then(|(_, r)| r.split([',', ')']).next())
        .expect("first i32 param")
        .trim();

    let icmp_line = unique_line(narrow_body, "narrow icmp ult i128", |l| {
        l.contains(" = icmp ult i128 ")
    });
    let icmp_lhs = icmp_line
        .split_once(" = icmp ult i128 ")
        .and_then(|(_, r)| r.split_once(','))
        .expect("icmp lhs")
        .0
        .trim();
    let icmp_rhs = icmp_line.rsplit_once(", ").expect("icmp rhs").1.trim();
    let trunc_line = unique_line(narrow_body, "narrow trunc i128 to i32", |l| {
        l.contains(" = trunc nsw i128 ") && l.contains(" to i32")
    });
    let narrow_add = unique_line(narrow_body, "narrow add i128", |l| {
        l.contains(" = add i128 ") && l.contains("-2147483648")
    });
    let narrow_val = trunc_line
        .split_once(" = trunc nsw i128 ")
        .and_then(|(_, r)| r.split_once(" to i32"))
        .expect("narrow val")
        .0
        .trim();

    let ashr_line = unique_line(mul_body, "mul ashr i128", |l| l.contains(" = ashr i128 "));
    let sext_line = mul_body
        .lines()
        .find(|l| l.contains(" = sext i32 ") && l.contains(" to i128"))
        .expect("mul sext i32 to i128");

    let nm = |what, read: &String, edited: String, names: &str| NearMiss {
        what,
        ir: edited,
        read: read.clone(),
        names: names.to_string(),
    };

    vec![
        nm(
            "unsupported overflow intrinsic (uadd.with.overflow)",
            &add_sym,
            edit_fn(
                ir,
                &add_sym,
                sadd_line,
                ("sadd.with.overflow", "uadd.with.overflow"),
            ),
            "intrinsic `llvm.uadd.with.overflow`",
        ),
        nm(
            "unsupported overflow intrinsic width (i64)",
            &add_sym,
            edit_fn(ir, &add_sym, sadd_line, (".i32(", ".i64(")),
            "intrinsic `llvm.sadd.with.overflow`",
        ),
        nm(
            "extractvalue out-of-bounds index 2",
            &add_sym,
            edit_fn(ir, &add_sym, ext_flag, (", 1", ", 2")),
            "`extractvalue { i32, i1 }`",
        ),
        nm(
            "extractvalue unsupported aggregate type { i32, i32 }",
            &add_sym,
            edit_fn(ir, &add_sym, ext_val, ("{ i32, i1 }", "{ i32, i32 }")),
            "`extractvalue { i32, i32 }`",
        ),
        nm(
            "initializes((0, 9)) past 8-byte sret",
            &add_sym,
            edit_fn(
                ir,
                &add_sym,
                add_def,
                ("initializes((0, 1))", "initializes((0, 9))"),
            ),
            "invalid `initializes((0, 9))` for 8 bytes",
        ),
        nm(
            "inverted initializes((1, 0)) range",
            &add_sym,
            edit_fn(
                ir,
                &add_sym,
                add_def,
                ("initializes((0, 1))", "initializes((1, 0))"),
            ),
            "invalid `initializes((1, 0))` for 8 bytes",
        ),
        nm(
            "oversized sret([12 x i8]) with only 8 bytes written",
            &add_sym,
            key_gen_ir::edit(ir, &add_sym, add_def, |l| {
                l.replacen("sret([8 x i8])", "sret([12 x i8])", 1).replacen(
                    "dereferenceable(8)",
                    "dereferenceable(12)",
                    1,
                )
            }),
            "12 bytes",
        ),
        nm(
            "misaligned i32 store at offset 2 of sret([8 x i8])",
            &add_sym,
            edit_fn(ir, &add_sym, gep_ok, (", i32 4", ", i32 2")),
            "no `i8` on both arms",
        ),
        nm(
            "out-of-bounds i32 store at offset 6 of sret([8 x i8])",
            &add_sym,
            edit_fn(ir, &add_sym, gep_ok, (", i32 4", ", i32 6")),
            &format!("an access of 4 bytes at offset 6 of `{add_slot}`, past its 8 bytes"),
        ),
        nm(
            "missing discriminant store at offset 0",
            &add_sym,
            edit_fn(ir, &add_sym, tag_store, (tag_store, "")),
            "lacks a distinct branch tag",
        ),
        nm(
            "missing Ok payload store leaves 2 of 8 bytes written",
            &add_sym,
            edit_fn(ir, &add_sym, ok_store, (ok_store, "")),
            "arm with no exclusive payload",
        ),
        nm(
            "overlapping Err i8 store at +5 conflicts with Ok i32 store at +4",
            &add_sym,
            edit_fn(ir, &add_sym, gep_err, (", i32 1", ", i32 5")),
            "arm with no exclusive payload",
        ),
        nm(
            "tag_all_ok: both tag-phi arms set to 0",
            &add_sym,
            edit_fn(ir, &add_sym, add_phi, ("[ 1, ", "[ 0, ")),
            "lacks a distinct branch tag",
        ),
        nm(
            "tag_signed_alias: tag-phi arms -1 and 255",
            &add_sym,
            key_gen_ir::edit(ir, &add_sym, add_phi, |l| {
                l.replacen("[ 1, ", "[ -1, ", 1)
                    .replacen("[ 0, ", "[ 255, ", 1)
            }),
            "`phi i8`",
        ),
        nm(
            "tag_overwritten: constant tag store overwrites discriminant after join",
            &add_sym,
            edit_fn(
                ir,
                &add_sym,
                tag_store,
                (
                    tag_store,
                    &format!("{tag_store}\n  store i8 0, ptr {add_slot}, align 4"),
                ),
            ),
            "lacks a distinct branch tag",
        ),
        nm(
            "tag_non_const: runtime trunc i32 to i8 in one arm of tag-phi",
            &add_sym,
            {
                let with_trunc = edit_fn(
                    ir,
                    &add_sym,
                    ext_flag,
                    (
                        ext_flag,
                        &format!("{ext_flag}\n  %tag.dyn = trunc i32 {add_arg0} to i8"),
                    ),
                );
                edit_fn(&with_trunc, &add_sym, add_phi, ("[ 1, ", "[ %tag.dyn, "))
            },
            "lacks a distinct branch tag",
        ),
        nm(
            "missing_err: Err arm writes no payload byte at +1",
            &add_sym,
            edit_fn(ir, &add_sym, err_store, (err_store, "")),
            "arm with no exclusive payload",
        ),
        nm(
            "init_gap: initializes((0, 2)) on tagged sret slot",
            &add_sym,
            edit_fn(
                ir,
                &add_sym,
                add_def,
                ("initializes((0, 1))", "initializes((0, 2))"),
            ),
            "stored on one arm of a branch only",
        ),
        nm(
            "straight_line_missing_err: single-block initializes((0, 1)) gap at 1..4",
            &add_sym,
            key_gen_ir::slice(
                &ir.replacen(
                    add_body,
                    &format!(
                        "{add_def}\nstart:\n  store i8 0, ptr {add_slot}, align 4\n  %p4 = getelementptr inbounds nuw i8, ptr {add_slot}, i32 4\n  store i32 {add_arg0}, ptr %p4, align 4\n  ret void\n}}"
                    ),
                    1,
                ),
                &[&add_sym],
            ),
            "partly stored",
        ),
        nm(
            "err_wrong_offset_2: Err payload at +2 leaves byte 1 unwritten",
            &add_sym,
            edit_fn(ir, &add_sym, gep_err, (", i32 1", ", i32 2")),
            "partly stored",
        ),
        nm(
            "icmp sgt i128 (unsupported predicate)",
            &narrow_sym,
            edit_fn(
                ir,
                &narrow_sym,
                icmp_line,
                ("icmp ult i128", "icmp sgt i128"),
            ),
            "`icmp i128`",
        ),
        nm(
            "icmp ult i128 of two locals",
            &narrow_sym,
            edit_fn(
                ir,
                &narrow_sym,
                icmp_line,
                (&format!(", {icmp_rhs}"), &format!(", {icmp_lhs}")),
            ),
            "`icmp i128`",
        ),
        nm(
            "ashr i128 by 128 (poison)",
            &mul_sym,
            edit_fn(ir, &mul_sym, ashr_line, (", 16", ", 128")),
            "`ashr i128`",
        ),
        nm(
            "trunc i128 to i16 (unsupported width)",
            &narrow_sym,
            edit_fn(ir, &narrow_sym, trunc_line, ("to i32", "to i16")),
            "`trunc i128`",
        ),
        nm(
            "sext i16 to i128 (unsupported width)",
            &mul_sym,
            edit_fn(ir, &mul_sym, sext_line, ("sext i32 ", "sext i16 ")),
            "`sext i16`",
        ),
        nm(
            "two-local udiv i128 (#1211: a two-local product lifts)",
            &narrow_sym,
            edit_fn(
                ir,
                &narrow_sym,
                narrow_add,
                (
                    &format!("add i128 {narrow_val}, -2147483648"),
                    &format!("udiv i128 {narrow_val}, {narrow_val}"),
                ),
            ),
            "`udiv i128`",
        ),
    ]
}

/// Real semantic IR mutants across all five functions that lift cleanly,
/// preserve byte-for-byte reader parity, and disagree with native execution.
pub struct Mutant {
    pub what: &'static str,
    pub fn_name: &'static str,
    pub sym: String,
    pub ir: String,
}

pub fn mutants(ir: &str) -> Vec<Mutant> {
    let add_sym = q16_add(ir);
    let sub_sym = q16_sub(ir);
    let narrow_sym = q16_narrow(ir);
    let mul_sym = q16_mul(ir);
    let hypot_sym = cordic_hypot(ir);

    let add_body = key_gen_ir::body(ir, &add_sym);
    let sub_body = key_gen_ir::body(ir, &sub_sym);
    let narrow_body = key_gen_ir::body(ir, &narrow_sym);
    let mul_body = key_gen_ir::body(ir, &mul_sym);
    let hypot_body = key_gen_ir::body(ir, &hypot_sym);

    let sadd_line = unique_line(add_body, "sadd call", |l| {
        l.contains("@llvm.sadd.with.overflow.i32(")
    });
    let add_phi = unique_line(add_body, "add tag phi", |l| l.contains(" = phi i8 "));
    let ssub_line = unique_line(sub_body, "ssub call", |l| {
        l.contains("@llvm.ssub.with.overflow.i32(")
    });
    let narrow_add = unique_line(narrow_body, "narrow bias add", |l| {
        l.contains(" = add i128 ") && l.contains("-2147483648")
    });
    let mul_ashr = unique_line(mul_body, "mul ashr 16", |l| {
        l.contains(" = ashr i128 ") && l.trim_end().ends_with(", 16")
    });
    let mul_lshr = unique_line(mul_body, "mul lshr 15", |l| {
        l.contains(" = lshr i128 ") && l.trim_end().ends_with(", 15")
    });
    let hypot_cmp = unique_line(hypot_body, "hypot icmp ult", |l| {
        l.contains(" = icmp ult i128 ") && l.contains("-4294967296")
    });

    vec![
        Mutant {
            what: "q16::add uses ssub.with.overflow instead of sadd",
            fn_name: "q16::add",
            sym: add_sym.clone(),
            ir: edit_fn(
                ir,
                &add_sym,
                sadd_line,
                ("sadd.with.overflow", "ssub.with.overflow"),
            ),
        },
        Mutant {
            what: "q16::add swaps Ok/Err discriminant tags",
            fn_name: "q16::add",
            sym: add_sym.clone(),
            ir: key_gen_ir::edit(ir, &add_sym, add_phi, |l| {
                l.replacen("[ 1, ", "[ 9, ", 1)
                    .replacen("[ 0, ", "[ 1, ", 1)
                    .replacen("[ 9, ", "[ 0, ", 1)
            }),
        },
        Mutant {
            what: "q16::sub uses sadd.with.overflow instead of ssub",
            fn_name: "q16::sub",
            sym: sub_sym.clone(),
            ir: edit_fn(
                ir,
                &sub_sym,
                ssub_line,
                ("ssub.with.overflow", "sadd.with.overflow"),
            ),
        },
        Mutant {
            what: "q16::narrow shifts range bias (-2147483648 -> -2147483647)",
            fn_name: "q16::narrow",
            sym: narrow_sym.clone(),
            ir: edit_fn(ir, &narrow_sym, narrow_add, ("-2147483648", "-2147483647")),
        },
        Mutant {
            what: "q16::mul alters ashr shift amount (16 -> 15)",
            fn_name: "q16::mul",
            sym: mul_sym.clone(),
            ir: edit_fn(ir, &mul_sym, mul_ashr, (", 16", ", 15")),
        },
        Mutant {
            what: "q16::mul alters round-half-up bit (lshr 15 -> 14)",
            fn_name: "q16::mul",
            sym: mul_sym.clone(),
            ir: edit_fn(ir, &mul_sym, mul_lshr, (", 15", ", 14")),
        },
        Mutant {
            what: "cordic::hypot alters narrow unsigned threshold (-4294967296 -> -1)",
            fn_name: "cordic::hypot",
            sym: hypot_sym.clone(),
            ir: edit_fn(ir, &hypot_sym, hypot_cmp, ("-4294967296", "-1")),
        },
    ]
}
