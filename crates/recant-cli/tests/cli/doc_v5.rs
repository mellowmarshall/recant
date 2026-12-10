#![doc = "`recant doc` v5 (#1659): `compile_fail(CODE)` doc-tests, `recant.toml` `[energy].params` discovery, and `const assert` owners, against the real `recant` binary."]

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const SEC1: &str = "edition \"2027\"\nsecret k: u32\np: u32\nfn main() { if k == 1 { p += 1 } }\n// run: [1, 0] -> [1, 1]";
const SEC14: &str = "edition \"2027\"\nsecret k: u32\np: u32\nfn main() { if k == 1 { p += k } }";
const WF: &str = "edition \"2027\"\nfn main() { y += 1 }";
const CLEAN: &str = "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n// run: [1] -> [2]";

const CASES: &[(&str, &str, &str)] = &[
    ("code_ok", "recant,compile_fail(R-SEC-001)", SEC1),
    ("code_wrong", "recant,compile_fail(R-SEC-001)", WF),
    ("code_clean", "rc compile_fail(R-SEC-001)", CLEAN),
    (
        "multi_ok",
        "recant,compile_fail(R-SEC-001, R-SEC-004)",
        SEC14,
    ),
    (
        "repeat_ok",
        "recant,compile_fail(R-SEC-001),compile_fail(R-SEC-004)",
        SEC14,
    ),
    (
        "multi_missing",
        "recant,compile_fail(R-SEC-001, R-SEC-004)",
        SEC1,
    ),
    ("bare_ok", "recant,compile_fail", WF),
    (
        "bare_and_code",
        "recant,compile_fail,compile_fail(R-SEC-004)",
        SEC1,
    ),
    ("ignored", "recant,ignore,compile_fail(R-SEC-999)", SEC1),
    ("unknown", "recant,compile_fail(R-SEC-999)", SEC1),
    ("empty", "recant,compile_fail()", SEC1),
    ("unclosed", "recant,compile_fail(R-SEC-001", SEC1),
    ("trailing_comma", "recant,compile_fail(R-SEC-001,)", SEC1),
    ("equals", "recant,compile_fail=R-SEC-001", SEC1),
];

const FAILURES: &[(&str, &str)] = &[
    (
        "code_wrong",
        "compile_fail expected R-SEC-001 but the check reported R-WF-003:",
    ),
    (
        "code_clean",
        "a `compile_fail(R-SEC-001)` block checked without error",
    ),
    (
        "multi_missing",
        "compile_fail expected R-SEC-004 but the check reported R-SEC-001:",
    ),
    (
        "bare_and_code",
        "compile_fail expected R-SEC-004 but the check reported R-SEC-001:",
    ),
    (
        "unknown",
        "unknown diagnostic code `R-SEC-999` in `compile_fail(R-SEC-999)`",
    ),
    (
        "empty",
        "malformed doc-test modifier `compile_fail()`: write `compile_fail` or `compile_fail(CODE, ...)`",
    ),
    (
        "unclosed",
        "malformed doc-test modifier `compile_fail(R-SEC-001`",
    ),
    (
        "trailing_comma",
        "malformed doc-test modifier `compile_fail(R-SEC-001,)`",
    ),
    (
        "equals",
        "malformed doc-test modifier `compile_fail=R-SEC-001`",
    ),
];

const ASSERTS: &str = r#"//! Asserts.
edition "2027"
/// Holds; see [`Missing`].
///
/// ```recant
/// edition "2027"
/// fn main() { y += 1 }
/// ```
const assert 1 < 2
const assert 2 < 3
/// Next.
fn next() {}
"#;

const ASSERTS_OK: &str = "//! Asserts.\nedition \"2027\"\n/// Holds.\nconst assert 1 < 2\nconst assert 2 < 3\n/// Next.\nfn next() {}\n";

const MODULE: &str = "//! M.\nedition \"2027\"\n/// X.\nx: u32\n/// Main.\nfn main() { x += 1 }\n";

fn cases() -> String {
    let mut s = String::from("//! Cases.\nedition \"2027\"\n");
    for (name, info, body) in CASES {
        s.push_str(&format!("/// Case.\n///\n/// ```{info}\n"));
        for l in body.lines() {
            s.push_str(&format!("/// {l}\n"));
        }
        s.push_str(&format!("/// ```\nfn {name}() {{}}\n"));
    }
    s
}

fn tree(tag: &str, files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new(tag);
    for (rel, src) in files {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, src).unwrap();
    }
    dir
}

fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "missing {p:?} in:\n{text}");
    }
}

fn lacks(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(!text.contains(p), "unexpected {p:?} in:\n{text}");
    }
}

fn on(dir: &Path, args: &[&str]) -> Ran {
    let mut all = args.to_vec();
    all.push(dir.to_str().unwrap());
    recant(&all)
}

fn params(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../recant-energy/params/{name}")),
    )
    .unwrap()
}

#[test]
fn doc_v5_compile_fail_codes_under_doc_test() {
    let src = cases();
    let dir = tree("doc-v5-codes", &[("cases.rc", &src)]);
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["14 doc-tests: 4 passed, 9 failed, 1 ignored"]);
    for (name, reason) in FAILURES {
        has(&r.out, &[&format!("(fn {name}): {reason}")]);
    }
    for name in ["code_ok", "multi_ok", "repeat_ok", "bare_ok", "ignored"] {
        lacks(&r.out, &[&format!("(fn {name})")]);
    }
    let r = on(dir.path(), &["doc", "--test", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"doctests\":{\"total\":14,\"passed\":4,\"failed\":9,\"ignored\":1,",
            "\"item\":\"fn code_wrong\",\"reason\":\"compile_fail expected R-SEC-001 but the check reported R-WF-003:\\n",
            "\"item\":\"fn unknown\",\"reason\":\"unknown diagnostic code `R-SEC-999` in `compile_fail(R-SEC-999)`\"",
        ],
    );
}

#[test]
fn doc_v5_compile_fail_codes_under_test_doc() {
    let src = cases();
    let dir = tree("doc-v5-test-doc", &[("cases.rc", &src)]);
    let file = dir.path().join("cases.rc");
    let file = file.to_str().unwrap();
    let r = on(dir.path(), &["test", "--doc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "FAIL  1 files, 4/14 doc-tests passed (9 failed, 1 ignored)",
            &format!("PASS {file}:5  fn code_ok  [compile_fail(R-SEC-001)]\n"),
            "fn multi_ok  [compile_fail(R-SEC-001, R-SEC-004)]\n",
            "fn code_wrong  [compile_fail(R-SEC-001)]\n  compile_fail expected R-SEC-001 but the check reported R-WF-003:",
            "fn unknown  [compile_fail(R-SEC-999)]\n  unknown diagnostic code `R-SEC-999`",
        ],
    );
    let r = on(dir.path(), &["test", "--doc", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"doctests_total\":14,\"doctests_passed\":4,\"doctests_failed\":9,\"doctests_ignored\":1,",
            "\"item\":\"fn repeat_ok\",\"modifiers\":[\"compile_fail(R-SEC-001)\",\"compile_fail(R-SEC-004)\"],\"status\":\"passed\",\"reason\":null}",
        ],
    );
    let r = on(dir.path(), &["test", "--doc", "--list"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "fn multi_ok  [compile_fail(R-SEC-001, R-SEC-004)]\n",
            "fn ignored  [ignore, compile_fail(R-SEC-999)]\n",
            "1 files, 14 doc-tests\n",
        ],
    );
    let r = on(dir.path(), &["test", "--doc", "--list", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "\"item\":\"fn multi_ok\",\"modifiers\":[\"compile_fail(R-SEC-001, R-SEC-004)\"],\"unclosed\":false}",
            "\"item\":\"fn unclosed\",\"modifiers\":[\"compile_fail(R-SEC-001\"],\"unclosed\":false}",
        ],
    );
}

#[test]
fn doc_v5_recant_toml_energy_params_and_override() {
    let toml = "[package]\nname = \"p\"\nversion = \"1\"\n[energy]\nparams = \"energy/params\"\n";
    let low = params("stage2_1mhz.params");
    let dir = tree(
        "doc-v5-params",
        &[
            ("recant.toml", toml),
            ("energy/params", &low),
            ("src/m.rc", MODULE),
        ],
    );
    let src = dir.path().join("src");
    let r = on(&src, &["doc"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &["- Energy upper bound: `", "aJ (UNCALIBRATED (stage2-1MHz"],
    );
    let r = on(&src, &["doc", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["{\"label\":\"UNCALIBRATED (stage2-1MHz"]);
    let high = dir.path().join("high.params");
    fs::write(&high, params("stage2_10mhz.params")).unwrap();
    let r = on(&src, &["doc", "--json", "--params", high.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["{\"label\":\"CALIBRATED (stage2-10MHz"]);
    lacks(&r.out, &["stage2-1MHz"]);
    fs::write(
        dir.path().join("recant.toml"),
        toml.replace("energy/params", "energy/missing"),
    )
    .unwrap();
    let r = on(&src, &["doc"]);
    assert_eq!(r.code, Exit::Io, "{r:?}");
    has(&r.err, &["energy/missing"]);
    let r = on(&src, &["doc", "--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let r = on(&src, &["doc", "--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let r = on(&src, &["doc", "--params", high.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    fs::write(dir.path().join("recant.toml"), format!("{toml}bad = [\n")).unwrap();
    let r = on(&src, &["doc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.err, &["recant.toml:6:"]);
}

#[test]
fn doc_v5_const_assert_owns_its_docs() {
    let dir = tree("doc-v5-asserts", &[("a.rc", ASSERTS)]);
    let r = on(dir.path(), &["doc", "--check", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "(const assert): `Missing`",
            "(const assert): 2:13: R-WF-003 undeclared",
        ],
    );
    lacks(&r.out, &["(fn next)"]);
    let r = on(dir.path(), &["doc", "--check", "--json"]);
    has(
        &r.out,
        &["\"item\":\"const assert\",\"target\":\"Missing\""],
    );
    let ok = tree("doc-v5-asserts-ok", &[("a.rc", ASSERTS_OK)]);
    let r = on(ok.path(), &["doc", "--deny-missing-docs"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &["doc coverage: 2/2 documented (100.0%)", "doc check: ok"],
    );
}

#[test]
fn doc_v5_help_names_labels_and_compile_fail_codes() {
    let r = recant(&["--help"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "[label][`Target`]",
            "compile_fail(CODE)",
            "recant.toml [energy].params",
        ],
    );
}
