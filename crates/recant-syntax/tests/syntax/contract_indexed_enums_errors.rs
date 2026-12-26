#![doc = "Negative, shadowing, and mutating-with checks for indexed unit-enum contracts."]

use crate::contract_indexed_enums::{body, clean, errors, read, refused, rejects, uncompute};
use recant_ast::diag::Code;
use recant_syntax::contracts::parse;

#[test]
fn indexed_enum_contracts_reject_other_types_operators_and_bare_clauses() {
    let other = "cannot compare enum `Mode` with enum `Other`";
    let scalar = "cannot compare enum `Mode` with a value that is not a `Mode`";
    let operator = "enum `Mode` values support only `==` and `!=`";
    let bare = "expected a scalar value, found enum `Mode`";
    for (side, cond, says) in [
        ("requires", "modes[i] == Other::X", other),
        ("requires", "Other::X == modes[i]", other),
        ("requires", "modes[i] == 1", scalar),
        ("requires", "modes[i] == w64", scalar),
        ("requires", "w64 == modes[i]", scalar),
        ("requires", "modes[i] == i", scalar),
        ("requires", "modes[i] == a[i]", scalar),
        ("requires", "modes[i] < Mode::B", operator),
        ("requires", "modes[i] + 1 == 2", operator),
        ("requires", "cfgs[i].mode == 1", scalar),
        ("requires", "cfgs[i].inner.mode < Mode::B", operator),
        ("ensures", "old(modes[i]) == 1", scalar),
        ("ensures", "old(modes[i]) == Other::X", other),
        ("ensures", "old(cfgs[i].inner.mode) + 1 == 2", operator),
        ("requires", "modes[i]", bare),
        ("requires", "cfgs[i].mode", bare),
        ("ensures", "old(modes[i])", bare),
        ("requires", "w64 == 1 && modes[i] == 1", scalar),
        ("requires", "w64 == 1 && modes[i] == Other::X", other),
        ("requires", "w64 == 1 && modes[i] < Mode::B", operator),
        ("ensures", "w64 == old(w64) && old(modes[i]) == 1", scalar),
        ("requires", "modes[mv] == Mode::B", bare),
        ("requires", "a[mv] == 1", bare),
        ("requires", "a[modes[i]] == 1", bare),
    ] {
        rejects(
            &format!("fn f() {side} {cond} {{}}"),
            Code::TypeMismatch,
            says,
        );
    }
    let source = body(
        "local k: u32 = 3 { from k == 3 decreases modes[k] { out += 1 } loop { k -= 1 } until k == 0 } delocal k = 0",
    );
    let errors = parse(&source).expect_err(&source);
    clean(&errors, &source);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::TypeMismatch && e.message.contains(bare)),
        "{errors:?}"
    );
}

#[test]
fn indexed_enum_contracts_keep_tagged_arrays_scalars_and_scope() {
    for proc in [
        "fn f() requires tagged[i] == Tagged::Off {}",
        "fn f() requires Tagged::Off == tagged[i] {}",
        "fn f() ensures old(tagged[i]) == Tagged::Off {}",
        "fn f() requires cfgs[i].tagged == Tagged::Off {}",
        "fn f() requires tagged[i] == Tagged::Off && w64 < 9 {}",
        "fn f() requires tagged[i] {}",
    ] {
        let errors = errors(proc);
        assert!(!errors.is_empty(), "{proc}");
        assert!(
            errors
                .iter()
                .all(|e| !e.message.contains("enum `Tagged` values")),
            "{proc}\n{errors:?}"
        );
    }
    read("fn f() requires tagged[i].tag == Tagged::Off ensures old(tagged[i].tag) == 0 {}");
    read("fn f() requires a[i] == 1 && pts[i].x == 1 && modes[i].tag == 1 {}");
    read("fn f() ensures a[i] == old(a[i]) && pts[i].y == old(pts[i].y) {}");
    read("fn f() requires modes[i].tag == Mode::B && cfgs[i].mode.tag < 2 {}");
    for proc in [
        "fn f(e: &Mode) requires e == modes[0] {}",
        "fn f(e: &Mode) ensures e == old(modes[0]) {}",
        "fn f(e: &Mode) requires e == cfgs[0].mode {}",
        "fn f(e: &Mode) requires e == cfgs[0].inner.mode {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors.iter().all(|e| e.code == Code::ContractScope),
            "{proc}\n{errors:?}"
        );
        assert_eq!(errors.len(), 1, "{proc}\n{errors:?}");
    }
}

#[test]
fn parameters_that_shadow_a_global_enum_report_only_the_shadow() {
    for proc in [
        "fn f(mv: &mut u32) requires mv == 1 { mv += 1 }",
        "fn f(mv: &mut u32) requires mv == 1 ensures mv == old(mv) + 1 { mv += 1 }",
        "fn f(modes: &mut u32) requires modes == 1 { modes += 1 }",
        "fn f(modes: &[u32; 4]) requires modes[0] == 1 {}",
        "fn f(mv: &[u32; 4]) requires mv[0] == 1 {}",
    ] {
        let errors = errors(proc);
        assert!(
            errors.iter().all(|e| e.code == Code::Shadow),
            "{proc}\n{errors:?}"
        );
        assert!(!errors.is_empty(), "{proc}");
    }
    read(
        "fn f(e: &mut Mode) requires e == Mode::A ensures e == Mode::B { retag e: Mode::A -> Mode::B }",
    );
}

#[test]
fn mutating_indexed_match_in_a_with_body_is_refused() {
    for text in [
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { v += 1 }, Tagged::Off => {} } }",
        "with { let s: [Tagged; 4] = tagged } do { if let Tagged::On(v) = s[i] { v += 1 } }",
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { cant bump(&mut v) }, Tagged::Off => {} } }",
        "with { let s: [Tagged; 4] = tagged } do { if let Tagged::On(v) = s[i] { recant bump(&mut v) } }",
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { v <=> out }, Tagged::Off => {} } }",
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { out += v }, Tagged::Off => {} }; match s[j] { Tagged::On(u) => { u += 1 }, Tagged::Off => {} } }",
        "with { let s: [Tagged; 4] = tagged } do { cant mutate(&mut s, &i) }",
    ] {
        uncompute(text, "local `s.p0`");
    }
    uncompute(
        "with { let s: [Tagged; 4] = tagged } do { retag s[i]: Tagged::Off -> Tagged::On }",
        "local `s.tag`",
    );
    uncompute(
        "with { let s: [Cell; 4] = cells } do { cant write_cell(&mut s[i]) }",
        "local `s.x`",
    );
    for text in [
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { i += 1 }, Tagged::Off => {} } }",
        "with { let s: [Tagged; 4] = tagged } do { if let Tagged::On(v) = s[i] { i += v } }",
    ] {
        let errors = refused(text);
        assert!(
            errors.iter().any(|e| e.code == Code::SelfUpdate),
            "{text}: {errors:?}"
        );
        uncompute(text, "local `s.tag`");
    }
    let bound = "with { let s: [Tagged; 4] = tagged; let k = i } do { match s[k] { Tagged::On(v) => { k += 1 }, Tagged::Off => {} } }";
    uncompute(bound, "`let` temporary `k`");
    uncompute(bound, "local `s.tag`");
    let nested = refused(
        "with { let s: [Tagged; 4] = tagged } do { match s[i] { Tagged::On(v) => { match s[j] { Tagged::On(u) => { out += u }, Tagged::Off => {} } }, Tagged::Off => {} } }",
    );
    assert!(
        nested.iter().any(|e| e.code == Code::BorrowConflict),
        "{nested:?}"
    );
}
