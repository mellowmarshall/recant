use crate::lint_uncompute::TempDir;
use crate::support::{Ran, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const GEO_FULL: &str = "//! Geometry helpers.\nedition \"2027\"\n/// A point.\nstruct Point { x: u32, y: u32 }\n/// Shapes.\nenum Shape { Dot, Line(u32) }\n/// Scale.\nconst SCALE: u32 = 3\nimpl Point {\n    /// Make one.\n    const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }\n}\n";
const MAIN: &str = r#"//! Entry; see [`geo::Point`], [`geo::Shape::Line`] and [`geo::Point::new`].
//! Local: [`Counter`], [`Mode::Fast`], [`bump`], [`LIMIT`], [`x`].
//!
//! ```text
//! [`NotARealSymbol`] in a fence
//! ```
edition "2027"
import "sub/geo.rc" as geo
/// Counter <b>"state"</b>; see [`Mode`].
struct Counter { n: u32 }
/// Modes.
enum Mode { Slow, Fast }
/// Limit; inline `[`Nope`]` is code. See [`x`](http://e) too.
const LIMIT: u32 = 10
/// The counter word.
x: u32
/// Adds one.
fn bump() { x += 1 }
/// Entry point.
fn main() { call bump() }
"#;
const HELPER: &str = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 5\n";
const TESTED: &str = r#"//! Doc-tests.
//!
//! ```recant
//! u32 x
//! procedure main
//!   x += 1
//! // run: [1] -> [2]
//! ```
edition "2027"
/// The word.
x: u32
/// Named vectors.
///
/// ```rc
/// edition "2027"
/// x: u32
/// fn main() { x += 2 }
/// // run: { x = 1 } -> { x = 3 }
/// ```
///
/// ```rc, ignore
/// not recant at all
/// ```
///
/// ```recant,compile_fail
/// edition "2027"
/// fn main() { y += 1 }
/// ```
///
/// ```bash
/// echo plain docs
/// ```
///
/// ```recant
/// edition "2027"
/// import "helper.rc" as h
/// x: u32
/// fn main() { x += h::STEP }
/// // run: [1] -> [6]
/// ```
fn main() { x += 1 }
"#;
const CMARK: &str = r#"//! Module; ``[`NotALink`]`` and ```[`AlsoNot`]``` are code, [`x`] links.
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

pub(crate) fn tree(tag: &str, files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new(tag);
    for (rel, src) in files {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, src).unwrap();
    }
    dir
}

pub(crate) fn on(dir: &Path, args: &[&str]) -> Ran {
    let mut all = args.to_vec();
    all.push(dir.to_str().unwrap());
    recant(&all)
}

pub(crate) fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "missing {p:?} in:\n{text}");
    }
}

pub(crate) fn lacks(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(!text.contains(p), "unexpected {p:?} in:\n{text}");
    }
}

#[test]
fn doc_check_catches_broken_links_and_missing_docs() {
    let dir = tree("doc-check", &[("main.rc", MAIN), ("sub/geo.rc", GEO_FULL)]);
    let r = on(dir.path(), &["doc", "--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 9 checked, 0 broken",
            "doc coverage: 12/12 documented (100.0%)",
            "doc check: ok",
        ],
    );
    let broken = MAIN.replace(
        "/// Adds one.",
        "/// Adds one; see [`Missing`] and [`geo::Nope`].",
    );
    fs::write(dir.path().join("main.rc"), broken).unwrap();
    let file = dir.path().join("main.rc");
    let file = file.to_str().unwrap();
    let r = on(dir.path(), &["doc", "--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 11 checked, 2 broken",
            &format!("broken link {file}:17 (fn bump): `Missing`"),
            &format!("broken link {file}:17 (fn bump): `geo::Nope`"),
            "doc check: FAILED",
        ],
    );
    let r = on(dir.path(), &["doc", "--check", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let item_json =
        format!("{{\"file\":\"{file}\",\"line\":17,\"item\":\"fn bump\",\"target\":\"Missing\"}}");
    has(
        &r.out,
        &[
            "{\"passed\":false,\"check\":{\"links\":{\"checked\":11,\"broken\":[",
            &item_json,
            "\"doctests\":null}",
        ],
    );
    for args in [
        &["doc", "--check", "--out", "o"][..],
        &["doc", "--test", "--out", "o"],
        &["doc", "--deny-missing-docs", "--format", "html"],
    ] {
        let r = on(dir.path(), args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{args:?}");
        assert!(r.err.contains("cannot be combined with --check"), "{r:?}");
    }
    assert!(!dir.path().join("o").exists());

    let bare = "edition \"2027\"\nstruct P { x: u32 }\nx: u32\n/// Entry.\nfn main() { x += 1 }\n";
    let d2 = tree("doc-deny", &[("bare.rc", bare)]);
    let f2 = d2.path().join("bare.rc");
    let f2 = f2.to_str().unwrap();
    assert_eq!(on(d2.path(), &["doc", "--check"]).code, Exit::Ok);
    let r = on(d2.path(), &["doc", "--deny-missing-docs"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            &format!("missing docs {f2}:1 module bare.rc"),
            &format!("missing docs {f2}:2 struct P"),
            &format!("missing docs {f2}:3 global x"),
            "doc check: FAILED",
        ],
    );
    let full = format!(
        "//! Docs.\n{}",
        bare.replace("struct P", "/// P.\nstruct P")
            .replace("x: u32\n", "/// X.\nx: u32\n")
    );
    fs::write(d2.path().join("bare.rc"), full).unwrap();
    let r = on(d2.path(), &["doc", "--deny-missing-docs", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "{\"passed\":true,",
            "\"documented\":4,\"total\":4,\"percent\":100.0,\"missing\":[]",
        ],
    );
}

#[test]
fn doc_links_and_commonmark_fences_render_safely() {
    let dir = tree("doc-links", &[("main.rc", MAIN), ("sub/geo.rc", GEO_FULL)]);
    let out = dir.path().join("out");
    let r = on(dir.path(), &["doc", "--out", out.to_str().unwrap()]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    let md = fs::read_to_string(out.join("modules/main.md")).unwrap();
    has(
        &md,
        &[
            "[`geo::Point`](sub/geo.md#struct.Point)",
            "[`geo::Shape::Line`](sub/geo.md#variant.Shape.Line)",
            "[`geo::Point::new`](sub/geo.md#constfn.Point.new)",
            "[`Counter`](#struct.Counter), [`Mode::Fast`](#variant.Mode.Fast), [`bump`](#fn.bump), [`LIMIT`](#const.LIMIT), [`x`](#global.x)",
            "```text\n[`NotARealSymbol`] in a fence\n```",
            "inline `[`Nope`]` is code. See [`x`](http://e) too.",
        ],
    );
    let html = fs::read_to_string(out.join("modules/main.html")).unwrap();
    has(
        &html,
        &[
            "<a href=\"sub/geo.html#struct.Point\"><code>geo::Point</code></a>",
            "Counter &lt;b&gt;&quot;state&quot;&lt;/b&gt;; see <a href=\"#enum.Mode\"><code>Mode</code></a>.",
            "<section class=\"card\" id=\"fn.bump\">",
        ],
    );
    assert!(!html.contains("<b>"), "{html}");

    let cm = tree("doc-cmark", &[("lib.rc", CMARK), ("helper.rc", HELPER)]);
    let r = on(cm.path(), &["doc", "--check", "--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 1 checked, 0 broken",
            "5 doc-tests: 4 passed, 0 failed, 1 ignored",
        ],
    );
    let cm_out = cm.path().join("out");
    let out = on(cm.path(), &["doc", "--out", cm_out.to_str().unwrap()]);
    assert_eq!(out.code, Exit::Ok, "{out:?}");
    let lmd = fs::read_to_string(cm_out.join("modules/lib.md")).unwrap();
    let lhtml = fs::read_to_string(cm_out.join("modules/lib.html")).unwrap();
    for page in [&lmd, &lhtml] {
        has(
            page,
            &[
                "``[`NotALink`]`` and ```[`AlsoNot`]```",
                "    [`IndentedCode`] example",
                "// [`InsideFence`]",
            ],
        );
    }
    has(&lmd, &["[`x`](#global.x) links"]);
    has(&lhtml, &["<a href=\"#global.x\"><code>x</code></a> links"]);
}

#[test]
fn doc_test_blocks_and_combined_gate_report() {
    let dir = tree("doc-test", &[("lib.rc", TESTED), ("helper.rc", HELPER)]);
    let file = dir.path().join("lib.rc");
    let file = file.to_str().unwrap();
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "5 doc-tests: 4 passed, 0 failed, 1 ignored",
            "doc check: ok",
        ],
    );
    lacks(&r.out, &["doc links"]);
    let mut names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["helper.rc", "lib.rc"]);
    let bad = TESTED
        .replace("{ x = 1 } -> { x = 3 }", "{ x = 1 } -> { x = 4 }")
        .replace("fn main() { y += 1 }", "x: u32\n/// fn main() { x += 1 }");
    fs::write(dir.path().join("lib.rc"), bad).unwrap();
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "5 doc-tests: 2 passed, 2 failed, 1 ignored",
            &format!("FAILED {file}:14 (fn main):"),
            "want { x: 4 }, got { x: 3 }",
            "a compile_fail block checked without error",
        ],
    );

    let comb = TESTED
        .replace(
            "/// Named vectors.",
            "/// Named vectors; see [`x`] and [`h::STEP`].",
        )
        .replace(
            "edition \"2027\"\n/// The word.\n",
            "edition \"2027\"\nimport \"helper.rc\" as h\n",
        );
    let d2 = tree("doc-comb", &[("lib.rc", &comb), ("helper.rc", HELPER)]);
    let r = on(
        d2.path(),
        &["doc", "--check", "--test", "--deny-missing-docs", "--json"],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"links\":{\"checked\":2,\"broken\":[]}",
            "\"kind\":\"global\",\"name\":\"x\"}",
            "\"doctests\":{\"total\":5,\"passed\":4,\"failed\":0,\"ignored\":1,\"failures\":[]}",
        ],
    );
    let fixed = comb.replace("\nx: u32\n", "\n/// The word.\nx: u32\n");
    fs::write(d2.path().join("lib.rc"), fixed).unwrap();
    let ok = on(
        d2.path(),
        &["doc", "--check", "--test", "--deny-missing-docs"],
    );
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");

    let runs = "edition \"2027\"\nx: u32\n/// ```recant,no_run\n/// edition \"2027\"\n/// x: u32\n/// fn main() { x += 1 }\n///   // run: not a vector\n/// ```\n/// ```recant,compile_fail\n/// edition \"2027\"\n/// fn main() { z += 1 }\n///   // run: [1] -> [2]\n/// ```\nfn main() { x += 1 }\n";
    let d3 = tree("doc-norun", &[("n.rc", runs)]);
    for args in [&["doc", "--test"][..], &["test", "--doc"]] {
        assert_eq!(on(d3.path(), args).code, Exit::Ok, "{args:?}");
    }
    let ok_cf = runs.replace("/// fn main() { z += 1 }", "/// fn main() {}");
    fs::write(d3.path().join("n.rc"), ok_cf).unwrap();
    assert_eq!(on(d3.path(), &["doc", "--test"]).code, Exit::Diagnostics);
}

#[test]
fn doc_test_unclosed_fence_and_test_doc_formats() {
    let open = "//! Open.\nedition \"2027\"\nx: u32\n/// Entry.\n///\n/// ```recant\n/// edition \"2027\"\n/// x: u32\n/// fn main() { x += 1 }\nfn main() { x += 1 }\n";
    let od = tree("doc-open", &[("open.rc", open)]);
    let of = od.path().join("open.rc");
    let of = of.to_str().unwrap();
    let open_err = format!("FAILED {of}:6 (fn main): unclosed fenced doc-test block");
    has(&on(od.path(), &["doc", "--test"]).out, &[&open_err]);
    let td_err = format!("FAIL {of}:6  fn main\n  unclosed fenced doc-test block");
    has(&on(od.path(), &["test", "--doc"]).out, &[&td_err]);
    let tl_err = format!("{of}:6  fn main  (unclosed)");
    has(&on(od.path(), &["test", "--doc", "--list"]).out, &[&tl_err]);

    let dir = tree("doc-formats", &[("lib.rc", CMARK), ("helper.rc", HELPER)]);
    let file = dir.path().join("lib.rc");
    let file = file.to_str().unwrap();
    let r = on(dir.path(), &["test", "--doc", "--engine", "both", "--opt"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            &format!("PASS {file}:5  module\n"),
            &format!("PASS {file}:27  fn main  [no_run]\n"),
            "PASS  2 files, 4/5 doc-tests passed (0 failed, 1 ignored)",
        ],
    );
    let rj = on(
        dir.path(),
        &["test", "--doc", "--json", "--engine", "both", "--opt"],
    );
    has(
        &rj.out,
        &[
            "\"schema\":\"recant.test.doc.v1\"",
            "\"opt\":true,\"doc\":true,\"passed\":true",
            "\"modifiers\":[\"no_run\"],\"status\":\"passed\"",
        ],
    );
    let lj = on(dir.path(), &["test", "--doc", "--list", "--json"]);
    has(
        &lj.out,
        &[
            "\"schema\":\"recant.test.doc.list.v1\"",
            "\"modifiers\":[\"compile_fail\"],\"unclosed\":false",
        ],
    );
    let fl = on(dir.path(), &["test", "--doc", "--filter", "helper"]);
    has(&fl.out, &["PASS  1 files, 0/0 doc-tests passed"]);
    let bad = CMARK.replace("// run: [1] -> [6]", "// run: [1] -> [7]");
    fs::write(dir.path().join("lib.rc"), &bad).unwrap();
    let ju = on(dir.path(), &["test", "--doc", "--format", "junit"]);
    assert_eq!(ju.code, Exit::Diagnostics);
    let tc = format!("<testcase classname=\"recant.doc.mir\" name=\"{file}:19 fn main\"><failure");
    has(
        &ju.out,
        &[
            "<testsuite name=\"recant test --doc\" tests=\"5\" failures=\"1\" errors=\"0\" skipped=\"1\">",
            &tc,
        ],
    );
    let sa = on(dir.path(), &["test", "--doc", "--format", "sarif"]);
    assert_eq!(
        (sa.code, sa.out.matches("\"ruleId\"").count()),
        (Exit::Diagnostics, 1)
    );
    let first = bad.replacen(
        "fn main() { x += 1 }\n//! // run: [1] -> [2]",
        "fn main() { x += 1 }\n//! // run: [1] -> [3]",
        1,
    );
    fs::write(dir.path().join("lib.rc"), first).unwrap();
    let ff = on(dir.path(), &["test", "--doc", "--fail-fast", "--json"]);
    assert_eq!(ff.code, Exit::Diagnostics);
    has(&ff.out, &["\"doctests_total\":1,"]);
    for flag in [&["--prove"][..], &["--budgets", "b.toml"]] {
        let mut args = vec!["test", "--doc"];
        args.extend_from_slice(flag);
        let u = on(dir.path(), &args);
        assert_eq!(u.code, Exit::Usage);
        has(&u.err, &["`--doc` cannot be combined with"]);
    }
}
