#![doc = "Negative and nominal-typing checks for unit-enum contracts."]

use crate::contract_enums::{clause, errors, read, rejects};
use recant_ast::diag::Code;

#[test]
fn contract_enums_reject_other_types_and_operators() {
    for (side, cond, says) in [
        (
            "requires",
            "mv == Other::X",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "Other::X == mv",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "mv == 1",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "requires",
            "1 == mv",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        ("requires", "mv == x", "cannot compare enum `Mode`"),
        ("requires", "mv == M.1", "cannot compare enum `Mode`"),
        ("requires", "mv == mv.tag", "cannot compare enum `Mode`"),
        ("requires", "s.mode == 1", "cannot compare enum `Mode`"),
        (
            "requires",
            "s.inner.mode == x",
            "cannot compare enum `Mode`",
        ),
        ("requires", "mv < Mode::B", "support only `==` and `!=`"),
        ("requires", "mv <= Mode::B", "support only `==` and `!=`"),
        ("requires", "mv > mv2", "support only `==` and `!=`"),
        ("requires", "mv + 1 == 2", "support only `==` and `!=`"),
        ("requires", "mv ^ mv2 == 0", "support only `==` and `!=`"),
        ("requires", "mv && x < 3", "support only `==` and `!=`"),
        ("requires", "s.mode < Mode::B", "support only `==` and `!=`"),
        ("requires", "-mv == 0", "expected a scalar value"),
        ("requires", "~mv == 0", "expected a scalar value"),
        ("requires", "!mv", "expected a scalar value"),
        ("ensures", "old(mv) == 1", "cannot compare enum `Mode`"),
        (
            "ensures",
            "old(mv) == Other::X",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        ("ensures", "old(mv) + 1 == 2", "support only `==` and `!=`"),
        ("ensures", "old(mv) < Mode::B", "support only `==` and `!=`"),
        ("ensures", "old(s.mode) == 1", "cannot compare enum `Mode`"),
        ("ensures", "old(mv) < mv", "support only `==` and `!=`"),
    ] {
        rejects(
            &format!("fn f() {side} {cond} {{}}"),
            Code::TypeMismatch,
            says,
        );
    }
}

#[test]
fn contract_enums_reject_bare_clauses_and_measures() {
    let says = "expected a scalar value, found enum `Mode`";
    for proc in [
        "fn f() requires mv {}",
        "fn f() requires (mv) {}",
        "fn f() requires s.mode {}",
        "fn f() requires s.inner.mode {}",
        "fn f() ensures old(mv) {}",
        "fn f() ensures old(s.mode) {}",
        "fn f(e: &Mode) requires e {}",
    ] {
        rejects(proc, Code::TypeMismatch, says);
    }
    for measure in ["mv", "old(mv)", "s.mode"] {
        rejects(
            &format!(
                "acc: u32\nfn run() {{\n  local i: u32 = 0 {{\n    from i == 0 decreases {measure} {{ acc += 1 }} loop {{ i += 1 }} until i == 3\n  }} delocal i = 3\n}}"
            ),
            Code::TypeMismatch,
            says,
        );
    }
}

#[test]
fn contract_enums_keep_nominal_rules_in_wide_contracts() {
    for (side, cond, says) in [
        ("requires", "mv == w64", "cannot compare enum `Mode`"),
        ("requires", "w64 == mv", "cannot compare enum `Mode`"),
        ("requires", "mv == i64v", "cannot compare enum `Mode`"),
        ("requires", "mv == BIG", "cannot compare enum `Mode`"),
        ("requires", "mv == 5000000000", "cannot compare enum `Mode`"),
        (
            "requires",
            "mv == 1 && w64 < 9",
            "cannot compare enum `Mode`",
        ),
        (
            "requires",
            "mv == Other::X && w64 < 9",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires",
            "mv < Mode::B && w64 < 9",
            "support only `==` and `!=`",
        ),
        ("requires", "mv && w64 < 9", "support only `==` and `!=`"),
        ("requires", "w64 < 9 && !mv", "expected a scalar value"),
        ("ensures", "old(mv) == w64", "cannot compare enum `Mode`"),
        (
            "ensures",
            "old(mv) < mv && w64 < 9",
            "support only `==` and `!=`",
        ),
        (
            "ensures",
            "old(mv) == 1 && w64 == old(w64)",
            "cannot compare enum `Mode`",
        ),
    ] {
        rejects(
            &format!("fn f() {side} {cond} {{}}"),
            Code::TypeMismatch,
            says,
        );
    }
    for (side, wide, narrow) in [
        (
            "requires",
            "mv == Mode::A && w64 < 9",
            "mv.tag == 0 && w64 < 9",
        ),
        ("requires", "mv == M.0 && w64 < 9", "mv.tag == 1 && w64 < 9"),
        (
            "requires",
            "s.mode == mv2 && w64 < BIG",
            "s.mode.tag == mv2.tag && w64 < BIG",
        ),
        (
            "ensures",
            "mv == old(mv) && w64 == old(w64)",
            "mv.tag == old(mv.tag) && w64 == old(w64)",
        ),
        (
            "ensures",
            "old(mv) != Mode::B && w64 == old(w64)",
            "old(mv.tag) != 1 && w64 == old(w64)",
        ),
    ] {
        assert_eq!(
            clause(&format!("fn f() {side} {wide} {{}}")),
            clause(&format!("fn f() {side} {narrow} {{}}")),
            "{wide}"
        );
    }
}

#[test]
fn contract_enums_keep_tagged_enums_rejected() {
    for proc in [
        "fn f() requires tagged_v == Tagged::Off {}",
        "fn f() requires Tagged::Off == tagged_v {}",
        "fn f() requires tagged_v == tagged_v {}",
        "fn f() requires tagged_v == mv {}",
        "fn f() requires tagged_v {}",
        "fn f() ensures old(tagged_v) == Tagged::Off {}",
        "fn f() ensures tagged_v == old(tagged_v) {}",
        "fn f() requires s.tagged == Tagged::Off {}",
        "fn f() ensures old(s.tagged) == Tagged::Off {}",
        "fn f() requires tagged_v == Tagged::Off && w64 < 9 {}",
        "fn f(t: &Tagged) requires t == Tagged::Off {}",
        "fn f() requires s == s {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors
                .iter()
                .any(|e| matches!(e.code, Code::StructKind | Code::TypeMismatch)),
            "{proc}\n{errors:?}"
        );
    }
    read("fn f() requires tagged_v.tag == Tagged::Off ensures old(tagged_v.tag) == 0 {}");
}

#[test]
fn contract_enums_keep_old_placement_and_scope_rules() {
    for proc in [
        "fn f() requires old(mv) == Mode::A {}",
        "fn f() requires mv == old(mv) {}",
        "fn f() requires old(s.mode) == Mode::A {}",
        "fn f() requires old(mv) == Mode::A && w64 < 9 {}",
    ] {
        rejects(proc, Code::MisplacedOld, "`old` in a `requires` clause");
    }
    rejects(
        "fn f() ensures old(M.0) == mv {}",
        Code::MisplacedOld,
        "`old` of a `const`",
    );
    for proc in [
        "fn f(v: &mut u32) requires mv == Mode::A {}",
        "fn f(v: &mut u32) ensures old(mv) == Mode::A {}",
        "fn f(v: &mut u32) ensures mv == old(mv) {}",
        "fn f(v: &mut u32) requires s.mode == Mode::A {}",
        "fn f(v: &mut u32) ensures s.inner.mode == old(s.inner.mode) {}",
        "fn f(e: &Mode) requires e == mv {}",
        "fn f(v: &mut u64) requires mv == Mode::A && v < 9 {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors
                .iter()
                .all(|e| e.code == Code::ContractScope && e.message.contains("declared word")),
            "{proc}\n{errors:?}"
        );
    }
    rejects(
        "fn f() requires nope == Mode::A {}",
        Code::ContractScope,
        "`nope` is neither a parameter",
    );
    rejects(
        "fn f() ensures old(nope) == Mode::A {}",
        Code::ContractScope,
        "`nope` is neither a parameter",
    );
}
