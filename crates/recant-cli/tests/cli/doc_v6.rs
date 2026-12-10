#![doc = "`recant doc` v6 (#1703): the per-block `zero_burn` doc-test modifier and unknown or conflicting modifiers, under `recant doc --test` and `recant test --doc`, against the real `recant` binary."]

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const CLEAN: &str = "a b\nprocedure main\n  b += a\n// run: [3, 0] -> [3, 3]";
const BAD_RUN: &str = "a b\nprocedure main\n  b += a\n// run: [3, 0] -> [9, 9]";
const BURN: &str = "a b\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n// run: [3, 0] -> [0, 3] with horizon";
const WF: &str = "edition \"2027\"\nfn main() { y += 1 }";

const BURNS: &str = "--zero-burn failed: 1 burn/unburn instruction(s) in `main`";
const CONFLICT: &str =
    "conflicting doc-test modifiers: `compile_fail` cannot be combined with `zero_burn`";

const CASES: &[(&str, &str, &str)] = &[
    ("zb_clean", "recant,zero_burn", CLEAN),
    ("rc_zb_clean", "rc,zero_burn", CLEAN),
    ("nr_zb_clean", "recant,no_run,zero_burn", BAD_RUN),
    ("plain_burn", "recant", BURN),
    ("zb_burn", "recant,zero_burn", BURN),
    ("rc_zb_burn", "rc zero_burn", BURN),
    ("nr_zb_burn", "recant,no_run,zero_burn", BURN),
    ("u_compiel", "recant,compiel_fail", CLEAN),
    ("u_ignroe", "recant,ignroe", CLEAN),
    ("u_norun", "recant,norun", CLEAN),
    ("u_dash", "recant,compile-fail", WF),
    ("u_panic", "recant,should_panic", CLEAN),
    ("u_no_run_x", "recant,no_run(x)", CLEAN),
    ("u_zero_burn_x", "recant,zero_burn(x)", CLEAN),
    ("c_bare", "recant,compile_fail,zero_burn", WF),
    ("c_code", "recant,compile_fail(R-WF-003),zero_burn", WF),
    ("i_bogus", "recant,ignore,bogus", CLEAN),
    ("i_conflict", "recant,ignore,compile_fail,zero_burn", WF),
];

const PASSED: &[&str] = &["zb_clean", "rc_zb_clean", "nr_zb_clean", "plain_burn"];

fn unknown(m: &str) -> String {
    format!(
        "unknown doc-test modifier `{m}`: expected `ignore`, `no_run`, `zero_burn`, `compile_fail`, or `compile_fail(CODE, ...)`"
    )
}

fn failures() -> Vec<(&'static str, String)> {
    let mut out: Vec<(&str, String)> = ["zb_burn", "rc_zb_burn", "nr_zb_burn"]
        .into_iter()
        .map(|n| (n, BURNS.to_owned()))
        .collect();
    for (name, m) in [
        ("u_compiel", "compiel_fail"),
        ("u_ignroe", "ignroe"),
        ("u_norun", "norun"),
        ("u_dash", "compile-fail"),
        ("u_panic", "should_panic"),
        ("u_no_run_x", "no_run(x)"),
        ("u_zero_burn_x", "zero_burn(x)"),
    ] {
        out.push((name, unknown(m)));
    }
    out.push(("c_bare", CONFLICT.to_owned()));
    out.push(("c_code", CONFLICT.to_owned()));
    out
}

fn module(cases: &[(&str, &str, &str)]) -> String {
    let mut s = String::from("//! Cases.\nedition \"2027\"\n");
    for (name, info, body) in cases {
        s.push_str(&format!("/// Case.\n///\n/// ```{info}\n"));
        for l in body.lines() {
            s.push_str(&format!("/// {l}\n"));
        }
        s.push_str(&format!("/// ```\nfn {name}() {{}}\n"));
    }
    s
}

fn tree(tag: &str, src: &str) -> Temp {
    let dir = Temp::new(tag);
    fs::create_dir_all(dir.path()).unwrap();
    fs::write(dir.path().join("cases.rc"), src).unwrap();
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

fn json(s: &str) -> String {
    s.replace('"', "\\\"")
}

#[test]
fn doc_v6_zero_burn_and_unknown_modifiers_under_doc_test() {
    let dir = tree("doc-v6-doc-test", &module(CASES));
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["18 doc-tests: 4 passed, 12 failed, 2 ignored"]);
    for (name, reason) in failures() {
        has(&r.out, &[&format!("(fn {name}): {reason}")]);
    }
    for name in PASSED.iter().chain(&["i_bogus", "i_conflict"]) {
        lacks(&r.out, &[&format!("(fn {name})")]);
    }
    let r = on(dir.path(), &["doc", "--test", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &["\"doctests\":{\"total\":18,\"passed\":4,\"failed\":12,\"ignored\":2,"],
    );
    for (name, reason) in failures() {
        has(
            &r.out,
            &[&format!(
                "\"item\":\"fn {name}\",\"reason\":\"{}\"",
                json(&reason)
            )],
        );
    }
}

#[test]
fn doc_v6_zero_burn_and_unknown_modifiers_under_test_doc() {
    let dir = tree("doc-v6-test-doc", &module(CASES));
    let file = dir.path().join("cases.rc");
    let file = file.to_str().unwrap();
    let r = on(dir.path(), &["test", "--doc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "FAIL  1 files, 4/18 doc-tests passed (12 failed, 2 ignored)",
            &format!("PASS {file}:5  fn zb_clean  [zero_burn]\n"),
            "fn rc_zb_clean  [zero_burn]\n",
            "fn nr_zb_clean  [no_run, zero_burn]\n",
            "fn plain_burn\n",
            "IGNORED ",
            "fn i_bogus  [ignore, bogus]\n",
            "fn i_conflict  [ignore, compile_fail, zero_burn]\n",
        ],
    );
    for (name, reason) in failures() {
        has(
            &r.out,
            &[&format!("fn {name}  ["), &format!("]\n  {reason}")],
        );
    }
    let r = on(dir.path(), &["test", "--doc", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"doctests_total\":18,\"doctests_passed\":4,\"doctests_failed\":12,\"doctests_ignored\":2,",
            "\"item\":\"fn zb_clean\",\"modifiers\":[\"zero_burn\"],\"status\":\"passed\",\"reason\":null}",
            "\"item\":\"fn i_conflict\",\"modifiers\":[\"ignore\",\"compile_fail\",\"zero_burn\"],\"status\":\"ignored\",\"reason\":null}",
        ],
    );
    for (name, reason) in failures() {
        has(&r.out, &[&format!("\"item\":\"fn {name}\",\"modifiers\":")]);
        has(
            &r.out,
            &[&format!(
                "\"status\":\"failed\",\"reason\":\"{}\"}}",
                json(&reason)
            )],
        );
    }
    for format in ["junit", "sarif"] {
        let r = on(dir.path(), &["test", "--doc", "--format", format]);
        assert_eq!(r.code, Exit::Diagnostics, "{format}: {r:?}");
        has(
            &r.out,
            &["zero-burn failed", "conflicting doc-test modifiers"],
        );
        for m in ["compiel_fail", "should_panic", "zero_burn(x)"] {
            has(&r.out, &[&format!("unknown doc-test modifier `{m}`")]);
        }
    }
}

#[test]
fn doc_v6_test_doc_list_shows_zero_burn() {
    let dir = tree("doc-v6-list", &module(CASES));
    let r = on(dir.path(), &["test", "--doc", "--list"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "fn zb_clean  [zero_burn]\n",
            "fn nr_zb_burn  [no_run, zero_burn]\n",
            "1 files, 18 doc-tests\n",
        ],
    );
    let r = on(dir.path(), &["test", "--doc", "--list", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "\"item\":\"fn zb_clean\",\"modifiers\":[\"zero_burn\"],\"unclosed\":false}",
            "\"item\":\"fn rc_zb_burn\",\"modifiers\":[\"zero_burn\"],\"unclosed\":false}",
        ],
    );
}

#[test]
fn doc_v6_zero_burn_with_opt() {
    let cases = [
        ("zb_clean", "recant,zero_burn", CLEAN),
        ("zb_burn", "recant,zero_burn", BURN),
    ];
    let dir = tree("doc-v6-opt", &module(&cases));
    let r = on(dir.path(), &["doc", "--test", "--opt"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "2 doc-tests: 1 passed, 1 failed, 0 ignored",
            &format!("(fn zb_burn): {BURNS}"),
        ],
    );
    lacks(&r.out, &["(fn zb_clean)"]);
    let r = on(dir.path(), &["test", "--doc", "--opt"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "fn zb_clean  [zero_burn]\n",
            &format!("fn zb_burn  [zero_burn]\n  {BURNS}"),
            "1/2 doc-tests passed (1 failed, 0 ignored)",
        ],
    );
    let clean = tree("doc-v6-opt-clean", &module(&cases[..1]));
    for args in [&["doc", "--test", "--opt"][..], &["test", "--doc", "--opt"]] {
        let r = on(clean.path(), args);
        assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    }
}

#[test]
fn doc_v6_help_documents_zero_burn_and_modifier_errors() {
    let r = recant(&["--help"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "`zero_burn`",
            "unknown modifiers and `compile_fail` + `zero_burn` fail",
        ],
    );
}
