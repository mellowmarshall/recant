//! Body-line metadata attachment and tuple-node near misses for #594.
#![allow(dead_code)]

use super::super::grammar_ir::{AT, NearMiss, POT, QR};
use super::{BLOCK, LOOPS, edit_in_fn, edit_line, edit_meta, st, table_head};

pub fn near_misses_body(
    ir: &str,
    alias_ids: &(String, String, String),
    loop_tok: &str,
) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let wm = |base: &str, extra: &str| format!("{base}{extra}\n");
    let table_head = table_head(ir);
    let sp_defs = "!900001 = !DIFile(filename: \"a.rs\", directory: \".\")\n!900002 = !DISubroutineType(types: !42)";
    vec![
        nm(
            "body: trailing , !dbg on label line (#594)",
            QR,
            edit_in_fn(ir, QR, |l| l == "start:", |_| "start: , !dbg !42".into()),
            "a module line of no allowed kind",
        ),
        nm(
            "body: disallowed , !range on load (#594)",
            BLOCK,
            wm(
                &edit_in_fn(
                    ir,
                    BLOCK,
                    |l| l.contains(" = load i8,"),
                    |l| format!("{l}, !range !900001"),
                ),
                "!900001 = !{i8 0, i8 2}",
            ),
            "disallowed metadata attachment",
        ),
        nm(
            "body: duplicate , !noundef on load (#594)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| format!("{l}, !noundef !42"),
            ),
            "disallowed metadata attachment",
        ),
        nm(
            "body: out-of-order , !noundef before !alias.scope on load (#594)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| format!("{l}, !alias.scope {}", alias_ids.0),
            ),
            "disallowed metadata attachment",
        ),
        nm(
            "define: !guid points to i32 instead of i64 (#594)",
            QR,
            wm(
                &edit_in_fn(
                    ir,
                    QR,
                    |l| l.starts_with("define "),
                    |l| format!("{}!guid !900001 {{", &l[..l.find("!guid !").unwrap()]),
                ),
                "!900001 = !{i32 7}",
            ),
            "invalid `!guid` metadata",
        ),
        nm(
            "define: !dbg points to non-distinct !DISubprogram (#594)",
            QR,
            wm(
                &edit_in_fn(
                    ir,
                    QR,
                    |l| l.starts_with("define "),
                    |l| {
                        let p = l.find("!guid !").unwrap();
                        format!("{}!dbg !900003 {}", &l[..p], &l[p..])
                    },
                ),
                &format!(
                    "{sp_defs}\n!900003 = !DISubprogram(name: \"f\", scope: !900001, file: !900001, line: 1, type: !900002, spFlags: DISPFlagLocalToUnit)"
                ),
            ),
            "invalid `!dbg` metadata",
        ),
        nm(
            "global: !dbg points to !DIFile instead of !DIGlobalVariableExpression (#594)",
            BLOCK,
            wm(
                &edit_line(
                    ir,
                    |l| l.starts_with(table_head),
                    |l| format!("{}, !dbg !900001", st(l)),
                ),
                "!900001 = !DIFile(filename: \"a.rs\", directory: \".\")",
            ),
            "invalid `!dbg` metadata",
        ),
        nm(
            "global: !guid points to empty tuple !{} (#594)",
            BLOCK,
            wm(
                &edit_line(
                    ir,
                    |l| l.starts_with(table_head),
                    |l| format!("{}, !guid !900001", st(l)),
                ),
                "!900001 = !{}",
            ),
            "invalid `!guid` metadata",
        ),
        nm(
            "body: !noundef on binary add (#594)",
            QR,
            edit_in_fn(
                ir,
                QR,
                |l| l.contains(" = add i32 %b, %a"),
                |l| format!("{l}, !noundef !42"),
            ),
            "invalid `!noundef` metadata",
        ),
        nm(
            "body: !noundef non-empty tuple !{i32 0} on load (#594)",
            BLOCK,
            wm(
                &edit_in_fn(
                    ir,
                    BLOCK,
                    |l| l.contains(" = load i8,"),
                    |l| l.replacen("!noundef !42", "!noundef !900001", 1),
                ),
                "!900001 = !{i32 0}",
            ),
            "invalid `!noundef` metadata",
        ),
        nm(
            "body: !prof on unconditional br (#594)",
            LOOPS,
            wm(
                &edit_in_fn(
                    ir,
                    LOOPS,
                    |l| l == "  br label %bb6",
                    |l| format!("{l}, !prof !900001"),
                ),
                "!900001 = !{!\"branch_weights\", i32 2000, i32 1}",
            ),
            "invalid `!prof` metadata",
        ),
        nm(
            "body: !prof on binary add (#594)",
            QR,
            wm(
                &edit_in_fn(
                    ir,
                    QR,
                    |l| l.contains(" = add i32 %b, %a"),
                    |l| format!("{l}, !prof !900001"),
                ),
                "!900001 = !{!\"branch_weights\", i32 2000, i32 1}",
            ),
            "invalid `!prof` metadata",
        ),
        nm(
            "body: !prof with 1 weight instead of 2 (#594)",
            POT,
            wm(
                &edit_in_fn(
                    ir,
                    POT,
                    |l| l.contains("!prof !"),
                    |l| format!("{}!prof !900001", &l[..l.find("!prof !").unwrap()]),
                ),
                "!900001 = !{!\"branch_weights\", i32 1}",
            ),
            "invalid `!prof` metadata",
        ),
        nm(
            "body: !llvm.loop on load (#594)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| {
                    l.replacen(
                        ", !noundef !42",
                        &format!(", !llvm.loop {loop_tok}, !noundef !42"),
                        1,
                    )
                },
            ),
            "invalid `!llvm.loop` metadata",
        ),
        nm(
            "body: !llvm.loop non-distinct tuple (#594)",
            LOOPS,
            edit_meta(ir, loop_tok, |rhs| {
                format!("{loop_tok} = {}", rhs.replacen("distinct ", "", 1))
            }),
            "invalid `!llvm.loop` metadata",
        ),
        nm(
            "body: !llvm.loop wrong self reference (#594)",
            LOOPS,
            edit_meta(ir, loop_tok, |_| format!("{loop_tok} = distinct !{{!42}}")),
            "invalid `!llvm.loop` metadata",
        ),
        nm(
            "body: !alias.scope with empty scope list !{} (#616)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| l.replacen(", !noundef !42", ", !alias.scope !42", 1),
            ),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: !noalias with empty scope list !{} (#616)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| l.replacen(", !noundef !42", ", !noalias !42", 1),
            ),
            "invalid `!noalias` metadata",
        ),
        nm(
            "body: !alias.scope on binary add (#594)",
            QR,
            edit_in_fn(
                ir,
                QR,
                |l| l.contains(" = add i32 %b, %a"),
                |l| format!("{l}, !alias.scope {}", alias_ids.0),
            ),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: noalias.scope.decl with empty scope list !{} (#594)",
            AT,
            edit_in_fn(
                ir,
                AT,
                |l| l.contains("@llvm.lifetime.start.p0"),
                |l| {
                    format!(
                        "{l}\n  tail call void @llvm.experimental.noalias.scope.decl(metadata !42)"
                    )
                },
            ),
            "invalid scope list `!42`",
        ),
        nm(
            "body: noalias.scope.decl with 2 scopes (#594)",
            AT,
            wm(
                &edit_in_fn(
                    ir,
                    AT,
                    |l| l.contains("@llvm.lifetime.start.p0"),
                    |l| {
                        format!(
                            "{l}\n  tail call void @llvm.experimental.noalias.scope.decl(metadata !900001)"
                        )
                    },
                ),
                &format!("!900001 = !{{{}, {}}}", alias_ids.1, alias_ids.1),
            ),
            "invalid scope list `!900001`",
        ),
        nm(
            "body: alias scope missing distinct (#594)",
            AT,
            edit_meta(ir, &alias_ids.1, |rhs| {
                format!("{} = {}", alias_ids.1, rhs.replacen("distinct ", "", 1))
            }),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: alias scope wrong self reference (#594)",
            AT,
            edit_meta(ir, &alias_ids.1, |_| {
                format!("{} = distinct !{{!42, {}}}", alias_ids.1, alias_ids.2)
            }),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: alias scope with tag wrong self reference (#594)",
            AT,
            edit_meta(ir, &alias_ids.1, |_| {
                format!(
                    "{} = distinct !{{!42, {}, !\"sc\"}}",
                    alias_ids.1, alias_ids.2
                )
            }),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: alias domain missing distinct (#594)",
            AT,
            edit_meta(ir, &alias_ids.2, |rhs| {
                format!("{} = {}", alias_ids.2, rhs.replacen("distinct ", "", 1))
            }),
            "invalid `!alias.scope` metadata",
        ),
        nm(
            "body: alias domain with tag wrong self reference (#594)",
            AT,
            edit_meta(ir, &alias_ids.2, |_| {
                format!("{} = distinct !{{!42, !\"dom\"}}", alias_ids.2)
            }),
            "invalid `!alias.scope` metadata",
        ),
    ]
}
