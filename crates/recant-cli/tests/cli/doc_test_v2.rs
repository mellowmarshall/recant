//! `recant doc` v2.1 (#1441): CommonMark fences and code spans, `no_run`,
//! unclosed doc-test fences, and `recant test --doc`, against the real
//! `recant` binary.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;

const HELPER: &str = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 5\n";

const LIB: &str = r#"//! Module; ``[`NotALink`]`` and ```[`AlsoNot`]``` are code, [`x`] links.
//!
//!     [`IndentedCode`] example
//!
//! ````recant
//! edition "2027"
//! x: u32
//! fn main() { x += 1 }
//! // run: [1] -> [2]
//! // ```
//! // [`InsideFence`]
//! ````
edition "2027"
import "helper.rc" as h
/// The word.
x: u32
/// Tilde.
///
/// ~~~recant
/// edition "2027"
/// import "helper.rc" as h
/// x: u32
/// fn main() { x += h::STEP }
/// // run: [1] -> [6]
/// ~~~
///
/// ```rc,no_run
/// edition "2027"
/// x: u32
/// fn main() { x += 1 }
/// // run: [1] -> [99]
/// ```
///
/// ```rc ignore
/// junk
/// ```
///
/// ```recant,compile_fail
/// edition "2027"
/// fn main() { y += 1 }
/// ```
fn main() { x += h::STEP }
"#;

const UNCLOSED: &str = r#"//! Open fence.
edition "2027"
/// The word.
x: u32
/// Entry.
///
/// ```recant
/// edition "2027"
/// x: u32
/// fn main() { x += 1 }
fn main() { x += 1 }
"#;

fn tree(tag: &str, files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new(tag);
    fs::create_dir_all(dir.path()).unwrap();
    for (rel, src) in files {
        fs::write(dir.path().join(rel), src).unwrap();
    }
    dir
}

fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "missing {p:?} in:\n{text}");
    }
}

fn run(dir: &Temp, args: &[&str]) -> Ran {
    let mut all = args.to_vec();
    all.push(dir.path().to_str().unwrap());
    recant(&all)
}

#[test]
fn doc_fences_spans_and_indented_code_follow_commonmark() {
    let dir = tree("doc21-fences", &[("lib.rc", LIB), ("helper.rc", HELPER)]);
    let r = run(&dir, &["doc", "--check", "--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 1 checked, 0 broken",
            "5 doc-tests: 4 passed, 0 failed, 1 ignored",
            "doc check: ok",
        ],
    );
    let out = dir.path().join("out");
    let r = recant(&[
        "doc",
        dir.path().to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let md = fs::read_to_string(out.join("modules/lib.md")).unwrap();
    let html = fs::read_to_string(out.join("modules/lib.html")).unwrap();
    for page in [&md, &html] {
        has(
            page,
            &[
                "``[`NotALink`]`` and ```[`AlsoNot`]```",
                "    [`IndentedCode`] example",
                "// [`InsideFence`]",
            ],
        );
    }
    has(&md, &["[`x`](#global.x) links"]);
    has(&html, &["<a href=\"#global.x\"><code>x</code></a> links"]);
    fs::remove_dir_all(&out).unwrap();
    let bad = LIB
        .replace("// run: [1] -> [6]", "// run: [1] -> [7]")
        .replace(
            "/// fn main() { x += 1 }\n/// // run: [1] -> [99]",
            "/// fn main() { z += 1 }",
        );
    fs::write(dir.path().join("lib.rc"), bad).unwrap();
    let file = dir.path().join("lib.rc");
    let file = file.to_str().unwrap();
    let r = run(&dir, &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "5 doc-tests: 2 passed, 2 failed, 1 ignored",
            &format!("FAILED {file}:19 (fn main):"),
            &format!("FAILED {file}:27 (fn main):"),
        ],
    );
}

#[test]
fn unclosed_doc_test_fence_fails_on_its_opening_line() {
    let dir = tree("doc21-unclosed", &[("open.rc", UNCLOSED)]);
    let file = dir.path().join("open.rc");
    let file = file.to_str().unwrap();
    let r = run(&dir, &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "1 doc-tests: 0 passed, 1 failed, 0 ignored",
            &format!("FAILED {file}:7 (fn main): unclosed fenced doc-test block"),
        ],
    );
    let r = run(&dir, &["test", "--doc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            &format!("FAIL {file}:7  fn main\n  unclosed fenced doc-test block"),
            "FAIL  1 files, 0/1 doc-tests passed (1 failed, 0 ignored)",
        ],
    );
    let r = run(&dir, &["test", "--doc", "--list"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &[&format!("{file}:7  fn main  (unclosed)")]);
}

#[test]
fn test_doc_runs_doc_tests_in_every_report_format() {
    let dir = tree("doc21-test", &[("lib.rc", LIB), ("helper.rc", HELPER)]);
    let file = dir.path().join("lib.rc");
    let file = file.to_str().unwrap();
    let r = run(&dir, &["test", "--doc", "--engine", "both", "--opt"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            &format!("PASS {file}:5  module\n"),
            &format!("PASS {file}:19  fn main\n"),
            &format!("PASS {file}:27  fn main  [no_run]\n"),
            &format!("IGNORED {file}:34  fn main  [ignore]\n"),
            &format!("PASS {file}:38  fn main  [compile_fail]\n"),
            "PASS  2 files, 4/5 doc-tests passed (0 failed, 1 ignored)",
        ],
    );
    let r = run(
        &dir,
        &["test", "--doc", "--json", "--engine", "both", "--opt"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "{\"schema\":\"recant.test.doc.v1\",\"engine\":\"both\",\"opt\":true,\"doc\":true,\"passed\":true,\"files_total\":2,\"doctests_total\":5,\"doctests_passed\":4,\"doctests_failed\":0,\"doctests_ignored\":1,\"doctests\":[",
            &format!(
                "{{\"file\":\"{file}\",\"line\":27,\"item\":\"fn main\",\"modifiers\":[\"no_run\"],\"status\":\"passed\",\"reason\":null}}"
            ),
            "\"errors\":[]}",
        ],
    );
    let r = run(&dir, &["test", "--doc", "--list"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            &format!("{file}:34  fn main  [ignore]\n"),
            "2 files, 5 doc-tests\n",
        ],
    );
    let r = run(&dir, &["test", "--doc", "--list", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "{\"schema\":\"recant.test.doc.list.v1\",\"doc\":true,\"passed\":true,\"files_total\":2,\"doctests_total\":5,",
            &format!(
                "{{\"file\":\"{file}\",\"line\":38,\"item\":\"fn main\",\"modifiers\":[\"compile_fail\"],\"unclosed\":false}}"
            ),
        ],
    );
    let r = run(&dir, &["test", "--doc", "--filter", "helper"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["PASS  1 files, 0/0 doc-tests passed"]);
    let bad = LIB.replace("// run: [1] -> [6]", "// run: [1] -> [7]");
    fs::write(dir.path().join("lib.rc"), &bad).unwrap();
    let r = run(&dir, &["test", "--doc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            &format!("FAIL {file}:19  fn main\n"),
            "FAIL  2 files, 3/5 doc-tests passed (1 failed, 1 ignored)",
        ],
    );
    let r = run(&dir, &["test", "--doc", "--format", "junit"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "<testsuite name=\"recant test --doc\" tests=\"5\" failures=\"1\" errors=\"0\" skipped=\"1\">",
            &format!(
                "<testcase classname=\"recant.doc.mir\" name=\"{file}:19 fn main\"><failure message="
            ),
            &format!(
                "<testcase classname=\"recant.doc.mir\" name=\"{file}:34 fn main\"><skipped message=\"ignore\"/></testcase>"
            ),
        ],
    );
    let r = run(&dir, &["test", "--doc", "--format", "sarif"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"version\":\"2.1.0\"",
            "doc-test (fn main): ",
            "\"region\":{\"startLine\":19",
        ],
    );
    assert_eq!(r.out.matches("\"ruleId\"").count(), 1, "{}", r.out);
    let first = bad.replacen(
        "fn main() { x += 1 }\n//! // run: [1] -> [2]",
        "fn main() { x += 1 }\n//! // run: [1] -> [3]",
        1,
    );
    fs::write(dir.path().join("lib.rc"), first).unwrap();
    let r = run(&dir, &["test", "--doc", "-x"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &["FAIL  2 files, 0/1 doc-tests passed (1 failed, 0 ignored)"],
    );
    let r = run(&dir, &["test", "--doc", "--fail-fast", "--json"]);
    has(&r.out, &["\"doctests_total\":1,"]);
}

#[test]
fn no_run_checks_without_running_vectors() {
    let src = "//! No run.\nedition \"2027\"\n/// Word.\nx: u32\n/// Entry.\n///\n/// ```recant,no_run\n/// edition \"2027\"\n/// x: u32\n/// fn main() { x += 1 }\n/// // run: not a vector\n/// ```\nfn main() { x += 1 }\n";
    let dir = tree("doc21-norun", &[("n.rc", src)]);
    let r = run(&dir, &["test", "--doc"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let r = run(&dir, &["doc", "--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["1 doc-tests: 1 passed, 0 failed, 0 ignored"]);
    let broken = src.replace("/// fn main() { x += 1 }", "/// fn main() { q += 1 }");
    fs::write(dir.path().join("n.rc"), broken).unwrap();
    for args in [&["test", "--doc"][..], &["doc", "--test"][..]] {
        let r = run(&dir, args);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    }
}

#[test]
fn test_doc_rejects_prove_and_budgets() {
    let dir = tree("doc21-usage", &[("n.rc", HELPER)]);
    for flag in [&["--prove"][..], &["--budgets", "b.toml"][..]] {
        let mut args = vec!["test", "--doc"];
        args.extend_from_slice(flag);
        let r = run(&dir, &args);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        has(&r.err, &["`--doc` cannot be combined with"]);
    }
}
