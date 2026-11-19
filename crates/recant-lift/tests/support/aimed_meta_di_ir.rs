//! Near misses and agreements for #594 on `debuginfo=2` metadata nodes:
//! `!DILocalVariable` / `!DILocation` field schemas, integer widths,
//! target-head kinds, inline `!DIBasicType`, `inlinedAt` cycles, and
//! transitive `!N` definitions.
#![allow(dead_code)]

use super::aimed_meta_ir::{edit_in_fn, edit_meta};
use super::grammar_ir::{NearMiss, QR};

pub const CYCLIC_LOC_WHAT: &str = "di_loc: cyclic inlinedAt self-loop (#594)";

fn qr_dbg_pair(ir_dbg: &str) -> (String, String) {
    let s = ir_dbg.find(QR).expect("QR");
    let body = &ir_dbg[s..s + ir_dbg[s..].find("\n}").expect("}")];
    let dbg = body
        .lines()
        .find(|l| l.contains("#dbg_value("))
        .expect("dbg");
    let inner = &dbg[dbg.find('(').unwrap() + 1..dbg.rfind(')').unwrap()];
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    (parts[1].to_string(), parts[parts.len() - 1].to_string())
}

fn meta_field_val(rhs: &str, key: &str) -> String {
    let pat = format!("{key}: !");
    let p = rhs.find(&pat).expect(key) + pat.len() - 1;
    let n = 1 + rhs[p + 1..].bytes().take_while(u8::is_ascii_digit).count();
    rhs[p..p + n].to_string()
}

pub fn near_misses_dbg(dbg: &str) -> Vec<NearMiss> {
    let nm = |what, ir, want| NearMiss {
        what,
        at: QR,
        ir,
        want,
    };
    let (vtok, ltok) = qr_dbg_pair(dbg);
    let v_rhs = dbg
        .lines()
        .find(|l| l.starts_with(&format!("{vtok} = ")))
        .unwrap()
        .split_once(" = ")
        .unwrap()
        .1;
    let sc = meta_field_val(v_rhs, "scope");
    let fi = meta_field_val(v_rhs, "file");
    let sp_rhs = dbg
        .lines()
        .find(|l| l.starts_with(&format!("{sc} = ")))
        .unwrap()
        .split_once(" = ")
        .unwrap()
        .1;
    let rn = meta_field_val(sp_rhs, "retainedNodes");
    let u32_bt = "!DIBasicType(name: \"u32\", size: 32, encoding: DW_ATE_unsigned)";
    const NOT_VAR: &str = "is not a `!DILocalVariable`";
    const NOT_LOC: &str = "is not a `!DILocation`";

    let mut out = vec![
        nm(
            "debug: trailing , !dbg on #dbg_value (#594)",
            edit_in_fn(
                dbg,
                QR,
                |l| l.contains("#dbg_value("),
                |l| format!("{l}, !dbg {ltok}"),
            ),
            "a metadata attachment on a `debug` line",
        ),
        nm(
            "transitive: undefined !9999999 inside !DISubprogram on define !dbg (#594)",
            edit_meta(dbg, &sc, |rhs| {
                format!("{sc} = {}", rhs.replacen(&fi, "!9999999", 1))
            }),
            "the metadata `!9999999` has no definition in the module",
        ),
        nm(
            "transitive: malformed !DILocalVariable in retainedNodes without #dbg_value (#594)",
            format!(
                "{}!900041 = !DILocalVariable(garbage: 7, scope: {sc})
",
                edit_meta(dbg, &rn, |rhs| format!(
                    "{rn} = {}, !900041}}",
                    rhs.trim_end_matches('}')
                ))
            ),
            "invalid `!DILocalVariable` metadata",
        ),
        nm(
            "transitive: malformed !DILocation in retainedNodes without !dbg (#594)",
            format!(
                "{}!900042 = !DILocation(garbage: 7, scope: {sc})
",
                edit_meta(dbg, &rn, |rhs| format!(
                    "{rn} = {}, !900042}}",
                    rhs.trim_end_matches('}')
                ))
            ),
            "invalid `!DILocation` metadata",
        ),
    ];
    for (what, body) in [
        (
            "di_var: unknown field garbage: 7 (#594)",
            format!("garbage: 7, scope: {sc}, file: {fi}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: duplicate field line (#594)",
            format!("scope: {sc}, file: {fi}, line: 1, line: 2, type: {u32_bt}"),
        ),
        (
            "di_var: out-of-order file before scope (#594)",
            format!("file: {fi}, scope: {sc}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: missing required field scope (#594)",
            format!("file: {fi}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: missing required field file (#594)",
            format!("scope: {sc}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: missing required field line (#594)",
            format!("scope: {sc}, file: {fi}, type: {u32_bt}"),
        ),
        (
            "di_var: missing required field type (#594)",
            format!("scope: {sc}, file: {fi}, line: 1"),
        ),
        (
            "di_var: arg: 65536 (> u16::MAX) (#594)",
            format!("name: \"a\", arg: 65536, scope: {sc}, file: {fi}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: line: 4294967296 (> u32::MAX) (#594)",
            format!("scope: {sc}, file: {fi}, line: 4294967296, type: {u32_bt}"),
        ),
        (
            "di_var: align: 4294967296 (> u32::MAX) (#594)",
            format!("scope: {sc}, file: {fi}, line: 1, type: {u32_bt}, align: 4294967296"),
        ),
        (
            "di_var: negative line: -1 (#594)",
            format!("scope: {sc}, file: {fi}, line: -1, type: {u32_bt}"),
        ),
        (
            "di_var: scope points to !DIFile (#594)",
            format!("scope: {fi}, file: {fi}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: file points to !DISubprogram (#594)",
            format!("scope: {sc}, file: {sc}, line: 1, type: {u32_bt}"),
        ),
        (
            "di_var: type points to !DIFile (#594)",
            format!("scope: {sc}, file: {fi}, line: 1, type: {fi}"),
        ),
        (
            "di_var: inline distinct !DIBasicType (#594)",
            format!("scope: {sc}, file: {fi}, line: 1, type: distinct {u32_bt}"),
        ),
        (
            "di_var: !DIBasicType bad encoding DW_ATE_bogus (#594)",
            format!(
                "scope: {sc}, file: {fi}, line: 1, type: !DIBasicType(name: \"u32\", size: 32, encoding: DW_ATE_bogus)"
            ),
        ),
    ] {
        out.push(nm(
            what,
            edit_meta(dbg, &vtok, |_| format!("{vtok} = !DILocalVariable({body})")),
            NOT_VAR,
        ));
    }
    for (what, rhs) in [
        (
            "di_loc: unknown field garbage: 7 (#594)",
            format!("!DILocation(garbage: 7, scope: {sc})"),
        ),
        (
            "di_loc: missing required field scope (#594)",
            "!DILocation(line: 1, column: 1)".into(),
        ),
        (
            "di_loc: missing required field line (#594)",
            format!("!DILocation(column: 1, scope: {sc})"),
        ),
        (
            "di_loc: column: 65536 (> u16::MAX) (#594)",
            format!("!DILocation(line: 1, column: 65536, scope: {sc})"),
        ),
        (
            "di_loc: line: 4294967296 (> u32::MAX) (#594)",
            format!("!DILocation(line: 4294967296, scope: {sc})"),
        ),
        (
            "di_loc: negative line: -1 (#594)",
            format!("!DILocation(line: -1, scope: {sc})"),
        ),
        (
            "di_loc: scope points to !DIFile (#594)",
            format!("!DILocation(line: 1, scope: {fi})"),
        ),
        (
            "di_loc: inlinedAt points to !DISubprogram (#594)",
            format!("!DILocation(line: 1, scope: {sc}, inlinedAt: {sc})"),
        ),
        (
            CYCLIC_LOC_WHAT,
            format!("distinct !DILocation(line: 1, scope: {sc}, inlinedAt: {ltok})"),
        ),
    ] {
        out.push(nm(
            what,
            edit_meta(dbg, &ltok, |_| format!("{ltok} = {rhs}")),
            NOT_LOC,
        ));
    }
    out
}

pub fn agreements_dbg(dbg: &str) -> Vec<NearMiss> {
    let (vtok, ltok) = qr_dbg_pair(dbg);
    let v_rhs = dbg
        .lines()
        .find(|l| l.starts_with(&format!("{vtok} = ")))
        .unwrap()
        .split_once(" = ")
        .unwrap()
        .1;
    let sc = meta_field_val(v_rhs, "scope");
    let fi = meta_field_val(v_rhs, "file");
    let s1 = edit_meta(dbg, &vtok, |_| {
        format!(
            "{vtok} = !DILocalVariable(name: \"u\", scope: {sc}, file: {fi}, line: 1, type: !DIBasicType(name: \"()\", encoding: DW_ATE_unsigned), align: 8)"
        )
    });
    let s2 = edit_meta(&s1, &ltok, |_| {
        format!("{ltok} = !DILocation(line: 3, scope: {sc}, inlinedAt: !900030)")
    });
    let mut chain = String::new();
    let hops = 128usize;
    for i in 0..hops {
        let id = 900100 + i;
        if i + 1 < hops {
            chain.push_str(&format!(
                "!{id} = !DILocation(line: {}, scope: {sc}, inlinedAt: !{})\n",
                i + 1,
                id + 1
            ));
        } else {
            chain.push_str(&format!(
                "!{id} = !DILocation(line: {}, scope: {sc})\n",
                i + 1
            ));
        }
    }
    let s_deep = edit_meta(dbg, &ltok, |_| {
        format!("{ltok} = !DILocation(line: 3, scope: {sc}, inlinedAt: !900100)")
    });
    vec![
        NearMiss {
            what: "meta: unit !DIBasicType without size and 2-hop inlinedAt (#594)",
            at: QR,
            ir: format!("{s2}!900030 = !DILocation(line: 9, column: 2, scope: {sc})\n"),
            want: "",
        },
        NearMiss {
            what: "meta: 128-hop valid inlinedAt chain (#616)",
            at: QR,
            ir: format!("{s_deep}{chain}"),
            want: "",
        },
    ]
}
