//! Shared RV32IM IR helpers, real-IR near misses, and semantic IR mutants for
//! untouched production `recant_workloads::deflate::dist_index` (#1324).
#![allow(dead_code)]

use super::key_gen_ir;

/// One real-IR near miss constructed by a single-line edit.
pub struct NearMiss {
    /// Short name of the near miss.
    pub what: &'static str,
    /// Edited LLVM IR.
    pub ir: String,
    /// Substring expected in `recant_lift`'s refusal.
    pub lifter: &'static str,
    /// Substring expected in `recant_smt::llvm_ir::read`'s refusal (`None` when
    /// the checker reads the IR and Z3 refutes the constant-phi bound lemma).
    pub checker: Option<&'static str>,
}

/// One valid-IR semantic mutant (reads and lifts cleanly, but differs from
/// `deflate::dist_index`, so Z3 must refute equivalence).
pub struct Mutant {
    /// Short name of the semantic mutant.
    pub what: &'static str,
    /// Edited LLVM IR.
    pub ir: String,
}

/// Symbol of `deflate::dist_index` inside `ir` (`workloads` or `recant_workloads`).
pub fn symbol(ir: &str) -> String {
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with("7deflate10dist_index"))
        .expect("no symbol for deflate::dist_index")
        .to_string()
}

fn edit_fn(ir: &str, needle: &str, f: impl Fn(&str) -> String) -> String {
    let sym = symbol(ir);
    key_gen_ir::edit(ir, &sym, needle, f)
}

fn replace_once(ir: &str, from: &str, to: &str) -> String {
    edit_fn(ir, from, |line| {
        assert!(line.contains(from), "expected `{from}` in `{line}`");
        line.replacen(from, to, 1)
    })
}

fn edit_body_text(ir: &str, from: &str, to: &str) -> String {
    let sym = symbol(ir);
    let def = format!("@{sym}(");
    let mut out = String::with_capacity(ir.len() + 64);
    let mut in_fn = false;
    let mut body = String::new();
    for line in ir.split_inclusive('\n') {
        if !in_fn && line.starts_with("define ") && line.contains(&def) {
            in_fn = true;
            body.push_str(line);
        } else if in_fn {
            body.push_str(line);
            if line.trim_end() == "}" {
                assert!(body.contains(from), "expected `{from}` in {sym}");
                out.push_str(&body.replacen(from, to, 1));
                body.clear();
                in_fn = false;
            }
        } else {
            out.push_str(line);
        }
    }
    assert!(!in_fn, "unterminated function {sym}");
    out
}

/// Real-IR near misses on untouched `deflate::dist_index`: 10 refused by both
/// readers by name, and 1 out-of-bounds phi entry refused by the lifter and
/// refuted by Z3.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let cut = key_gen_ir::slice(ir, &[&symbol(ir)]);
    let ir = cut.as_str();
    let empty = ir
        .lines()
        .find_map(|l| l.strip_suffix(" = !{}"))
        .expect("the empty metadata node");
    vec![
        NearMiss {
            what: "unsupported switch width i64",
            ir: replace_once(
                ir,
                "switch i16 %0, label %bb8.i.fold.split [",
                "switch i64 %0, label %bb8.i.fold.split [",
            ),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        NearMiss {
            what: "switch case width mismatch (i32 inside switch i16)",
            ir: replace_once(ir, "    i16 2, label %bb4", "    i32 2, label %bb4"),
            lifter: "a switch case of another type than its switch",
            checker: Some("a switch case of another type than its switch"),
        },
        NearMiss {
            what: "duplicate switch case constant",
            ir: replace_once(ir, "    i16 0, label %bb2.i", "    i16 2, label %bb2.i"),
            lifter: "a switch with a duplicate case value",
            checker: Some("a switch with a duplicate case value"),
        },
        NearMiss {
            what: "out-of-range i16 switch case constant (32768)",
            ir: replace_once(ir, "    i16 2, label %bb4", "    i16 32768, label %bb4"),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        NearMiss {
            what: "unclosed switch (missing closing bracket line)",
            ir: edit_body_text(
                ir,
                "    i16 0, label %bb2.i\n  ]\n",
                "    i16 0, label %bb2.i\n",
            ),
            lifter: "a body's end that is not `}` alone",
            checker: Some("a body's end that is not `}` alone"),
        },
        NearMiss {
            what: "stray switch case outside switch block",
            ir: edit_body_text(
                ir,
                "bb8.i.fold.split:                                 ; preds = %bb6.i.28\n  br label %bb4",
                "bb8.i.fold.split:                                 ; preds = %bb6.i.28\n    i16 2, label %bb4\n  br label %bb4",
            ),
            lifter: "a switch case or close outside a switch",
            checker: Some("a switch case or close outside a switch"),
        },
        NearMiss {
            what: "switch case targeting function entry block",
            ir: replace_once(ir, "    i16 0, label %bb2.i", "    i16 0, label %start"),
            lifter: "a block's entry is targeted by a branch",
            checker: Some("a block's entry is targeted by a branch"),
        },
        NearMiss {
            what: "switch case printed with two spaces instead of four",
            ir: replace_once(ir, "    i16 2, label %bb4", "  i16 2, label %bb4"),
            lifter: "a line not as LLVM prints its tokens",
            checker: Some("a line not as LLVM prints its tokens"),
        },
        NearMiss {
            what: "non-local switch condition constant",
            ir: replace_once(
                ir,
                "switch i16 %0, label %bb8.i.fold.split [",
                "switch i16 2, label %bb8.i.fold.split [",
            ),
            lifter: "a line of no allowed shape",
            checker: Some("a line of no allowed shape"),
        },
        NearMiss {
            what: "reserved %sw.* local name in function with switch",
            ir: edit_body_text(
                &edit_body_text(ir, "%_0.i = zext", "%sw.0.0 = zext"),
                "i32 %_0.i, 1",
                "i32 %sw.0.0, 1",
            ),
            lifter: "a name `%sw.*` the switch rewrite would make",
            checker: Some("a name `%sw.*` the switch rewrite would make"),
        },
        NearMiss {
            what: "debug record inside switch cases",
            ir: edit_body_text(
                ir,
                "    i16 2, label %bb4\n",
                "    #dbg_value(i16 %0, !1, !DIExpression(), !1)\n    i16 2, label %bb4\n",
            ),
            lifter: "an unclosed or malformed switch",
            checker: Some("an unclosed or malformed switch"),
        },
        NearMiss {
            what: "metadata !prof attached to switch case",
            ir: replace_once(
                ir,
                "    i16 2, label %bb4",
                &format!("    i16 2, label %bb4, !prof {empty}"),
            ),
            lifter: "invalid `!prof` metadata",
            checker: Some("invalid `!prof` metadata"),
        },
        NearMiss {
            what: "out-of-bounds phi constant 30 into 30-entry DIST_BASE table",
            ir: replace_once(ir, "[ 29, %start ]", "[ 30, %start ]"),
            lifter: "below the 30 words from there",
            checker: None,
        },
    ]
}

/// Valid-IR semantic mutants on `deflate::dist_index` that read and lift
/// cleanly, for Z3 equivalence refutation.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let cut = key_gen_ir::slice(ir, &[&symbol(ir)]);
    let ir = cut.as_str();
    vec![
        Mutant {
            what: "switch case constant 2 mutated to 3",
            ir: replace_once(ir, "    i16 2, label %bb4", "    i16 3, label %bb4"),
        },
        Mutant {
            what: "switch case 2 redirected to default bb8.i.fold.split",
            ir: edit_body_text(
                &replace_once(
                    ir,
                    "    i16 2, label %bb4",
                    "    i16 2, label %bb8.i.fold.split",
                ),
                "[ 1, %bb6.i.28 ], ",
                "",
            ),
        },
        Mutant {
            what: "phi index on switch edge bb6.i.28 mutated from 1 to 2",
            ir: replace_once(ir, "[ 1, %bb6.i.28 ]", "[ 2, %bb6.i.28 ]"),
        },
    ]
}
