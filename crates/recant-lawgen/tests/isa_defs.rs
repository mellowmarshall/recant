//! The committed definition laws of the PISA-T specification are the
//! generator's output for the committed specification (real files of the
//! repo, not fixtures).

const ISA: &str = include_str!("../../../spec/isa/isa.bend");
const DEFS: &str = include_str!("../../../spec/isa/DEFS.bend");
const DEFS_PROOF: &str = include_str!("../../../spec/isa/DEFS_PROOF.bend");

#[test]
fn isa_definition_laws_are_fresh() {
    let g = recant_lawgen::generate(ISA, "I", "Defs", &["main"]).expect("isa.bend generates");
    assert!(
        DEFS.ends_with(&g.laws),
        "spec/isa/DEFS.bend is stale: run scripts/generate/all.sh"
    );
    assert!(
        DEFS_PROOF.ends_with(&g.proofs),
        "spec/isa/DEFS_PROOF.bend is stale: run scripts/generate/all.sh"
    );
    // one law per definition except `main`
    let defs = ISA
        .lines()
        .filter(|l| l.starts_with("def ") && !l.starts_with("def main("))
        .count();
    assert_eq!(g.count, defs);
    assert_eq!(DEFS.matches("\nlaw ").count(), defs);
}

/// Every case of a match tree becomes one equation: `nonzero` has two cases,
/// with the Word pattern fields typed from the matched size.
#[test]
fn match_cases_become_equations() {
    let g = recant_lawgen::generate(ISA, "I", "Defs", &["main"]).expect("isa.bend generates");
    let i = g.laws.find("law nonzero_def:").expect("nonzero law");
    let law = &g.laws[i..g.laws[i..].find("\n\n").map_or(g.laws.len(), |j| i + j)];
    assert!(law.contains("for +t_1: Word(p_1)"));
    assert!(law.contains("{I.nonzero(0n, WNil{}) == False{} : Bool}"));
    assert!(law.contains(
        "{I.nonzero(1n+p_1, WCon{b_1, t_1}) == Bool.or(b_1, I.nonzero(p_1, t_1)) : Bool}"
    ));
}

/// The generator refuses, instead of writing a broken or empty law: a
/// comment inside a body, and a pattern field that shadows a parameter
/// (which would merge two variables into a law that proves but pins
/// nothing). Each case edits one real definition of isa.bend.
#[test]
fn unsupported_syntax_is_an_error() {
    let commented = ISA.replacen(
        "    case WNil0{}:\n      0n\n",
        "    case WNil0{}:\n      # zero\n      0n\n",
        1,
    );
    assert_ne!(
        commented, ISA,
        "the len definition is where the test expects it"
    );
    let e =
        recant_lawgen::generate(&commented, "I", "Defs", &["main"]).expect_err("comment in a body");
    assert!(
        e.starts_with("len: comments inside a definition body"),
        "{e}"
    );
    // get(s, i): rename the field t of WCons{h, t} to i, the parameter
    let shadowed = ISA.replacen("    case WCons{h, t}:\n      match i:\n        case 0n:\n          h\n        case 1n+p:\n          get(t, p)",
        "    case WCons{h, i}:\n      match i:\n        case 0n:\n          h\n        case 1n+p:\n          get(i, p)", 1);
    assert_ne!(
        shadowed, ISA,
        "the get definition is where the test expects it"
    );
    let e = recant_lawgen::generate(&shadowed, "I", "Defs", &["main"]).expect_err("shadowing");
    assert!(
        e.starts_with("get: the pattern field i shadows a name in scope"),
        "{e}"
    );
    // Pattern field shadowing the scrutinee itself (`match s: case WCons{h, s}:`)
    let self_shadowed = ISA.replacen(
        "    case WCons{h, t}:\n      match i:\n        case 0n:\n          h\n        case 1n+p:\n          get(t, p)",
        "    case WCons{h, s}:\n      match i:\n        case 0n:\n          h\n        case 1n+p:\n          get(s, p)",
        1,
    );
    assert_ne!(self_shadowed, ISA);
    let e = recant_lawgen::generate(&self_shadowed, "I", "Defs", &["main"])
        .expect_err("scrutinee shadowing");
    assert!(
        e.starts_with("get: the pattern field s shadows a name in scope"),
        "{e}"
    );
    // Nested match field shadowing an outer scrutinee (`n` bound by outer `match n: case 1n+p:`)
    let nested_shadow = ISA.replacen(
        "        case WCon{b, t}:\n          Bool.or(b, nonzero(p, t))",
        "        case WCon{n, t}:\n          Bool.or(n, nonzero(p, t))",
        1,
    );
    assert_ne!(nested_shadow, ISA);
    let e = recant_lawgen::generate(&nested_shadow, "I", "Defs", &["main"])
        .expect_err("nested scrutinee shadowing");
    assert!(
        e.starts_with("nonzero: the pattern field n shadows a name in scope"),
        "{e}"
    );
    // Unsupported nested/literal constructor field patterns must be refused
    for (pat, bad) in [
        ("WCon{False{}, t}", "False{}"),
        ("WCon{WCon{a, b}, t}", "WCon{a, b}"),
    ] {
        let nested_ctor = ISA.replacen(
            "        case WCon{b, t}:",
            &format!("        case {pat}:"),
            1,
        );
        assert_ne!(nested_ctor, ISA);
        let e = recant_lawgen::generate(&nested_ctor, "I", "Defs", &["main"])
            .expect_err("non-identifier pattern field");
        assert!(
            e.contains("unsupported pattern field") && e.contains(bad),
            "{e}"
        );
    }
}

#[test]
fn crlf_isa_matches_lf_output() {
    let lf = recant_lawgen::generate(ISA, "I", "Defs", &["main"]);
    let lf = lf.expect("lf isa");
    let crlf_src = ISA.replace('\n', "\r\n");
    let crlf = recant_lawgen::generate(&crlf_src, "I", "Defs", &["main"]);
    let crlf = crlf.expect("crlf isa");
    assert_eq!(crlf, lf);
}

#[test]
fn malformed_isa_edits_return_err_without_panicking() {
    let unterminated = format!("{ISA}\ndef dangling(+x: Nat) -> Nat");
    let res = recant_lawgen::generate(&unterminated, "I", "Defs", &["main"]);
    let err = res.expect_err("unterminated def header");
    assert!(err.contains("unterminated def header"), "{err}");

    let bad_field = ISA.replacen("head: Word(32n)", "head", 1);
    assert_ne!(bad_field, ISA);
    let res = recant_lawgen::generate(&bad_field, "I", "Defs", &["main"]);
    let err = res.expect_err("missing field type");
    assert!(err.contains("field without a type"), "{err}");

    let old = "def lit(+x: U32) -> Word(32n):";
    let no_params = ISA.replacen(old, "def lit -> Word(32n):", 1);
    assert_ne!(no_params, ISA);
    let res = recant_lawgen::generate(&no_params, "I", "Defs", &["main"]);
    let err = res.expect_err("missing parameter list");
    assert!(err.contains("no parameter list"), "{err}");

    let old = "def rotr1(+w: Word(32n)) -> Word(32n):";
    let new = "def rotr1(+p: Nat, +w: Word(0n+p)) -> Word(32n):";
    let zero_plus = ISA.replacen(old, new, 1);
    assert_ne!(zero_plus, ISA);
    let res = recant_lawgen::generate(&zero_plus, "I", "Defs", &["main"]);
    let err = res.expect_err("0n+p predecessor");
    assert!(err.contains("no predecessor"), "{err}");

    let old = "  match x:\n    case U32{w}:\n      w\n";
    let empty_match = ISA.replacen(old, "  match x:\n", 1);
    assert_ne!(empty_match, ISA);
    let res = recant_lawgen::generate(&empty_match, "I", "Defs", &["main"]);
    let err = res.expect_err("match without cases");
    assert!(err.contains("match without cases"), "{err}");

    let old = "    case 0n 1n+q:\n";
    let tabbed = ISA.replacen(old, "    case 0n\t1n+q:\n", 1);
    assert_ne!(tabbed, ISA);
    let base = recant_lawgen::generate(ISA, "I", "Defs", &["main"]);
    let got = recant_lawgen::generate(&tabbed, "I", "Defs", &["main"]);
    assert_eq!(got.expect("tabbed case"), base.expect("lf isa"));
}
