//! Near misses and agreements for #594 re-check (`F1`, `F2`, `F3`):
//! field-label colon adjacency (`key:` vs `key :`), plain `!{...}` tuples,
//! all reachable `!DI*` schemas, and mutant-killing boundary probes. All
//! but one near miss (`f2_global: !DIGlobalVariableExpression var pointing
//! to tuple (#594)`, listed in `META_READS`) are rejected by `llvm-as` 23.1.1.
#![allow(dead_code)]

use super::aimed_meta_ir::{BLOCK, LOOPS, edit_line, edit_meta, table_head};
use super::grammar_ir::{NearMiss, QR};

type QrIds = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

fn qr_dbg_ids(dbg: &str) -> QrIds {
    let s = dbg.find(QR).expect("QR");
    let body = &dbg[s..s + dbg[s..].find("\n}").expect("}")];
    let rec = body.lines().find(|l| l.contains("#dbg_value(")).unwrap();
    let inner = &rec[rec.find('(').unwrap() + 1..rec.rfind(')').unwrap()];
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    let (vtok, ltok) = (parts[1].to_string(), parts[parts.len() - 1].to_string());
    let rhs_of = |tok: &str| {
        dbg.lines()
            .find(|l| l.starts_with(&format!("{tok} = ")))
            .unwrap()
            .split_once(" = ")
            .unwrap()
            .1
    };
    let field = |rhs: &str, k: &str| {
        let pat = format!("{k}: !");
        let p = rhs.find(&pat).expect(k) + pat.len() - 1;
        let n = 1 + rhs[p + 1..].bytes().take_while(u8::is_ascii_digit).count();
        rhs[p..p + n].to_string()
    };
    let vr = rhs_of(&vtok);
    let (sc, fi, bt) = (field(vr, "scope"), field(vr, "file"), field(vr, "type"));
    let spr = rhs_of(&sc);
    let (cu, rn, sr_ty) = (
        field(spr, "unit"),
        field(spr, "retainedNodes"),
        field(spr, "type"),
    );
    (vtok, ltok, sc, fi, bt, cu, rn, sr_ty)
}

pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let child_tok = {
        let br = ir[ir.find(LOOPS).unwrap()..]
            .lines()
            .find(|l| l.contains("!llvm.loop !"))
            .unwrap();
        let p = br.find("!llvm.loop !").unwrap() + 11;
        let ltok = &br[p..p + 1 + br[p + 1..].bytes().take_while(u8::is_ascii_digit).count()];
        let lrhs = ir
            .lines()
            .find(|l| l.starts_with(&format!("{ltok} = ")))
            .unwrap();
        let ac = lrhs.split_once(", !").unwrap().1;
        format!(
            "!{}",
            &ac[..ac.bytes().take_while(u8::is_ascii_digit).count()]
        )
    };
    let table_head = table_head(ir);
    let with_table_dbg = || {
        edit_line(
            ir,
            |l| l.starts_with(table_head),
            |l| format!("{}, !dbg !900062", l.split(", !").next().unwrap()),
        )
    };
    let mut out = Vec::new();
    for (what, rhs) in [
        (
            "f2_tuple: missing comma between metadata strings (#594)",
            "!{!\"llvm.loop.unroll.disable\" !\"x\"}",
        ),
        (
            "f2_tuple: bare identifier in tuple (#594)",
            "!{!\"llvm.loop.unroll.disable\", garbage}",
        ),
        ("f2_tuple: bare identifier RHS on !N (#594)", "garbage"),
        (
            "f2_tuple: trailing tuple after closing brace (#594)",
            "!{} !{}",
        ),
        (
            "f2_tuple: local %x in metadata tuple (#594)",
            "!{!\"llvm.loop.unroll.disable\", %x}",
        ),
        (
            "f2_tuple: named metadata !llvm.ident in tuple (#594)",
            "!{!\"llvm.loop.unroll.disable\", !llvm.ident}",
        ),
        (
            "f2_tuple: ptr @undefined_g in tuple (#594)",
            "!{!\"llvm.loop.unroll.disable\", ptr @undefined_g}",
        ),
        ("f2_tuple: trailing comma in tuple (#594)", "!{null,}"),
        (
            "f2_tuple: non-integer after i32 in tuple (#594)",
            "!{i32 x}",
        ),
    ] {
        out.push(nm(
            what,
            LOOPS,
            edit_meta(ir, &child_tok, |_| format!("{child_tok} = {rhs}")),
            "invalid",
        ));
    }
    out.push(nm(
        "f2_tuple: empty RHS on !N (#594)",
        LOOPS,
        edit_meta(ir, &child_tok, |_| format!("{child_tok} =")),
        "invalid",
    ));
    out.push(nm(
        "f3_global: global !dbg -> !DIGlobalVariable undefined file !9999999 (#594)",
        BLOCK,
        format!(
            "{}!900061 = distinct !DIGlobalVariable(name: \"T\", scope: null, file: !9999999, isLocal: true, isDefinition: true)\n!900062 = !DIGlobalVariableExpression(var: !900061, expr: !DIExpression())\n",
            with_table_dbg()
        ),
        "has no definition in the module",
    ));
    for (what, gve) in [
        (
            "f1_global: space before colon in !DIGlobalVariableExpression (#594)",
            "!DIGlobalVariableExpression(var : !900061, expr: !DIExpression())",
        ),
        (
            "f2_global: unknown field in !DIGlobalVariableExpression (#594)",
            "!DIGlobalVariableExpression(garbage: 1, var: !900061, expr: !DIExpression())",
        ),
        (
            "f2_global: invalid DW_OP_bogus in !DIExpression (#594)",
            "!DIGlobalVariableExpression(var: !900061, expr: !DIExpression(DW_OP_bogus))",
        ),
        (
            "f2_global: >u64::MAX element in !DIExpression (#594)",
            "!DIGlobalVariableExpression(var: !900061, expr: !DIExpression(18446744073709551616))",
        ),
        (
            "f2_global: !DIGlobalVariableExpression var pointing to tuple (#594)",
            "!DIGlobalVariableExpression(var: !900063, expr: !DIExpression())",
        ),
        (
            "gve: missing expr (#594)",
            "!DIGlobalVariableExpression(var: !900061)",
        ),
        (
            "gve: missing var (#594)",
            "!DIGlobalVariableExpression(expr: !DIExpression())",
        ),
        (
            "gve: var: 123 (#594)",
            "!DIGlobalVariableExpression(var: 123, expr: !DIExpression())",
        ),
        (
            "gve: expr: 123 (#594)",
            "!DIGlobalVariableExpression(var: !900061, expr: 123)",
        ),
    ] {
        out.push(nm(
            what,
            BLOCK,
            format!(
                "{}!900061 = distinct !DIGlobalVariable(name: \"T\", scope: null, isLocal: true, isDefinition: true)\n!900063 = !{{}}\n!900062 = {gve}\n",
                with_table_dbg()
            ),
            "invalid `!DIGlobalVariableExpression` metadata",
        ));
    }
    for (what, gv) in [
        (
            "f2_global: unknown field in !DIGlobalVariable (#594)",
            "distinct !DIGlobalVariable(garbage: 1, name: \"T\")",
        ),
        (
            "gv: line > u32::MAX (#594)",
            "distinct !DIGlobalVariable(name: \"T\", line: 4294967296)",
        ),
        (
            "gv: align > u32::MAX (#594)",
            "distinct !DIGlobalVariable(name: \"T\", align: 4294967296)",
        ),
        (
            "gv: duplicate name (#594)",
            "distinct !DIGlobalVariable(name: \"T\", name: \"U\")",
        ),
        (
            "gv: name: 123 (#594)",
            "distinct !DIGlobalVariable(name: 123)",
        ),
        (
            "gv: empty name (#594)",
            "distinct !DIGlobalVariable(name: \"\")",
        ),
        (
            "gv: missing required field name (#616)",
            "distinct !DIGlobalVariable(line: 1)",
        ),
        (
            "gv: linkageName: 123 (#594)",
            "distinct !DIGlobalVariable(name: \"T\", linkageName: 123)",
        ),
        (
            "gv: scope: 123 (#594)",
            "distinct !DIGlobalVariable(name: \"T\", scope: 123)",
        ),
        (
            "gv: file: 123 (#594)",
            "distinct !DIGlobalVariable(name: \"T\", file: 123)",
        ),
        (
            "gv: type: 123 (#594)",
            "distinct !DIGlobalVariable(name: \"T\", type: 123)",
        ),
        (
            "gv: isLocal: maybe (#594)",
            "distinct !DIGlobalVariable(name: \"T\", isLocal: maybe)",
        ),
        (
            "gv: isDefinition: maybe (#594)",
            "distinct !DIGlobalVariable(name: \"T\", isDefinition: maybe)",
        ),
    ] {
        out.push(nm(
            what,
            BLOCK,
            format!("{}!900061 = {gv}\n!900062 = !DIGlobalVariableExpression(var: !900061, expr: !DIExpression())\n", with_table_dbg()),
            "invalid `!DIGlobalVariable` metadata",
        ));
    }
    out
}

pub fn near_misses_dbg(dbg: &str) -> Vec<NearMiss> {
    let nm = |what, ir, want| NearMiss {
        what,
        at: QR,
        ir,
        want,
    };
    let (vtok, ltok, sc, fi, bt, cu, rn, sr_ty) = qr_dbg_ids(dbg);
    let rhs_of = |tok: &str| {
        dbg.lines()
            .find(|l| l.starts_with(&format!("{tok} = ")))
            .unwrap()
            .split_once(" = ")
            .unwrap()
            .1
    };
    let (spr, sr_rhs, cu_rhs) = (rhs_of(&sc), rhs_of(&sr_ty), rhs_of(&cu));
    let add_rn = |extra_defs: &str| {
        format!(
            "{}{extra_defs}\n",
            edit_meta(dbg, &rn, |rhs| format!(
                "{rn} = {}, !900070}}",
                rhs.trim_end_matches('}')
            ))
        )
    };
    let mut out = vec![
        nm(
            "f3: trailing garbage after inlinedAt !N on !DILocation (#594)",
            format!(
                "{}!900069 = !DILocation(line: 9, column: 2, scope: {sc})\n",
                edit_meta(dbg, &ltok, |_| format!(
                    "{ltok} = !DILocation(line: 3, scope: {sc}, inlinedAt: !900069 garbage)"
                ))
            ),
            "is not a `!DILocation`",
        ),
        nm(
            "f2_retained: missing comma in retainedNodes list (#594)",
            edit_meta(dbg, &rn, |_| format!("{rn} = !{{{vtok} {vtok}}}")),
            "invalid metadata node",
        ),
    ];
    for (what, def, want) in [
        ("f2_di: !DILexicalBlock unknown field garbage: 7 (#594)", format!("!900070 = distinct !DILexicalBlock(garbage: 7, scope: {sc})"), "invalid `!DILexicalBlock` metadata"),
        ("f2_di: !DILexicalBlock column: 70000 (> u16::MAX) (#594)", format!("!900070 = distinct !DILexicalBlock(scope: {sc}, file: {fi}, line: 1, column: 70000)"), "invalid `!DILexicalBlock` metadata"),
        ("f3_di: !DILexicalBlock missing scope (#594)", format!("!900070 = distinct !DILexicalBlock(file: {fi}, line: 1)"), "invalid `!DILexicalBlock` metadata"),
        ("f3_di: !DILexicalBlock null scope (#594)", "!900070 = distinct !DILexicalBlock(scope: null)".into(), "invalid `!DILexicalBlock` metadata"),
        ("f2_di: !DILexicalBlockFile missing discriminator (#594)", format!("!900070 = !DILexicalBlockFile(scope: {sc}, file: {fi})"), "invalid `!DILexicalBlockFile` metadata"),
        ("f3_di: !DILexicalBlockFile missing scope (#594)", format!("!900070 = !DILexicalBlockFile(file: {fi}, discriminator: 1)"), "invalid `!DILexicalBlockFile` metadata"),
        ("f3_di: !DILexicalBlockFile discriminator > u32::MAX (#594)", format!("!900070 = !DILexicalBlockFile(scope: {sc}, discriminator: 4294967296)"), "invalid `!DILexicalBlockFile` metadata"),
        ("f2_di: !DIDerivedType missing baseType (#594)", "!900070 = !DIDerivedType(tag: DW_TAG_pointer_type, size: 64)".into(), "invalid `!DIDerivedType` metadata"),
        ("dt: missing tag (#594)", format!("!900070 = !DIDerivedType(baseType: {bt}, size: 64)"), "invalid `!DIDerivedType` metadata"),
        ("f2_di: !DICompositeType unknown field garbage: 7 (#594)", "!900070 = !DICompositeType(garbage: 7, tag: DW_TAG_structure_type)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: invalid tag DW_TAG_bogus (#594)", "!900070 = !DICompositeType(tag: DW_TAG_bogus)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: missing tag (#594)", "!900070 = !DICompositeType(name: \"S\")".into(), "invalid `!DICompositeType` metadata"),
        ("ct: non-string name: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, name: 123)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: line > u32::MAX (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, line: 4294967296)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: align > u32::MAX (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, align: 4294967296)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: size > u64::MAX (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, size: 18446744073709551616)".into(), "invalid `!DICompositeType` metadata"),
        ("ct: invalid flags DIFlagBogus (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, flags: DIFlagBogus)".into(), "invalid `!DICompositeType` metadata"),
        ("f2_di: !DIEnumerator missing value (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(name: \"A\")".into(), "invalid `!DIEnumerator` metadata"),
        ("f3_di: !DIEnumerator missing name (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(value: 1)".into(), "invalid `!DIEnumerator` metadata"),
        ("f3_di: !DIEnumerator invalid bool isUnsigned: maybe (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(name: \"A\", value: 1, isUnsigned: maybe)".into(), "invalid `!DIEnumerator` metadata"),
        ("f2_di: !DISubrange count: -2 (< -1) (#594)", format!("!900070 = !DICompositeType(tag: DW_TAG_array_type, baseType: {bt}, elements: !900071)\n!900071 = !{{!900072}}\n!900072 = !DISubrange(count: -2)"), "invalid `!DISubrange` metadata"),
        ("f3_di: !DISubrange count > i64::MAX (#594)", format!("!900070 = !DICompositeType(tag: DW_TAG_array_type, baseType: {bt}, elements: !900071)\n!900071 = !{{!900072}}\n!900072 = !DISubrange(count: 9223372036854775808)"), "invalid `!DISubrange` metadata"),
        ("f2_di: !DINamespace missing scope (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, scope: !900071)\n!900071 = !DINamespace(name: \"ns\")".into(), "invalid `!DINamespace` metadata"),
        ("f3_di: !DINamespace non-metadata scope: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, scope: !900071)\n!900071 = !DINamespace(scope: 123)".into(), "invalid `!DINamespace` metadata"),
        ("f2_di: !DITemplateTypeParameter missing type (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, templateParams: !900071)\n!900071 = !{!900072}\n!900072 = !DITemplateTypeParameter(name: \"T\")".into(), "invalid `!DITemplateTypeParameter` metadata"),
        ("f2_di: !DISubprogram DISPFlagDefinition without distinct (#594)", format!("!900070 = !DISubprogram(name: \"bad\", file: {fi}, line: 1, type: {sr_ty}, scopeLine: 1, spFlags: DISPFlagDefinition, unit: {cu})"), "invalid `!DISubprogram` metadata"),
        ("sp: missing type (#594)", "!900070 = !DISubprogram(name: \"bad\", spFlags: DISPFlagLocalToUnit)".into(), "invalid `!DISubprogram` metadata"),
        ("sp: missing spFlags (#594)", format!("!900070 = !DISubprogram(name: \"bad\", type: {sr_ty})"), "invalid `!DISubprogram` metadata"),
        ("sp: line > u32::MAX (#594)", format!("!900070 = !DISubprogram(name: \"bad\", line: 4294967296, type: {sr_ty}, spFlags: DISPFlagLocalToUnit)"), "invalid `!DISubprogram` metadata"),
        ("sp: scopeLine > u32::MAX (#594)", format!("!900070 = !DISubprogram(name: \"bad\", scopeLine: 4294967296, type: {sr_ty}, spFlags: DISPFlagLocalToUnit)"), "invalid `!DISubprogram` metadata"),
        ("sp: invalid spFlags DISPFlagBogus (#594)", format!("!900070 = !DISubprogram(name: \"bad\", type: {sr_ty}, spFlags: DISPFlagBogus)"), "invalid `!DISubprogram` metadata"),
        ("f3_di: !DILexicalBlock line > u32::MAX (#594)", format!("!900070 = distinct !DILexicalBlock(scope: {sc}, file: {fi}, line: 4294967296)"), "invalid `!DILexicalBlock` metadata"),
        ("dt: invalid tag DW_TAG_bogus (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_bogus, baseType: {bt}, size: 32)"), "invalid `!DIDerivedType` metadata"),
        ("dt: line > u32::MAX (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_member, baseType: {bt}, line: 4294967296, size: 32)"), "invalid `!DIDerivedType` metadata"),
        ("dt: align > u32::MAX (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_member, baseType: {bt}, align: 4294967296)"), "invalid `!DIDerivedType` metadata"),
        ("dt: dwarfAddressSpace > u32::MAX (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: {bt}, dwarfAddressSpace: 4294967296)"), "invalid `!DIDerivedType` metadata"),
        ("dt: invalid flags DIFlagBogus (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_member, baseType: {bt}, flags: DIFlagBogus)"), "invalid `!DIDerivedType` metadata"),
        ("dt: invalid extraData foo 5 (#594)", format!("!900070 = !DIDerivedType(tag: DW_TAG_member, baseType: {bt}, size: 32, extraData: foo 5)"), "invalid `!DIDerivedType` metadata"),
        ("f3_di: !DISubrange lowerBound > i64::MAX (#594)", format!("!900070 = !DICompositeType(tag: DW_TAG_array_type, baseType: {bt}, elements: !900071)\n!900071 = !{{!900072}}\n!900072 = !DISubrange(count: 1, lowerBound: 9223372036854775808)"), "invalid `!DISubrange` metadata"),
    ] {
        out.push(nm(what, add_rn(&def), want));
    }
    for (what, tok, rhs, want) in [
        ("f2_di: !DISubprogram unknown field garbage: 7 (#594)", &sc, spr.replacen("!DISubprogram(", "!DISubprogram(garbage: 7, ", 1), "invalid `!DISubprogram` metadata"),
        ("f2_di: !DISubprogram invalid flag DIFlagBogus (#594)", &sc, spr.replacen("DIFlagPrototyped", "DIFlagBogus", 1), "invalid `!DISubprogram` metadata"),
        ("f2_di: !DIFile unknown field garbage: 7 (#594)", &fi, "!DIFile(garbage: 7, filename: \"a.rs\", directory: \".\")".into(), "invalid `!DIFile` metadata"),
        ("f2_di: !DIFile checksumkind without checksum (#594)", &fi, "!DIFile(filename: \"a.rs\", directory: \".\", checksumkind: CSK_MD5)".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile checksum without checksumkind (#594)", &fi, "!DIFile(filename: \"a.rs\", directory: \".\", checksum: \"00\")".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile missing directory (#594)", &fi, "!DIFile(filename: \"a.rs\")".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile missing filename (#594)", &fi, "!DIFile(directory: \".\")".into(), "invalid `!DIFile` metadata"),
        ("f2_di: !DISubroutineType unknown field garbage: 7 (#594)", &sr_ty, sr_rhs.replacen("!DISubroutineType(", "!DISubroutineType(garbage: 7, ", 1), "invalid `!DISubroutineType` metadata"),
        ("f3_di: !DISubroutineType missing types (#594)", &sr_ty, "!DISubroutineType(cc: DW_CC_normal)".into(), "invalid `!DISubroutineType` metadata"),
        ("f3_di: !DISubroutineType invalid flags DIFlagBogus (#594)", &sr_ty, format!("!DISubroutineType(types: {rn}, flags: DIFlagBogus)"), "invalid `!DISubroutineType` metadata"),
        ("f2_di: !DICompileUnit unknown field garbage: 7 (#594)", &cu, cu_rhs.replacen("!DICompileUnit(", "!DICompileUnit(garbage: 7, ", 1), "invalid `!DICompileUnit` metadata"),
        ("f2_di: !DICompileUnit missing distinct (#594)", &cu, cu_rhs.trim_start_matches("distinct ").into(), "invalid `!DICompileUnit` metadata"),
        ("f1: space before colon in !DILocation (line : 35) (#594)", &ltok, format!("distinct !DILocation(line : 35, column: 5, scope: {sc})"), "is not a `!DILocation`"),
        ("f3: duplicate line on !DILocation (#594)", &ltok, format!("!DILocation(line: 1, line: 2, scope: {sc})"), "is not a `!DILocation`"),
        ("f1: space before colon in !DILocalVariable (name : \"a\") (#594)", &vtok, format!("!DILocalVariable(name : \"a\", arg: 1, scope: {sc}, file: {fi}, line: 34, type: {bt})"), "is not a `!DILocalVariable`"),
        ("f1: space before colon in numbered !DIBasicType (size : 32) (#594)", &bt, "!DIBasicType(name: \"u32\", size : 32, encoding: DW_ATE_unsigned)".into(), "is not a `!DILocalVariable`"),
        ("f3: duplicate name on !DIBasicType (#594)", &bt, "!DIBasicType(name: \"u32\", name: \"u32\", size: 32, encoding: DW_ATE_unsigned)".into(), "is not a `!DILocalVariable`"),
        ("f1: space before colon in inline !DIBasicType (size : 32) (#594)", &vtok, format!("!DILocalVariable(name: \"a\", scope: {sc}, file: {fi}, line: 1, type: !DIBasicType(name: \"u32\", size : 32, encoding: DW_ATE_unsigned))"), "is not a `!DILocalVariable`"),
        ("f1: space before colon in !DIFile (filename : \"a.rs\") (#594)", &fi, "!DIFile(filename : \"a.rs\", directory: \"/d\")".into(), "invalid `!DIFile` metadata"),
        ("f3: unquoted name: a on !DILocalVariable (#594)", &vtok, format!("!DILocalVariable(name: a, scope: {sc}, file: {fi}, line: 1, type: {bt})"), "is not a `!DILocalVariable`"),
        ("f3: unquoted name: u32 on !DIBasicType (#594)", &bt, "!DIBasicType(name: u32, size: 32, encoding: DW_ATE_unsigned)".into(), "is not a `!DILocalVariable`"),
        ("f3: negative size: -1 on !DIBasicType (#594)", &bt, "!DIBasicType(name: \"u32\", size: -1, encoding: DW_ATE_unsigned)".into(), "is not a `!DILocalVariable`"),
        ("f3: overflow size > u64::MAX on !DIBasicType (#594)", &bt, "!DIBasicType(name: \"u32\", size: 18446744073709551616, encoding: DW_ATE_unsigned)".into(), "is not a `!DILocalVariable`"),
        ("cu: missing file (#594)", &cu, "distinct !DICompileUnit(language: DW_LANG_Rust)".into(), "invalid `!DICompileUnit` metadata"),
        ("cu: missing language (#594)", &cu, format!("distinct !DICompileUnit(file: {fi})"), "invalid `!DICompileUnit` metadata"),
        ("cu: invalid language DW_LANG_bogus (#594)", &cu, format!("distinct !DICompileUnit(language: DW_LANG_bogus, file: {fi})"), "invalid `!DICompileUnit` metadata"),
        ("cu: runtimeVersion > u32::MAX (#594)", &cu, format!("distinct !DICompileUnit(language: DW_LANG_Rust, file: {fi}, runtimeVersion: 4294967296)"), "invalid `!DICompileUnit` metadata"),
        ("cu: invalid emissionKind (#594)", &cu, format!("distinct !DICompileUnit(language: DW_LANG_Rust, file: {fi}, emissionKind: BogusEmission)"), "invalid `!DICompileUnit` metadata"),
        ("cu: invalid nameTableKind (#594)", &cu, format!("distinct !DICompileUnit(language: DW_LANG_Rust, file: {fi}, nameTableKind: BogusTable)"), "invalid `!DICompileUnit` metadata"),
        ("f3_di: !DIFile invalid checksumkind CSK_BOGUS (#594)", &fi, "!DIFile(filename: \"a.rs\", directory: \".\", checksumkind: CSK_BOGUS, checksum: \"00\")".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile duplicate filename (#594)", &fi, "!DIFile(filename: \"a.rs\", filename: \"b.rs\", directory: \".\")".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DISubroutineType invalid cc DW_CC_bogus (#594)", &sr_ty, format!("!DISubroutineType(types: {rn}, cc: DW_CC_bogus)"), "invalid `!DISubroutineType` metadata"),
        ("f3_di: !DISubroutineType types: 123 (#594)", &sr_ty, "!DISubroutineType(types: 123)".into(), "invalid `!DISubroutineType` metadata"),
        ("sp: type: null (#594)", &sc, spr.replacen(&format!("type: {sr_ty}"), "type: null", 1), "invalid `!DISubprogram` metadata"),
        ("sp: spFlags: DISPFlagZero (#594)", &sc, spr.replacen("DISPFlagDefinition", "DISPFlagZero | DISPFlagDefinition", 1), "invalid `!DISubprogram` metadata"),
        ("f3_di: !DISubroutineType flags: DIFlagZero (#594)", &sr_ty, "!DISubroutineType(flags: DIFlagZero, types: !{})".into(), "invalid `!DISubroutineType` metadata"),
        ("f3_di: !DIFile filename: 123 (#594)", &fi, "!DIFile(filename: 123, directory: \".\")".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile directory: 123 (#594)", &fi, "!DIFile(filename: \"a.rs\", directory: 123)".into(), "invalid `!DIFile` metadata"),
        ("f3_di: !DIFile checksum: 123 (#594)", &fi, "!DIFile(filename: \"a.rs\", directory: \".\", checksumkind: CSK_MD5, checksum: 123)".into(), "invalid `!DIFile` metadata"),
        ("cu: file: null (#594)", &cu, "distinct !DICompileUnit(language: DW_LANG_Rust, file: null)".into(), "invalid `!DICompileUnit` metadata"),
    ] {
        out.push(nm(what, edit_meta(dbg, tok, |_| format!("{tok} = {rhs}")), want));
    }
    for (what, kv) in [
        ("cu: producer: 123 (#594)", "producer: 123"),
        ("cu: isOptimized: maybe (#594)", "isOptimized: maybe"),
        (
            "cu: splitDebugInlining: maybe (#594)",
            "splitDebugInlining: maybe",
        ),
        ("cu: enums: 123 (#594)", "enums: 123"),
        ("cu: retainedTypes: 123 (#594)", "retainedTypes: 123"),
        ("cu: globals: 123 (#594)", "globals: 123"),
        ("cu: imports: 123 (#594)", "imports: 123"),
    ] {
        let rhs = format!("distinct !DICompileUnit(language: DW_LANG_Rust, file: {fi}, {kv})");
        out.push(nm(
            what,
            edit_meta(dbg, &cu, |_| format!("{cu} = {rhs}")),
            "invalid `!DICompileUnit` metadata",
        ));
    }
    for (what, kv) in [
        ("sp: name: 123 (#594)", "name: 123"),
        ("sp: linkageName: 123 (#594)", "linkageName: 123"),
        ("sp: scope: 123 (#594)", "scope: 123"),
        ("sp: file: 123 (#594)", "file: 123"),
        ("sp: unit: 123 (#594)", "unit: 123"),
        ("sp: templateParams: 123 (#594)", "templateParams: 123"),
        ("sp: declaration: 123 (#594)", "declaration: 123"),
        ("sp: retainedNodes: 123 (#594)", "retainedNodes: 123"),
        ("sp: flags: DIFlagZero (#594)", "flags: DIFlagZero"),
    ] {
        let def =
            format!("!900070 = !DISubprogram({kv}, type: {sr_ty}, spFlags: DISPFlagLocalToUnit)");
        out.push(nm(what, add_rn(&def), "invalid `!DISubprogram` metadata"));
    }
    for (what, kv) in [
        ("dt: baseType: 123 (#594)", "baseType: 123"),
        ("dt: name: 123 (#594)", "name: 123"),
        ("dt: scope: 123 (#594)", "scope: 123"),
        ("dt: file: 123 (#594)", "file: 123"),
        ("dt: size: -1 (#594)", "size: -1"),
        ("dt: size > u64::MAX (#594)", "size: 18446744073709551616"),
        ("dt: offset: -1 (#594)", "offset: -1"),
        (
            "dt: offset > u64::MAX (#594)",
            "offset: 18446744073709551616",
        ),
        ("dt: flags: DIFlagZero (#594)", "flags: DIFlagZero"),
    ] {
        let def = if kv.starts_with("baseType:") {
            format!("!900070 = !DIDerivedType(tag: DW_TAG_member, {kv})")
        } else {
            format!("!900070 = !DIDerivedType(tag: DW_TAG_member, baseType: {bt}, {kv})")
        };
        out.push(nm(what, add_rn(&def), "invalid `!DIDerivedType` metadata"));
    }
    for (what, kv) in [
        ("ct: scope: 123 (#594)", "scope: 123"),
        ("ct: file: 123 (#594)", "file: 123"),
        ("ct: baseType: 123 (#594)", "baseType: 123"),
        ("ct: size: -1 (#594)", "size: -1"),
        ("ct: offset: -1 (#594)", "offset: -1"),
        (
            "ct: offset > u64::MAX (#594)",
            "offset: 18446744073709551616",
        ),
        ("ct: elements: 123 (#594)", "elements: 123"),
        ("ct: vtableHolder: 123 (#594)", "vtableHolder: 123"),
        ("ct: templateParams: 123 (#594)", "templateParams: 123"),
        ("ct: identifier: 123 (#594)", "identifier: 123"),
        ("ct: discriminator: 123 (#594)", "discriminator: 123"),
        ("ct: flags: DIFlagZero (#594)", "flags: DIFlagZero"),
    ] {
        let def = format!("!900070 = !DICompositeType(tag: DW_TAG_structure_type, {kv})");
        out.push(nm(
            what,
            add_rn(&def),
            "invalid `!DICompositeType` metadata",
        ));
    }
    for (what, def, want) in [
        ("f3_di: !DILexicalBlock file: 123 (#594)", format!("!900070 = distinct !DILexicalBlock(scope: {sc}, file: 123)"), "invalid `!DILexicalBlock` metadata"),
        ("f3_di: !DILexicalBlockFile scope: null (#594)", "!900070 = !DILexicalBlockFile(scope: null, discriminator: 1)".into(), "invalid `!DILexicalBlockFile` metadata"),
        ("f3_di: !DILexicalBlockFile file: 123 (#594)", format!("!900070 = !DILexicalBlockFile(scope: {sc}, discriminator: 1, file: 123)"), "invalid `!DILexicalBlockFile` metadata"),
        ("f3_di: !DIEnumerator name: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(name: 123, value: 0)".into(), "invalid `!DIEnumerator` metadata"),
        ("f3_di: !DIEnumerator value: \"bad\" (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(name: \"A\", value: \"bad\")".into(), "invalid `!DIEnumerator` metadata"),
        ("f3_di: !DIEnumerator unsigned negative (#594)", "!900070 = !DICompositeType(tag: DW_TAG_enumeration_type, elements: !900071)\n!900071 = !{!900072}\n!900072 = !DIEnumerator(name: \"A\", value: -1, isUnsigned: true)".into(), "invalid `!DIEnumerator` metadata"),
        ("f3_di: !DINamespace name: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, scope: !900071)\n!900071 = !DINamespace(scope: null, name: 123)".into(), "invalid `!DINamespace` metadata"),
        ("f3_di: !DINamespace exportSymbols: maybe (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, scope: !900071)\n!900071 = !DINamespace(scope: null, exportSymbols: maybe)".into(), "invalid `!DINamespace` metadata"),
        ("f3_di: !DITemplateTypeParameter type: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, templateParams: !900071)\n!900071 = !{!900072}\n!900072 = !DITemplateTypeParameter(type: 123)".into(), "invalid `!DITemplateTypeParameter` metadata"),
        ("f3_di: !DITemplateTypeParameter name: 123 (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, templateParams: !900071)\n!900071 = !{!900072}\n!900072 = !DITemplateTypeParameter(type: null, name: 123)".into(), "invalid `!DITemplateTypeParameter` metadata"),
        ("f3_di: !DITemplateTypeParameter defaulted: maybe (#594)", "!900070 = !DICompositeType(tag: DW_TAG_structure_type, templateParams: !900071)\n!900071 = !{!900072}\n!900072 = !DITemplateTypeParameter(type: null, defaulted: maybe)".into(), "invalid `!DITemplateTypeParameter` metadata"),
    ] {
        out.push(nm(what, add_rn(&def), want));
    }
    out
}

pub fn agreements_dbg(dbg: &str) -> Vec<NearMiss> {
    let (_, ltok, sc, fi, bt, _, rn, _) = qr_dbg_ids(dbg);
    let s1 = edit_meta(dbg, &ltok, |_| {
        format!("{ltok} = !DILocation(line: 4, column: 2, scope: !900080)")
    });
    let s2 = edit_meta(&s1, &rn, |rhs| {
        format!("{rn} = {}, !900082, !900086}}", rhs.trim_end_matches('}'))
    });
    let extra = format!(
        "!900080 = !DILexicalBlockFile(scope: !900081, file: {fi}, discriminator: 2)\n!900081 = distinct !DILexicalBlock(scope: {sc}, file: {fi}, line: 3, column: 1)\n!900082 = !DICompositeType(tag: DW_TAG_enumeration_type, name: \"E\", scope: !900085, file: {fi}, size: 32, align: 32, elements: !900083, templateParams: !900088)\n!900083 = !{{!900084}}\n!900084 = !DIEnumerator(name: \"Neg\", value: -1, isUnsigned: false)\n!900085 = !DINamespace(name: \"m\", scope: null)\n!900086 = !DICompositeType(tag: DW_TAG_array_type, baseType: !900087, size: 64, align: 32, elements: !900090)\n!900087 = !DIDerivedType(tag: DW_TAG_member, name: \"f\", baseType: {bt}, size: 32, align: 32, extraData: i128 -5)\n!900088 = !{{!900089}}\n!900089 = !DITemplateTypeParameter(name: \"T\", type: {bt})\n!900090 = !{{!900091}}\n!900091 = !DISubrange(count: -1, lowerBound: 0)\n"
    );
    vec![NearMiss {
        what: "meta_nodes: full DI graph (LexicalBlock/File, Composite/Derived, Enumerator, Subrange, Namespace, TemplateParam) (#594)",
        at: QR,
        ir: format!("{s2}{extra}"),
        want: "",
    }]
}
