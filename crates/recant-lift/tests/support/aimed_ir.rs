//! Near misses and agreements for the #577 gate additions: non-empty
//! `range(iK lo, hi)` on results, parameters, and intrinsics; defined
//! panic-argument globals; defined debug-record metadata nodes; and the
//! `DW_` DWARF word allowlist. Shared by `recant-lift`'s `tests/grammar.rs`,
//! `tests/llvm_as.rs`, and `recant-smt`'s `tests/certs/grammar.rs`.
#![allow(dead_code)]

use super::edit::edited;
use super::grammar_ir::{NearMiss, POT, QR};

/// `ops_minmax`: has `define noundef range(i32 0, 16777216) i32` and `@llvm.smin.i8`.
pub const MINMAX: &str = "7kernels10ops_minmax(";

const RESULT_RANGE: &str = "range(i32 0, 16777216)";
const PARAM_A: &str = "(i8 noundef %a,";
const SMIN_RET: &str = "tail call noundef i8 @llvm.smin.i8";

/// Replace the `nth` `@alloc_<hex>` in `POT`'s panic call with `replacement`.
fn missing_panic_global(ir: &str, nth: usize, replacement: &str) -> String {
    let start = ir.find(POT).expect("POT");
    let end = start + ir[start..].find("\n}").expect("POT end");
    let body = &ir[start..end];
    let (rel, _) = body
        .match_indices("@alloc_")
        .nth(nth)
        .expect("panic @alloc_");
    let abs = start + rel;
    let tok_end = abs
        + 1
        + ir[abs + 1..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .expect("global token end");
    let mut out = String::with_capacity(ir.len());
    out.push_str(&ir[..abs]);
    out.push_str(replacement);
    out.push_str(&ir[tok_end..]);
    out
}

/// Replace the `nth` `#dbg_value(...)` line inside `QR` in `ir_dbg` by
/// transforming its four arguments `[loc, var, expr, dbg_loc]`.
fn edit_nth_dbg_value(
    ir_dbg: &str,
    nth: usize,
    head: &str,
    f: impl FnOnce([&str; 4]) -> [String; 4],
) -> String {
    let start = ir_dbg.find(QR).expect("QR");
    let (rel, _) = ir_dbg[start..]
        .match_indices("    #dbg_")
        .nth(nth)
        .expect("dbg_value");
    let line_start = start + rel;
    let line_end = line_start + ir_dbg[line_start..].find('\n').expect("eol");
    let line = &ir_dbg[line_start..line_end];
    let open = line.find('(').expect("(");
    let close = line.rfind(')').expect(")");
    let inner = &line[open + 1..close];
    let expr_at = inner.find("!DIExpression(").expect("!DIExpression(");
    let expr_end = expr_at + inner[expr_at..].find(')').expect(")");
    let (before_expr, expr_and_after) = (&inner[..expr_at], &inner[expr_at..]);
    let (loc, var_part) = before_expr.split_once(',').expect("loc,");
    let var = var_part.trim().trim_end_matches(',').trim();
    let expr = &expr_and_after[..=expr_end - expr_at];
    let dbg_loc = expr_and_after[expr_end - expr_at + 1..]
        .trim()
        .trim_start_matches(',')
        .trim();
    let new_args = f([loc.trim(), var, expr, dbg_loc]);
    let new_line = format!("    {head}({})", new_args.join(", "));
    let mut out = String::with_capacity(ir_dbg.len() + 64);
    out.push_str(&ir_dbg[..line_start]);
    out.push_str(&new_line);
    out.push_str(&ir_dbg[line_end..]);
    out
}

fn edit_first_dbg_value(ir_dbg: &str, f: impl FnOnce([&str; 4]) -> [String; 4]) -> String {
    edit_nth_dbg_value(ir_dbg, 0, "#dbg_value", f)
}

/// 1-based line number of the `nth` `#dbg_` record inside `QR` in `ir_dbg`.
pub fn qr_dbg_line(ir_dbg: &str, nth: usize) -> usize {
    let start = ir_dbg.find(QR).expect("QR");
    let (rel, _) = ir_dbg[start..]
        .match_indices("    #dbg_")
        .nth(nth)
        .expect("dbg line");
    1 + ir_dbg[..start + rel]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
}

/// Return `(var_tok, loc_tok)` of the first `#dbg_value(...)` in `QR`.
fn qr_first_dbg_metas(ir_dbg: &str) -> (String, String) {
    let mut v = String::new();
    let mut d = String::new();
    let _ = edit_first_dbg_value(ir_dbg, |[l, var, e, loc]| {
        v = var.to_string();
        d = loc.to_string();
        [l.into(), var.into(), e.into(), loc.into()]
    });
    (v, d)
}

/// Rewrite the module-level `tok = ...` metadata line in `ir_dbg`.
fn edit_meta_def(ir_dbg: &str, tok: &str, f: impl Fn(&str) -> String) -> String {
    let head = format!("{tok} = ");
    let mut found = false;
    let lines: Vec<String> = ir_dbg
        .lines()
        .map(|l| {
            if l.starts_with(&head) {
                found = true;
                f(&l[head.len()..])
            } else {
                l.to_string()
            }
        })
        .collect();
    assert!(found, "metadata {tok}");
    lines.join("\n") + "\n"
}

/// `dbg=0` near misses for empty `range` and missing panic-argument `@global`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let shape = "a line of no allowed shape";
    vec![
        nm(
            "range: result range(i32 1, 1) (non-zero empty)",
            MINMAX,
            edited(ir, MINMAX, RESULT_RANGE, "range(i32 1, 1)"),
            shape,
        ),
        nm(
            "range: result range(i32 0, 0) (vacuous empty)",
            MINMAX,
            edited(ir, MINMAX, RESULT_RANGE, "range(i32 0, 0)"),
            shape,
        ),
        nm(
            "range: parameter range(i8 5, 5) (non-zero empty)",
            MINMAX,
            edited(ir, MINMAX, PARAM_A, "(i8 noundef range(i8 5, 5) %a,"),
            shape,
        ),
        nm(
            "range: parameter range(i8 0, 0) (vacuous empty)",
            MINMAX,
            edited(ir, MINMAX, PARAM_A, "(i8 noundef range(i8 0, 0) %a,"),
            shape,
        ),
        nm(
            "range: intrinsic range(i8 0, 0) (vacuous empty)",
            MINMAX,
            edited(
                ir,
                MINMAX,
                SMIN_RET,
                "tail call noundef range(i8 0, 0) i8 @llvm.smin.i8",
            ),
            shape,
        ),
        nm(
            "panic: argument global @alloc_missing undefined",
            POT,
            missing_panic_global(ir, 0, "@alloc_missing"),
            "the panic argument `@alloc_missing` has no definition in the module",
        ),
        nm(
            "panic: argument global @llvm.missing intrinsic name",
            POT,
            missing_panic_global(ir, 1, "@llvm.missing"),
            "the panic argument `@llvm.missing` has no definition in the module",
        ),
    ]
}

/// `dbg=2` near misses for `DW_` allowlist, undefined `!N` metadata, and
/// `#dbg_*` variable (`!DILocalVariable`) vs location (`!DILocation`) kinds (#582).
pub fn near_misses_dbg(ir_dbg: &str) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let (vtok, ltok) = qr_first_dbg_metas(ir_dbg);
    let swap_declare = edit_nth_dbg_value(ir_dbg, 1, "#dbg_declare", |[_, v, _, d]| {
        [
            "ptr undef".into(),
            d.into(),
            "!DIExpression()".into(),
            v.into(),
        ]
    });
    vec![
        nm(
            "debug: DIExpression holds disallowed DW_OP_bogus",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, v, _, d]| {
                [
                    l.into(),
                    v.into(),
                    "!DIExpression(DW_OP_bogus)".into(),
                    d.into(),
                ]
            }),
            "a line of no allowed shape",
        ),
        nm(
            "debug: undefined variable metadata !999999",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, _, e, d]| {
                [l.into(), "!999999".into(), e.into(), d.into()]
            }),
            "the debug record metadata `!999999` has no definition in the module",
        ),
        nm(
            "debug: undefined location metadata !999999",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, v, e, _]| {
                [l.into(), v.into(), e.into(), "!999999".into()]
            }),
            "the debug record metadata `!999999` has no definition in the module",
        ),
        nm(
            "debug: variable and location metadata swapped (#582)",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, v, e, d]| {
                [l.into(), d.into(), e.into(), v.into()]
            }),
            "is not a `!DILocalVariable`",
        ),
        nm(
            "debug: location metadata is a !DILocalVariable (#582)",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, v, e, _]| {
                [l.into(), v.into(), e.into(), v.into()]
            }),
            "is not a `!DILocation`",
        ),
        nm(
            "debug: variable metadata is a !DILocation (#582)",
            QR,
            edit_first_dbg_value(ir_dbg, |[l, _, e, d]| {
                [l.into(), d.into(), e.into(), d.into()]
            }),
            "is not a `!DILocalVariable`",
        ),
        nm(
            "debug: #dbg_declare with swapped variable and location metadata (#582)",
            QR,
            swap_declare,
            "is not a `!DILocalVariable`",
        ),
        nm(
            "debug: variable metadata has whitespace-only parens !DILocalVariable( ) (#582)",
            QR,
            edit_meta_def(ir_dbg, &vtok, |_| format!("{vtok} = !DILocalVariable( )")),
            "is not a `!DILocalVariable`",
        ),
        nm(
            "debug: location metadata has trailing token after ) (#582)",
            QR,
            edit_meta_def(ir_dbg, &ltok, |rhs| format!("{ltok} = {rhs} !0")),
            "is not a `!DILocation`",
        ),
    ]
}

/// Valid `range` on parameter + intrinsic (`dbg=0`) and valid `DW_OP_*`
/// sequence (`dbg=2`) that `llvm-as` and both readers must accept.
pub fn agreements(ir: &str, ir_dbg: &str) -> Vec<NearMiss> {
    let ok = |what, at, ir| NearMiss {
        what,
        at,
        ir,
        want: "",
    };
    let valid_range = edited(
        &edited(ir, MINMAX, PARAM_A, "(i8 noundef range(i8 -5, 5) %a,"),
        MINMAX,
        SMIN_RET,
        "tail call noundef range(i8 -5, 5) i8 @llvm.smin.i8",
    );
    let valid_dw = edit_first_dbg_value(ir_dbg, |[l, v, _, d]| {
        [
            l.into(),
            v.into(),
            "!DIExpression(DW_OP_constu, 1, DW_OP_plus, DW_OP_stack_value)".into(),
            d.into(),
        ]
    });
    let valid_dw_signed = edit_first_dbg_value(ir_dbg, |[l, v, _, d]| {
        [
            l.into(),
            v.into(),
            "!DIExpression(DW_OP_LLVM_convert, 32, DW_ATE_signed, DW_OP_stack_value)".into(),
            d.into(),
        ]
    });
    vec![
        ok(
            "range: non-empty range on param and intrinsic",
            MINMAX,
            valid_range,
        ),
        ok("debug: valid DW_OP_* allowlist sequence", QR, valid_dw),
        ok(
            "debug: valid DW_ATE_signed in DIExpression",
            QR,
            valid_dw_signed,
        ),
        {
            let (vtok, ltok) = qr_first_dbg_metas(ir_dbg);
            let with_var = edit_meta_def(ir_dbg, &vtok, |rhs| {
                let q = rhs.find("name: \"").expect("name");
                let q_end = q + 7 + rhs[q + 7..].find('"').expect("end quote");
                let renamed = format!("{}name: \"a)b(;c\"{}", &rhs[..q], &rhs[q_end + 1..]);
                let ty = renamed.find("type: !").expect("type");
                let ty_end = ty
                    + 7
                    + renamed[ty + 7..]
                        .bytes()
                        .take_while(u8::is_ascii_digit)
                        .count();
                let inlined = format!(
                    "{}type: !DIBasicType(name: \"u32\", size: 32, encoding: DW_ATE_unsigned){}",
                    &renamed[..ty],
                    &renamed[ty_end..]
                );
                format!("{vtok}=distinct  {inlined} ; var note")
            });
            let with_both = edit_meta_def(&with_var, &ltok, |rhs| {
                format!("{ltok} = distinct {rhs} ; loc note")
            });
            ok(
                "debug: distinct !DILocalVariable with quoted )(; and inline !DIBasicType, plus distinct !DILocation (#582)",
                QR,
                with_both,
            )
        },
    ]
}
