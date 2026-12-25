#![doc = "Contract constant error cases, old restrictions, and statement form checks."]

use crate::contract_consts::{clause, read, rejects, source};
use recant_ast::diag::Code;
use recant_syntax::contracts::parse;

#[test]
fn contract_consts_reject_bad_indices_shapes_and_calls() {
    for bound in [
        "TABLE[99]",
        "TABLE[4]",
        "MAT[2][0]",
        "MAT[0][2]",
        "CFG.weights[3]",
        "ROWS[2].val",
    ] {
        let source = source(&format!("fn f(v: &u32) requires v < {bound} {{}}"));
        let errors = parse(&source).expect_err(&source);
        assert!(
            errors.iter().any(|e| e.message.contains("out of bounds")),
            "{source}\n{errors:?}"
        );
    }
    rejects(
        "fn f(v: &u64) requires v < WIDE_TBL[2] {}",
        Code::ArraySize,
        "out of bounds",
    );
    for (bound, found) in [
        ("CFG", "a constant record or tuple"),
        ("CFG.inner", "a constant record or tuple"),
        ("BOUNDS", "a constant record or tuple"),
        ("TABLE", "a constant array"),
        ("MAT[0]", "a constant array"),
        ("ROWS[0]", "a constant record or tuple"),
        ("CFG.weights", "a constant array"),
    ] {
        rejects(
            &format!("fn f(v: &u32) requires v == {bound} {{}}"),
            Code::InvalidConst,
            found,
        );
    }
    rejects(
        "fn f(v: &u64) requires v == CFG {}",
        Code::InvalidConst,
        "a constant record or tuple",
    );
    for bound in ["CFG.nope", "BOUNDS.7", "ROWS[0].nope"] {
        rejects(
            &format!("fn f(v: &u32) requires v < {bound} {{}}"),
            Code::InvalidConst,
            "unknown constant field",
        );
    }
    for bound in [
        "TABLE[i]",
        "MAT[i][0]",
        "ROWS[i].val",
        "CFG.weights[i]",
        "limit(i)",
        "TROWS[i].1[0]",
    ] {
        rejects(
            &format!("fn f(v: &u32, i: &u32) requires v < {bound} {{}}"),
            Code::InvalidConst,
            "closed constant expression",
        );
    }
    rejects(
        "fn f(v: &u64, i: &u32) requires v < WIDE_TBL[i] {}",
        Code::InvalidConst,
        "closed constant expression",
    );
    rejects(
        "fn f(v: &u32) requires v < bad(0) {}",
        Code::InvalidConst,
        "division or remainder by zero",
    );
    rejects(
        "fn f(v: &u32) requires v < limit(1, 2) {}",
        Code::InvalidConst,
        "",
    );
}

#[test]
fn contract_consts_keep_old_restrictions() {
    for inner in ["CFG.limit", "BOUNDS.0", "TABLE[0]", "ROWS[0].val", "CFG"] {
        rejects(
            &format!("fn f(v: &u32) ensures v <= old({inner}) {{}}"),
            Code::MisplacedOld,
            "`old` of a `const`",
        );
    }
    rejects(
        "fn f(v: &u64) ensures v <= old(CFG.big) {}",
        Code::MisplacedOld,
        "`old` of a `const`",
    );
    rejects(
        "fn f(v: &u32) requires old(v) <= CFG.limit {}",
        Code::MisplacedOld,
        "`old` in a `requires` clause",
    );
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(limit(4)) {}")).is_err());
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(u32::MAX) {}")).is_err());
    assert!(parse(&source("fn f(v: &u32) ensures v <= old(v + CFG.limit) {}")).is_err());
    read("fn f(v: &mut u32) requires v < CFG.limit ensures v == old(v) + BOUNDS.0 { v += 1 }");
}

#[test]
fn contract_consts_respect_parameters_and_statement_forms() {
    let term = clause("struct Box { limit: u32 }\nfn f(v: &u32, c: &Box) requires v <= c.limit {}");
    assert!(
        format!("{term:?}").contains("c.limit") || format!("{term:?}").matches("Var").count() == 2,
        "{term:?}"
    );
    rejects(
        "fn f(v: &u32) requires v = CFG.limit {}",
        Code::ContractEffect,
        "write `x == e`",
    );
    rejects(
        "fn f(v: &u32) requires v <= NOPE.limit {}",
        Code::ContractScope,
        "NOPE",
    );
}
