//! `recant doc` v3 (#1639): intra-doc links through unqualified and `std/`
//! imports, `impl<...>` headers on generic `const fn` methods, and indented
//! `// run:` lines in `no_run` and `compile_fail` doc-tests, against the real
//! `recant` binary.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const LIB: &str = r#"edition "2027"
/// Helper type.
struct Helper { a: u32 }
/// Point type.
struct Point { x: u32, y: u32 }
/// Mode.
enum Mode { A, B }
/// Tri.
enum Tri { Zero, Wrap(u32) }
/// Word.
type W = u32
/// K.
const K: u32 = 3
/// Constant function.
const fn my_const_fn(n: u32) -> u32 { return n + 1 }
/// Global.
my_global: u32
impl Point {
    /// Origin.
    const ORIGIN: Point = Point::new(0, 0)
    /// New.
    const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }
    /// Sum.
    const fn sum(self) -> u32 { return self.x + self.y }
}
/// Bump.
fn my_fn() { my_global += 1 }
"#;

const ALIASED: &str = "edition \"2027\"\n/// Only through the alias.\nconst Hidden: u32 = 9\n";

const APP: &str = r#"//! Links: [`Helper`], [`K`], [`Point`], [`Mode`], [`W`], [`my_const_fn`],
//! [`my_fn`], [`my_global`], [`Mode::B`], [`Tri::Wrap`], [`Point::sum`],
//! [`Point::ORIGIN`], [`a::Hidden`], [`Local`].
edition "2027"
import "lib.rc"
import "aliased.rc" as a
/// Local item.
const Local: u32 = 2
x: u32
fn main() { x += 1 }
"#;

const STD_PRNG: &str = "edition \"2027\"\n/// Weyl increment.\nconst WEYL: u32 = 0x9E3779B9\n";

const STD_APP: &str = r#"//! Uses [`prng::WEYL`].
edition "2027"
import "std/prng.rc" as prng
x: u32
fn main() { x += prng::WEYL }
"#;

const STD_BARE: &str = r#"//! Uses [`WEYL`].
edition "2027"
import "std/prng.rc"
y: u32
fn main() { y += WEYL }
"#;

const GENERIC: &str = r#"edition "2027"
struct Boxed<const N: u32> { data: [u32; N] }
struct Point { x: u32, y: u32 }
b: Boxed<4>
impl<const N: u32> Boxed<N> {
    /// Capacity.
    const fn cap() -> u32 { return N }
    /// Fill.
    fn fill(&mut self) { self.data[0] += N }
}
impl Point {
    /// Sum.
    const fn sum(self) -> u32 { return self.x + self.y }
}
fn main() {}
"#;

const RUNS: &str = r#"edition "2027"
x: u32
/// Not run.
///
/// ```recant,no_run
/// edition "2027"
/// x: u32
/// fn main() { x += 1 }
///   // run: { x = 1 } -> { x = 999 }
/// ```
///
/// Does not check.
///
/// ```recant,compile_fail
/// edition "2027"
/// fn main() { z += 1 }
///   // run: [1] -> [2]
/// ```
fn main() { x += 1 }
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

fn has(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(text.contains(p), "missing {p:?} in:\n{text}");
    }
}

fn doc(dir: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["doc"];
    all.extend_from_slice(args);
    all.push(dir.to_str().unwrap());
    recant(&all)
}

fn pages(dir: &Path, module: &str) -> (String, String) {
    let out = dir.join("out");
    let r = doc(dir, &["--out", out.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let md = fs::read_to_string(out.join(format!("modules/{module}.md"))).unwrap();
    let html = fs::read_to_string(out.join(format!("modules/{module}.html"))).unwrap();
    fs::remove_dir_all(&out).unwrap();
    (md, html)
}

#[test]
fn doc_v3_unqualified_imports_resolve_intra_doc_links() {
    let dir = tree(
        "doc-v3-unqualified",
        &[("lib.rc", LIB), ("aliased.rc", ALIASED), ("app.rc", APP)],
    );
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 14 checked, 0 broken"]);
    let (md, html) = pages(dir.path(), "app");
    has(
        &md,
        &[
            "[`Helper`](lib.md#struct.Helper)",
            "[`K`](lib.md#const.K)",
            "[`Point`](lib.md#struct.Point)",
            "[`Mode`](lib.md#enum.Mode)",
            "[`W`](lib.md#type.W)",
            "[`my_const_fn`](lib.md#constfn.my_const_fn)",
            "[`my_fn`](lib.md#fn.my_fn)",
            "[`my_global`](lib.md#global.my_global)",
            "[`Mode::B`](lib.md#variant.Mode.B)",
            "[`Tri::Wrap`](lib.md#variant.Tri.Wrap)",
            "[`Point::sum`](lib.md#constfn.Point.sum)",
            "[`Point::ORIGIN`](lib.md#const.Point.ORIGIN)",
            "[`Local`](#const.Local)",
            "[`a::Hidden`](aliased.md#const.Hidden)",
        ],
    );
    has(
        &html,
        &[
            "<a href=\"lib.html#struct.Helper\"><code>Helper</code></a>",
            "<a href=\"lib.html#variant.Tri.Wrap\"><code>Tri::Wrap</code></a>",
            "<a href=\"lib.html#const.Point.ORIGIN\"><code>Point::ORIGIN</code></a>",
            "<a href=\"#const.Local\"><code>Local</code></a>",
        ],
    );
    let leak = APP.replace("[`a::Hidden`]", "[`Hidden`]");
    fs::write(dir.path().join("app.rc"), leak).unwrap();
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["14 checked, 1 broken", "`Hidden`"]);
    let unknown = APP.replace("[`a::Hidden`]", "[`Nowhere`]");
    fs::write(dir.path().join("app.rc"), unknown).unwrap();
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["1 broken", "`Nowhere`"]);
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v3_std_imports_link_to_the_documented_std_module() {
    let dir = tree(
        "doc-v3-std",
        &[
            ("spec/lang/examples/scoped/prng.rc", STD_PRNG),
            ("app.rc", STD_APP),
            ("bare.rc", STD_BARE),
        ],
    );
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 2 checked, 0 broken"]);
    let prng = "spec/lang/examples/scoped/prng";
    let (md, html) = pages(dir.path(), "app");
    has(
        &md,
        &[
            &format!("- [std/prng.rc as prng]({prng}.md)"),
            &format!("[`prng::WEYL`]({prng}.md#const.WEYL)"),
        ],
    );
    has(
        &html,
        &[&format!(
            "<a href=\"{prng}.html#const.WEYL\"><code>prng::WEYL</code></a>"
        )],
    );
    let (md, _) = pages(dir.path(), "bare");
    has(&md, &[&format!("[`WEYL`]({prng}.md#const.WEYL)")]);
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v3_generic_impl_header_on_const_fn_methods() {
    let dir = tree("doc-v3-generic", &[("generic.rc", GENERIC)]);
    let (md, html) = pages(dir.path(), "generic");
    has(
        &md,
        &[
            "```recant\nimpl<const N: u32> Boxed<N>\nconst fn cap() -> u32\n```",
            "```recant\nimpl<const N: u32> Boxed<N>\nfn fill(&mut self)",
            "```recant\nconst fn sum(self) -> u32\n```",
        ],
    );
    has(
        &html,
        &[
            "<pre><code>impl&lt;const N: u32&gt; Boxed&lt;N&gt;\nconst fn cap() -&gt; u32</code></pre>",
            "<pre><code>const fn sum(self) -&gt; u32</code></pre>",
        ],
    );
    let r = doc(dir.path(), &["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(
        &r.out,
        &[
            r#"{"name":"Boxed::cap","signature":"impl<const N: u32> Boxed<N>\nconst fn cap() -> u32","doc":"Capacity.","line":7}"#,
            r#"{"name":"Point::sum","signature":"const fn sum(self) -> u32","doc":"Sum.","line":13}"#,
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v3_indented_run_lines_are_stripped_from_no_run_and_compile_fail() {
    let dir = tree("doc-v3-runs", &[("runs.rc", RUNS)]);
    let r = doc(dir.path(), &["--test"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["2 doc-tests: 2 passed, 0 failed, 0 ignored"]);
    let bad = RUNS.replace("/// fn main() { z += 1 }", "/// fn main() {}");
    fs::write(dir.path().join("runs.rc"), bad).unwrap();
    let r = doc(dir.path(), &["--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["a compile_fail block checked without error"]);
    fs::remove_dir_all(dir.path()).unwrap();
}
