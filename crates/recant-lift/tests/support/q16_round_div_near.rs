//! Dual-reader near misses for `recant_workloads::q16::round_div` (#1730):
//! 28 sound refusals across all 5 new forms (`sdiv i128`, `@llvm.abs.i128`,
//! `freeze i128`, `select ... undef`, and 3-arm tagged `sret([24 x i8]) align 8`
//! with `i128` payload at `+8`). Shared between `recant-lift` and `recant-smt`.

use crate::key_gen_ir;
use crate::q16_round_div_ir::{def, edit, edit2, round_div, round_div_lines};

/// A sound near miss refused by both readers with expected diagnostic fragments.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub lifter: String,
    pub checker: String,
}

/// Replace a module-level `declare` line in sliced IR.
fn edit_decl(sliced: &str, from: &str, to: &str) -> String {
    assert!(sliced.contains(from), "`{from}` not found in module");
    sliced.replacen(from, to, 1)
}

/// 28 sound near misses of `q16::round_div`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let s = round_div(ir);
    let sliced = key_gen_ir::slice(ir, &[s.as_str()]);
    let body = key_gen_ir::body(&sliced, &s);
    let q = round_div_lines(body);
    let slot = q.slot.clone();
    let (fn_def, fd_def) = q
        .sdiv
        .split_once(" = sdiv i128 ")
        .expect("sdiv")
        .1
        .split_once(", ")
        .expect("sdiv ops");
    let neg_n_def = def(q.neg_n);
    let sel_d2_def = def(q.sel_d2);
    let no_payload = format!("a tagged return slot `{slot}` arm with no exclusive payload");

    let nm = |what, edited: String, names: &str| NearMiss {
        what,
        ir: edited,
        read: s.clone(),
        lifter: names.to_string(),
        checker: names.to_string(),
    };
    let split_nm = |what, edited: String, lifter: &str, checker: &str| NearMiss {
        what,
        ir: edited,
        read: s.clone(),
        lifter: lifter.to_string(),
        checker: checker.to_string(),
    };
    let ed = |line: &str, from: &str, to: &str| edit(&sliced, &s, line, (from, to));

    let abs_decl_line = sliced
        .lines()
        .find(|l| l.starts_with("declare ") && l.contains("@llvm.abs.i128"))
        .expect("declare llvm.abs.i128");
    let abs_attr = abs_decl_line.rsplit_once(" #").expect("abs decl #N").1;

    vec![
        // --- 1. sdiv i128 (6 near misses) ---
        nm(
            "sdiv i128 self-division (%a, %a)",
            ed(q.sdiv, &format!(", {fd_def}"), &format!(", {fn_def}")),
            "`sdiv i128`",
        ),
        nm(
            "sdiv i128 by constant 0",
            ed(q.sdiv, &format!(", {fd_def}"), ", 0"),
            "`sdiv i128`",
        ),
        nm(
            "sdiv i128 by constant 3",
            ed(q.sdiv, &format!(", {fd_def}"), ", 3"),
            "`sdiv i128`",
        ),
        nm(
            "sdiv exact i128",
            ed(q.sdiv, "sdiv i128", "sdiv exact i128"),
            "`sdiv i128`",
        ),
        nm(
            "udiv i128 (unsupported op)",
            ed(q.sdiv, "sdiv i128", "udiv i128"),
            "`udiv i128`",
        ),
        nm(
            "srem i128 (unsupported op)",
            ed(q.sdiv, "sdiv i128", "srem i128"),
            "`srem i128`",
        ),
        // --- 2. @llvm.abs.i128 (6 near misses) ---
        nm(
            "abs i128 with is_int_min_poison = i1 true",
            ed(q.abs_call, ", i1 false)", ", i1 true)"),
            "@llvm.abs.i128",
        ),
        nm(
            "abs i128 with constant operand",
            ed(
                q.abs_call,
                &format!("i128 {sel_d2_def}, i1 false"),
                "i128 7, i1 false",
            ),
            "@llvm.abs.i128",
        ),
        nm(
            "abs i128 without tail keyword",
            ed(q.abs_call, "tail call i128", "call i128"),
            "@llvm.abs.i128",
        ),
        nm(
            "abs i128 with undef operand",
            ed(
                q.abs_call,
                &format!("i128 {sel_d2_def}, i1 false"),
                "i128 undef, i1 false",
            ),
            "@llvm.abs.i128",
        ),
        nm(
            "declare llvm.abs.i128 missing immarg",
            edit_decl(&sliced, "(i128, i1 immarg)", "(i128, i1)"),
            "llvm.abs.i128",
        ),
        nm(
            "declare llvm.abs.i128 missing attribute group",
            edit_decl(
                &sliced,
                &format!("(i128, i1 immarg) #{abs_attr}"),
                "(i128, i1 immarg)",
            ),
            "llvm.abs.i128",
        ),
        // --- 3. freeze i128 (4 near misses) ---
        nm(
            "freeze i128 constant operand",
            ed(
                q.freeze_n,
                &format!(
                    " = freeze i128 {}",
                    q.freeze_n.split_once(" = freeze i128 ").expect("freeze").1
                ),
                " = freeze i128 0",
            ),
            "`freeze i128`",
        ),
        nm(
            "freeze i128 undef operand",
            ed(
                q.freeze_n,
                &format!(
                    " = freeze i128 {}",
                    q.freeze_n.split_once(" = freeze i128 ").expect("freeze").1
                ),
                " = freeze i128 undef",
            ),
            "`freeze i128`",
        ),
        nm(
            "freeze i128 poison operand",
            ed(
                q.freeze_n,
                &format!(
                    " = freeze i128 {}",
                    q.freeze_n.split_once(" = freeze i128 ").expect("freeze").1
                ),
                " = freeze i128 poison",
            ),
            "`freeze i128`",
        ),
        nm(
            "freeze i256 (unsupported width)",
            ed(q.freeze_n, "freeze i128", "freeze i256"),
            "`freeze i256`",
        ),
        // --- 4. select i128 with undef (5 near misses) ---
        nm(
            "select i128 with poison true arm",
            ed(q.sel_n, ", i128 undef,", ", i128 poison,"),
            "`select i128`",
        ),
        nm(
            "select i128 with undef false arm",
            ed(
                q.sel_n,
                &format!(", i128 undef, i128 {neg_n_def}"),
                &format!(", i128 {neg_n_def}, i128 undef"),
            ),
            "`select i128`",
        ),
        nm(
            "select i128 with both arms undef",
            ed(
                q.sel_n,
                &format!(", i128 undef, i128 {neg_n_def}"),
                ", i128 undef, i128 undef",
            ),
            "`select i128`",
        ),
        nm(
            "select i128 with undef true arm and constant false arm",
            ed(
                q.sel_n,
                &format!(", i128 undef, i128 {neg_n_def}"),
                ", i128 undef, i128 0",
            ),
            "`select i128`",
        ),
        nm(
            "icmp eq i128 with undef operand",
            ed(q.eq0, ", 0", ", undef"),
            "`icmp i128`",
        ),
        // --- 5. 3-arm tagged sret([24 x i8]) align 8 with i128 payload at +8 (7 near misses) ---
        nm(
            "Ok i128 payload misaligned at byte +4",
            ed(q.ok_gep, ", i32 8", ", i32 4"),
            &format!("a misaligned payload at byte 4 of `{slot}`"),
        ),
        nm(
            "sret([20 x i8]): 16-byte Ok payload at +8 extends past 20 bytes",
            key_gen_ir::edit(&sliced, &s, q.head, |l| {
                l.replacen("sret([24 x i8])", "sret([20 x i8])", 1)
                    .replacen("dereferenceable(24)", "dereferenceable(20)", 1)
            }),
            &format!("an access of 16 bytes at offset 8 of `{slot}`, past its 20 bytes"),
        ),
        split_nm(
            "Ok store i128 align 4 at +8 (no 8-byte alignment pad granted)",
            ed(q.ok_store, ", align 8", ", align 4"),
            "type `i128`",
            "type `i128`",
        ),
        split_nm(
            "sret([24 x i8]) align 4 (slot lacks align 8 for +8 pad)",
            ed(q.head, "sret([24 x i8]) align 8", "sret([24 x i8]) align 4"),
            "type `i128`",
            "type `i128`",
        ),
        nm(
            "missing Err(DivisionByZero) payload (gep and store removed)",
            edit2(
                &sliced,
                &s,
                (q.dbz_gep, (q.dbz_gep, "")),
                (q.dbz_store, (q.dbz_store, "")),
            ),
            &no_payload,
        ),
        nm(
            "all-zero tag phi (no distinct branch tag)",
            key_gen_ir::edit(&sliced, &s, q.tag_phi, |l| l.replace("[ 1, ", "[ 0, ")),
            "a tagged return slot that lacks a distinct branch tag",
        ),
        nm(
            "two Err arms write different offsets (+1 and +2)",
            ed(q.ovf_gep, ", i32 1", ", i32 2"),
            &no_payload,
        ),
    ]
}
