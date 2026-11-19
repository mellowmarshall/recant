//! Near misses and agreements for #594 (metadata attachments on `define`,
//! globals, `declare`, `attributes`, and body lines; untouched `%""`; and
//! #598 cursor-rewind guards).
#![allow(dead_code)]

#[path = "aimed_meta_body_ir.rs"]
mod aimed_meta_body_ir;
use super::aimed_ir::pot_panic_globals;
use super::edit::edited;
use super::grammar_ir::{AT, NearMiss, POT, QR};

pub const BLOCK: &str = "5crc3212update_block(";
pub const LOOPS: &str = "7kernels9ops_loops(";
pub const SIGNED: &str = "7kernels10ops_signed(";

pub fn table_head(ir: &str) -> &str {
    let l = ir
        .lines()
        .find(|l| l.starts_with('@') && l.contains("5crc325TABLE ="))
        .expect("crc32::TABLE");
    &l[..l.find(" = ").expect("=") + 3]
}

pub fn edit_line(ir: &str, pred: impl Fn(&str) -> bool, f: impl FnOnce(&str) -> String) -> String {
    let mut f = Some(f);
    let mut out = Vec::new();
    for l in ir.lines() {
        if pred(l)
            && let Some(apply) = f.take()
        {
            out.push(apply(l));
        } else {
            out.push(l.to_string());
        }
    }
    assert!(f.is_none(), "target line not found");
    out.join("\n") + "\n"
}

pub fn edit_in_fn(
    ir: &str,
    mark: &str,
    pred: impl Fn(&str) -> bool,
    f: impl FnOnce(&str) -> String,
) -> String {
    let (mut in_fn, mut f, mut out) = (false, Some(f), Vec::new());
    for l in ir.lines() {
        if l.starts_with("define ") && l.contains(mark) {
            in_fn = true;
        }
        if in_fn
            && pred(l)
            && let Some(apply) = f.take()
        {
            out.push(apply(l));
        } else {
            out.push(l.to_string());
        }
        if in_fn && l == "}" {
            in_fn = false;
        }
    }
    assert!(f.is_none(), "target line in {mark} not found");
    out.join("\n") + "\n"
}

pub fn edit_meta(ir: &str, tok: &str, f: impl FnOnce(&str) -> String) -> String {
    let head = format!("{tok} = ");
    edit_line(
        ir,
        |l| l.starts_with(&head),
        |l| f(l.split_once(" = ").unwrap().1),
    )
}

pub fn st(l: &str) -> &str {
    l.split(", !").next().unwrap()
}

pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let (p_msg, p_loc, p_file) = pot_panic_globals(ir);
    let table_head = table_head(ir);
    let pers_grp = ir
        .lines()
        .find(|l| l.starts_with("declare ") && l.contains("@rust_eh_personality("))
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_string();
    let fshl_grp = ir
        .lines()
        .find(|l| l.starts_with("declare ") && l.contains("@llvm.fshl.i32("))
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .to_string();
    let alias_ids = {
        let mc = ir[ir.find(AT).unwrap()..]
            .lines()
            .find(|l| l.contains("!alias.scope !"))
            .unwrap();
        let p = mc.find("!alias.scope !").unwrap() + 13;
        let list_tok =
            mc[p..p + 1 + mc[p + 1..].bytes().take_while(u8::is_ascii_digit).count()].to_string();
        let ll = ir
            .lines()
            .find(|l| l.starts_with(&format!("{list_tok} = ")))
            .unwrap();
        let q = ll.find("!{!").unwrap() + 2;
        let sc_tok =
            ll[q..q + 1 + ll[q + 1..].bytes().take_while(u8::is_ascii_digit).count()].to_string();
        let sl = ir
            .lines()
            .find(|l| l.starts_with(&format!("{sc_tok} = ")))
            .unwrap();
        let ac = sl.split_once(", !").unwrap().1;
        let dom_tok = format!(
            "!{}",
            &ac[..ac.bytes().take_while(u8::is_ascii_digit).count()]
        );
        (list_tok, sc_tok, dom_tok)
    };
    let loop_tok = {
        let br = ir[ir.find(LOOPS).unwrap()..]
            .lines()
            .find(|l| l.contains("!llvm.loop !"))
            .unwrap();
        let p = br.find("!llvm.loop !").unwrap() + 11;
        br[p..p + 1 + br[p + 1..].bytes().take_while(u8::is_ascii_digit).count()].to_string()
    };
    let wm = |base: &str, extra: &str| format!("{base}{extra}\n");
    const UNDEF: &str = "the metadata `!999999` has no definition in the module";
    let sp_defs = "!900001 = !DIFile(filename: \"a.rs\", directory: \".\")\n!900002 = !DISubroutineType(types: !42)";

    let mut out = vec![
        nm(
            "declare: variadic @rust_eh_personality extra i32 before noundef (#598)",
            QR,
            edit_line(
                ir,
                |l| l.starts_with("declare ") && l.contains("@rust_eh_personality("),
                |_| {
                    format!(
                        "declare i32 noundef range(i32 0, 10) i32 @rust_eh_personality(i32 noundef, i32 noundef, i64 noundef, ptr noundef, ptr noundef) unnamed_addr {pers_grp}"
                    )
                },
            ),
            "the declaration of `@rust_eh_personality`",
        ),
        nm(
            "global: private local_unnamed_addr table global (#598)",
            BLOCK,
            edit_line(
                ir,
                |l| l.starts_with(table_head),
                |l| l.replacen("local_unnamed_addr", "private local_unnamed_addr", 1),
            ),
            "7kernels5crc325TABLE`",
        ),
        nm(
            "module: empty quoted local %\"\" in untouched function body (#594)",
            QR,
            edit_line(
                ir,
                |l| l == "  %0 = and i128 %other.0, %self.0",
                |l| format!("  %\"\" = add i128 %other.0, 1\n{l}"),
            ),
            "a `%` with no name",
        ),
        nm(
            "define: undefined !guid !999999 (#594)",
            QR,
            edit_in_fn(
                ir,
                QR,
                |l| l.starts_with("define "),
                |l| format!("{}!guid !999999 {{", &l[..l.find("!guid !").unwrap()]),
            ),
            UNDEF,
        ),
        nm(
            "define: undefined !dbg !999999 (#594)",
            QR,
            edit_in_fn(
                ir,
                QR,
                |l| l.starts_with("define "),
                |l| {
                    let p = l.find("!guid !").unwrap();
                    format!("{}!dbg !999999 {}", &l[..p], &l[p..])
                },
            ),
            UNDEF,
        ),
        nm(
            "global: undefined !guid !999999 on panic message global (#594)",
            POT,
            edit_line(
                ir,
                |l| l.starts_with(&format!("{p_msg} = ")),
                |l| format!("{}, !guid !999999", st(l)),
            ),
            UNDEF,
        ),
        nm(
            "global: undefined !guid !999999 on panic location global (#594)",
            POT,
            edit_line(
                ir,
                |l| l.starts_with(&format!("{p_loc} = ")),
                |l| format!("{}, !guid !999999", st(l)),
            ),
            UNDEF,
        ),
        nm(
            "global: undefined !guid !999999 on inner panic file global (#594)",
            POT,
            edit_line(
                ir,
                |l| l.starts_with(&format!("{p_file} = ")),
                |l| format!("{}, !guid !999999", st(l)),
            ),
            UNDEF,
        ),
        nm(
            "global: undefined !dbg !999999 on table global (#594)",
            BLOCK,
            edit_line(
                ir,
                |l| l.starts_with(table_head),
                |l| format!("{}, !dbg !999999", st(l)),
            ),
            UNDEF,
        ),
        nm(
            "body: undefined !dbg !999999 on load (#594)",
            BLOCK,
            edit_in_fn(
                ir,
                BLOCK,
                |l| l.contains(" = load i8,"),
                |l| l.replacen(", !noundef", ", !dbg !999999, !noundef", 1),
            ),
            UNDEF,
        ),
        nm(
            "body: undefined metadata !999999 on noalias.scope.decl (#594)",
            AT,
            edit_in_fn(
                ir,
                AT,
                |l| l.contains("@llvm.lifetime.start.p0"),
                |l| {
                    format!(
                        "{l}\n  tail call void @llvm.experimental.noalias.scope.decl(metadata !999999)"
                    )
                },
            ),
            UNDEF,
        ),
        nm(
            "declare: trailing , !guid !42 on intrinsic declare (#594)",
            QR,
            edit_line(
                ir,
                |l| l.starts_with("declare ") && l.contains("@llvm.fshl.i32("),
                |l| format!("{l}, !guid !42"),
            ),
            "a metadata attachment on a `declare` line",
        ),
        nm(
            "attributes: trailing , !guid !42 on attribute group (#594)",
            QR,
            edit_line(
                ir,
                |l| l.starts_with(&format!("attributes {fshl_grp} = ")),
                |l| format!("{l}, !guid !42"),
            ),
            "a metadata attachment on a `attributes` line",
        ),
        nm(
            "define: trailing , !guid after { on define (#594)",
            QR,
            edit_in_fn(
                ir,
                QR,
                |l| l.starts_with("define "),
                |l| format!("{l}, !guid !42"),
            ),
            "a module line of no allowed kind",
        ),
        nm(
            "define: disallowed !range !42 on define (#594)",
            QR,
            edited(ir, QR, "!guid !", "!range !42 !guid !"),
            "a line of no allowed shape",
        ),
        nm(
            "define: duplicate !guid on define (#594)",
            QR,
            wm(
                &edited(ir, QR, "!guid !", "!guid !900001 !guid !"),
                "!900001 = !{i64 1}",
            ),
            "a line of no allowed shape",
        ),
        nm(
            "define: out-of-order !guid before !dbg on define (#594)",
            QR,
            wm(
                &edit_in_fn(
                    ir,
                    QR,
                    |l| l.starts_with("define "),
                    |l| l.replacen(" {", " !dbg !900003 {", 1),
                ),
                &format!(
                    "{sp_defs}\n!900003 = distinct !DISubprogram(name: \"f\", scope: !900001, file: !900001, line: 1, type: !900002, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition)"
                ),
            ),
            "a line of no allowed shape",
        ),
        nm(
            "global: disallowed !range !42 on panic message global (#594)",
            POT,
            edit_line(
                ir,
                |l| l.starts_with(&format!("{p_msg} = ")),
                |l| format!("{}, !range !42", st(l)),
            ),
            "disallowed global metadata attachment",
        ),
        nm(
            "global: duplicate !guid on table global (#594)",
            BLOCK,
            wm(
                &edit_line(
                    ir,
                    |l| l.starts_with(table_head),
                    |l| format!("{}, !guid !900001, !guid !900001", st(l)),
                ),
                "!900001 = !{i64 7}",
            ),
            "disallowed global metadata attachment",
        ),
        nm(
            "global: out-of-order !guid before !dbg on table global (#594)",
            BLOCK,
            wm(
                &edit_line(
                    ir,
                    |l| l.starts_with(table_head),
                    |l| format!("{}, !guid !900001, !dbg !900003", st(l)),
                ),
                "!900001 = !{i64 7}\n!900002 = distinct !DIGlobalVariable(name: \"T\", scope: null, isLocal: true, isDefinition: true)\n!900003 = !DIGlobalVariableExpression(var: !900002, expr: !DIExpression())",
            ),
            "disallowed global metadata attachment",
        ),
    ];
    out.extend(aimed_meta_body_ir::near_misses_body(
        ir, &alias_ids, &loop_tok,
    ));
    out
}

pub fn agreements(ir: &str) -> Vec<NearMiss> {
    let ok = |what, at, ir| NearMiss {
        what,
        at,
        ir,
        want: "",
    };
    let table_head = table_head(ir);
    let rich_ir = {
        let s1 = edit_line(
            ir,
            |l| l.starts_with(table_head),
            |l| format!("{}, !dbg !900010, !guid !900011", st(l)),
        );
        let s2 = edit_in_fn(
            &s1,
            BLOCK,
            |l| l.contains(" = load i8,"),
            |l| {
                l.replacen(
                    ", !noundef !42",
                    ", !dbg !900016, !alias.scope !900014, !noalias !900014, !noundef !42",
                    1,
                )
            },
        );
        format!(
            "{s2}!900008 = !DIFile(filename: \"a.rs\", directory: \".\")\n!900009 = !DISubroutineType(types: !42)\n!900010 = !DIGlobalVariableExpression(var: !900017, expr: !DIExpression())\n!900011 = !{{i64 -7}}\n!900012 = distinct !{{!900012, !\"dom\"}}\n!900013 = distinct !{{!900013, !900012, !\"sc\"}}\n!900014 = !{{!900013}}\n!900015 = distinct !DISubprogram(name: \"f\", scope: !900008, file: !900008, line: 1, type: !900009, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition)\n!900016 = !DILocation(line: 2, column: 4, scope: !900015)\n!900017 = distinct !DIGlobalVariable(name: \"T\", scope: !900015, file: !900008, line: 1, type: !900018, isLocal: true, isDefinition: true)\n!900018 = !DIBasicType(name: \"u32\", size: 32, encoding: DW_ATE_unsigned)\n"
        )
    };
    let prof_expected = format!(
        "{}!900020 = !{{!\"branch_weights\", !\"expected\", i32 2000, i32 1}}\n",
        edit_in_fn(
            ir,
            SIGNED,
            |l| l.contains(" = select i1 "),
            |l| format!("{l}, !prof !900020")
        )
    );
    vec![
        ok(
            "meta: global !dbg+!guid and load !dbg+!alias.scope+!noalias+!noundef (#594)",
            BLOCK,
            rich_ir,
        ),
        ok(
            "meta: select !prof with !\"expected\" marker (#594)",
            SIGNED,
            prof_expected,
        ),
    ]
}
