//! `recant doc` intra-doc links, `--check`, `--deny-missing-docs` and
//! `--test` (#1426), against the real `recant` binary.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const GEO: &str = r#"//! Geometry helpers.
edition "2027"
/// A point.
struct Point { x: u32, y: u32 }
/// Shapes.
enum Shape { Dot, Line(u32) }
/// Scale.
const SCALE: u32 = 3
impl Point {
    /// Make one.
    const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }
}
"#;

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

fn tree(tag: &str, files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new(tag);
    for (rel, src) in files {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, src).unwrap();
    }
    dir
}

fn run(dir: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["doc", dir.to_str().unwrap()];
    all.extend_from_slice(args);
    recant(&all)
}

fn has(text: &str, wants: &[&str]) {
    for want in wants {
        assert!(text.contains(want), "missing {want}\n{text}");
    }
}

#[test]
fn doc_links_render_in_markdown_and_html() {
    let dir = tree("doc-links", &[("main.rc", MAIN), ("sub/geo.rc", GEO)]);
    let out = dir.path().join("out");
    let r = run(dir.path(), &["--out", out.to_str().unwrap()]);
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
            "<a id=\"struct.Counter\"></a>\n\n### `struct Counter`",
            "<a id=\"variant.Mode.Fast\"></a>",
            "<a id=\"fn.bump\"></a>\n\n### `bump`",
            "<a id=\"const.LIMIT\"></a>",
        ],
    );
    let geo_md = fs::read_to_string(out.join("modules/sub/geo.md")).unwrap();
    has(
        &geo_md,
        &[
            "<a id=\"struct.Point\"></a>",
            "<a id=\"variant.Shape.Line\"></a>",
            "<a id=\"constfn.Point.new\"></a>",
        ],
    );
    let html = fs::read_to_string(out.join("modules/main.html")).unwrap();
    has(
        &html,
        &[
            "<a href=\"sub/geo.html#struct.Point\"><code>geo::Point</code></a>",
            "<a href=\"sub/geo.html#variant.Shape.Line\"><code>geo::Shape::Line</code></a>",
            "<a href=\"#variant.Mode.Fast\"><code>Mode::Fast</code></a>",
            "Counter &lt;b&gt;&quot;state&quot;&lt;/b&gt;; see <a href=\"#enum.Mode\"><code>Mode</code></a>.",
            "[`NotARealSymbol`] in a fence",
            "<h3 id=\"struct.Counter\">",
            "<li id=\"variant.Mode.Fast\">",
            "<section class=\"card\" id=\"fn.bump\">",
        ],
    );
    assert!(!html.contains("<b>"), "{html}");
    let geo_html = fs::read_to_string(out.join("modules/sub/geo.html")).unwrap();
    has(
        &geo_html,
        &[
            "<h3 id=\"struct.Point\">",
            "<li id=\"variant.Shape.Line\">",
            "<section class=\"card\" id=\"constfn.Point.new\">",
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_check_passes_valid_links_and_reports_broken_ones() {
    let dir = tree("doc-check", &[("main.rc", MAIN), ("sub/geo.rc", GEO)]);
    let r = run(dir.path(), &["--check"]);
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
    let r = run(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let file = dir.path().join("main.rc");
    let file = file.to_str().unwrap();
    has(
        &r.out,
        &[
            "doc links: 11 checked, 2 broken",
            &format!("broken link {file}:17 (fn bump): `Missing`"),
            &format!("broken link {file}:17 (fn bump): `geo::Nope`"),
            "doc check: FAILED",
        ],
    );
    let r = run(dir.path(), &["--check", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "{\"passed\":false,\"check\":{\"links\":{\"checked\":11,\"broken\":[",
            &format!(
                "{{\"file\":\"{file}\",\"line\":17,\"item\":\"fn bump\",\"target\":\"Missing\"}}"
            ),
            "\"doctests\":null}",
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_deny_missing_docs_names_each_gap() {
    let bare = "edition \"2027\"\nstruct P { x: u32 }\nx: u32\n/// Entry.\nfn main() { x += 1 }\n";
    let dir = tree("doc-deny", &[("bare.rc", bare)]);
    let file = dir.path().join("bare.rc");
    let file = file.to_str().unwrap();
    let r = run(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "doc coverage: 1/4 documented (25.0%)",
            &format!("undocumented {file}:2 struct P"),
        ],
    );
    let r = run(dir.path(), &["--deny-missing-docs"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            &format!("missing docs {file}:1 module bare.rc"),
            &format!("missing docs {file}:2 struct P"),
            &format!("missing docs {file}:3 global x"),
            "doc check: FAILED",
        ],
    );
    let r = run(dir.path(), &["--check", "--deny-missing-docs", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"coverage\":{\"documented\":1,\"total\":4,\"percent\":25.0,\"missing\":[",
            &format!("{{\"file\":\"{file}\",\"line\":2,\"kind\":\"struct\",\"name\":\"P\"}}"),
        ],
    );
    let full = format!(
        "//! Docs.\n{}",
        bare.replace("struct P", "/// P.\nstruct P")
            .replace("x: u32\n", "/// X.\nx: u32\n")
    );
    fs::write(dir.path().join("bare.rc"), full).unwrap();
    let r = run(dir.path(), &["--deny-missing-docs", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "{\"passed\":true,",
            "\"documented\":4,\"total\":4,\"percent\":100.0,\"missing\":[]",
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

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

#[test]
fn doc_test_runs_fenced_blocks() {
    let helper = "edition \"2027\"\n/// Step.\nconst STEP: u32 = 5\n";
    let dir = tree("doc-test", &[("lib.rc", TESTED), ("helper.rc", helper)]);
    let file = dir.path().join("lib.rc");
    let file = file.to_str().unwrap();
    let r = run(dir.path(), &["--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "5 doc-tests: 4 passed, 0 failed, 1 ignored",
            "doc check: ok",
        ],
    );
    assert!(!r.out.contains("doc links"), "{}", r.out);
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
    let r = run(dir.path(), &["--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "5 doc-tests: 2 passed, 2 failed, 1 ignored",
            &format!("FAILED {file}:14 (fn main):"),
            "want { x: 4 }, got { x: 3 }",
            &format!("FAILED {file}:25 (fn main): a compile_fail block checked without error"),
        ],
    );
    let r = run(dir.path(), &["--test", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "{\"passed\":false,\"check\":null,\"doctests\":{\"total\":5,\"passed\":2,\"failed\":2,\"ignored\":1,\"failures\":[",
            &format!(
                "{{\"file\":\"{file}\",\"line\":25,\"item\":\"fn main\",\"reason\":\"a compile_fail block checked without error\"}}"
            ),
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_check_test_and_deny_combine_in_one_report() {
    let helper = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 5\n";
    let src = TESTED.replace(
        "/// Named vectors.",
        "/// Named vectors; see [`x`] and [`h::STEP`].",
    );
    let src = src.replace(
        "edition \"2027\"\n/// The word.\n",
        "edition \"2027\"\nimport \"helper.rc\" as h\n",
    );
    let dir = tree("doc-all", &[("lib.rc", &src), ("helper.rc", helper)]);
    let r = run(
        dir.path(),
        &["--check", "--test", "--deny-missing-docs", "--json"],
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "\"links\":{\"checked\":2,\"broken\":[]}",
            "\"missing\":[{\"file\":",
            "\"kind\":\"global\",\"name\":\"x\"}]",
            "\"doctests\":{\"total\":5,\"passed\":4,\"failed\":0,\"ignored\":1,\"failures\":[]}",
        ],
    );
    let documented = src.replace("\nx: u32\n", "\n/// The word.\nx: u32\n");
    fs::write(dir.path().join("lib.rc"), documented).unwrap();
    let r = run(dir.path(), &["--check", "--test", "--deny-missing-docs"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 2 checked, 0 broken",
            "doc coverage: 5/5 documented (100.0%)",
            "5 doc-tests: 4 passed, 0 failed, 1 ignored",
            "doc check: ok",
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_gate_flags_conflict_and_appear_in_help() {
    let dir = tree("doc-flags", &[("main.rc", MAIN), ("sub/geo.rc", GEO)]);
    for args in [
        &["--check", "--out", "o"][..],
        &["--test", "--out", "o"],
        &["--deny-missing-docs", "--format", "html"],
    ] {
        let r = run(dir.path(), args);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert!(r.err.contains("cannot be combined with --check"), "{r:?}");
    }
    assert!(!dir.path().join("o").exists());
    fs::remove_dir_all(dir.path()).unwrap();
    for args in [vec!["--help"], vec!["man", "recant"]] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let text = r.out.replace("\\-", "-");
        has(&text, &["--check", "--test", "--deny-missing-docs"]);
    }
    for shell in ["bash", "zsh", "fish"] {
        let r = recant(&["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        has(&r.out, &["check", "deny-missing-docs", "test"]);
    }
}
