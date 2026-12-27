use crate::doc_gates_and_tests::{has, tree};
use crate::support::{Ran, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::process::Command;

pub(crate) const LIBRARY: &str = "edition \"2027\"\n/// Base value.\nconst BASE: u32 = 7\n";
pub(crate) const VALUES_SRC: &str = r#"//! Module <b>docs</b> & more.
edition "2027"
import "values-lib.rc" as lib
/// Point type.
struct Point { x: u32, y: u32 }
enum Op { Add { a: u32, b: u32 }, Neg(u32) }
/// Fibonacci.
const fn fib(n: u32) -> u32 {
    assert n < 40, "inner body assert"
    let mut a: u32 = 0
    let mut b: u32 = 1
    for i in 0..n {
        let t = a + b
        a = b
        b = t
    }
    return a
}
/// Generic offset.
const fn shift<const K: u32>(x: u32) -> u32 { return x + K }
/// Answer.
const N: u32 = 42
const TOTAL = fib(10)
const P = Point::new(3, 4)
const ARR: [u32; 3] = [N, 2, 3]
const OP = Op::Add { a: 3, b: 4 }
const IMPORTED = lib::BASE + 1
const SUM = 1 + 2
/// Must hold.
const assert TOTAL == 55, "</script><img src=x onerror=alert(1)>"
const assert N > 0
x: u32
impl Point {
    /// Origin.
    const ORIGIN: Point = Point::new(0, 0)
    /// Make a point.
    const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }
    const fn norm2(self) -> u32 { return self.x * self.x + self.y * self.y }
    const fn bump(mut self) -> Self {
        self.x += 1
        return self
    }
}
impl Op { const fn eval(self) -> u32 { return match self { Op::Add { a, b } => a + b, Op::Neg(v) => 0 - v } } }
fn main() { x += TOTAL }
"#;
pub(crate) const GENERIC_SRC: &str = "edition \"2027\"\n/// Word alias.\ntype Alias = u32\ntable: [u32; 4]\nstruct Buf<const K: u32> { data: [u32; K] }\nimpl<const K: u32> Buf<K> {\n    /// Capacity.\n    const fn cap(self) -> u32 { return K }\n}\nfn main() {}\n";
#[cfg(feature = "opt-in")]
const VARIANTS_SRC: &str = "//! Variant search.\nedition \"2027\"\n/// Mode.\nenum Mode { Idle, Active }\n/// Shape.\nenum Shape { Dot, Circle(u32), Rect { w: u32, h: u32 } }\n/// Buffer.\nstruct Buf<const N: u32> { a: u32 }\n/// Op.\nenum Op { Lt(Buf<4>), Note }\nfn main() {}\n";
const STD_PRNG: &str = "edition \"2027\"\n/// Weyl increment.\nconst WEYL: u32 = 0x9E3779B9\n";
const LEAF: &str = "edition \"2027\"\n/// Deep.\nconst DEEP: u32 = 1\n/// Mode.\nenum Mode { Idle, Active }\n/// Point.\nstruct Point { x: u32, y: u32 }\nimpl Point {\n    /// Sum.\n    const fn sum(self) -> u32 { return self.x + self.y }\n}\n";
const TOP: &str = "//! Links: [`DEEP`], [`Mode::Active`], [`Point::sum`], [`NEAR`], [`SIDE`], [`LOCAL`], [`WEYL`].\nedition \"2027\"\nimport \"mid.rc\"\nimport \"side.rc\"\nimport \"std/prng.rc\"\n/// Local.\nconst LOCAL: u32 = 6\nx: u32\nfn main() { x += 1 }\n";

#[cfg(feature = "opt-in")]
const NODE_SEARCH_ALL: &str = r#"const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const [indexPath, scriptPath] = process.argv.slice(2);
const root = path.dirname(indexPath);
const html = fs.readFileSync(indexPath, 'utf8');
const data = html.match(/<script type="application\/json" id="search-index">([\s\S]*?)<\/script>/)[1];
const code = fs.readFileSync(scriptPath, 'utf8');
function el() {
  return { children: [], listeners: {}, attrs: {}, value: '', textContent: '', className: '',
    get firstChild() { return this.children[0] || null; },
    appendChild(c) { this.children.push(c); return c; },
    removeChild(c) { this.children.splice(this.children.indexOf(c), 1); return c; },
    setAttribute(k, v) { this.attrs[k] = v; },
    addEventListener(k, f) { this.listeners[k] = f; },
    set innerHTML(_) { throw new Error('innerHTML used'); } };
}
const nodes = { search: el(), 'search-results': el(), 'search-index': el() };
nodes['search-index'].textContent = data;
global.document = { getElementById: (id) => nodes[id], createElement: () => el() };
new (require('node:vm').Script)(code).runInThisContext();
const items = JSON.parse(data);
for (const item of items) {
  const [file, anchor] = item.href.split('#');
  const page = fs.readFileSync(path.join(root, file), 'utf8');
  if (anchor) assert.ok(page.includes(`id="${anchor}"`), `missing #${anchor} in ${file}`);
}
const kinds = new Set(items.map((i) => i.kind));
for (const k of ['module', 'const', 'struct', 'enum', 'variant', 'const fn', 'const assert', 'global', 'fn', 'type', 'array']) {
  assert.ok(kinds.has(k), `kind ${k}`);
}
function query(q) {
  nodes.search.value = q;
  nodes.search.listeners.input();
  return nodes['search-results'].children.map((li) => ({
    kind: li.children[0].textContent, name: li.children[1].textContent,
    href: li.children[1].attrs.href, meta: li.children[2].textContent }));
}
assert.equal(query('norm2')[0].name, 'Point::norm2');
assert.equal(query('norm2')[0].href, 'modules/values.html#constfn.Point.norm2');
assert.ok(query('onerror')[0].meta.includes('</script><img src=x onerror=alert(1)>'));
assert.equal(query('const fn cap')[0].name, 'Buf::cap');
assert.equal(query('').length, 0);
assert.equal(query('Alias')[0].kind, 'type');
const active = query('Active')[0];
assert.equal(active.kind, 'variant');
assert.equal(active.name, 'Mode::Active');
assert.equal(active.href, 'modules/variants.html#variant.Mode.Active');
const vars = query('variant').filter((h) => h.kind === 'variant' && h.href.startsWith('modules/variants.html')).map((h) => h.name).sort();
assert.deepEqual(vars, ['Mode::Active', 'Mode::Idle', 'Op::Lt', 'Op::Note', 'Shape::Circle', 'Shape::Dot', 'Shape::Rect']);
assert.ok(query('Shape::Rect')[0].meta.includes('Rect { w: u32, h: u32 }'));
assert.ok(query('Circle')[0].meta.includes('Circle(u32)'));
assert.ok(query('Op::Lt')[0].meta.includes('Lt(Buf<4>)'));
"#;

pub(crate) fn doc(dir: &Path, args: &[&str]) -> Ran {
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

fn pages_pair(dir: &Path, a: &str, b: &str) -> [(String, String); 2] {
    let out = dir.join("out");
    let r = doc(dir, &["--out", out.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let read = |m: &str| {
        let md = fs::read_to_string(out.join(format!("modules/{m}.md"))).unwrap();
        let html = fs::read_to_string(out.join(format!("modules/{m}.html"))).unwrap();
        (md, html)
    };
    let pair = [read(a), read(b)];
    fs::remove_dir_all(&out).unwrap();
    pair
}

#[test]
fn doc_unqualified_and_std_import_links() {
    let lib = "edition \"2027\"\n/// H.\nstruct Helper { a: u32 }\n/// P.\nstruct Point { x: u32, y: u32 }\n/// M.\nenum Mode { A, B }\n/// W.\ntype W = u32\n/// K.\nconst K: u32 = 3\n/// CF.\nconst fn my_cf(n: u32) -> u32 { return n + 1 }\n/// G.\nmy_g: u32\nimpl Point {\n    const ORIGIN: Point = Point::new(0, 0)\n    const fn new(x: u32, y: u32) -> Self { return Self { x: x, y: y } }\n    const fn sum(self) -> u32 { return self.x + self.y }\n}\nfn my_fn() { my_g += 1 }\n";
    let app = "//! Links: [`Helper`], [`K`], [`Point`], [`Mode`], [`W`], [`my_cf`], [`my_fn`], [`my_g`], [`Mode::B`], [`Point::sum`], [`Point::ORIGIN`], [`a::Hidden`], [`Local`].\nedition \"2027\"\nimport \"lib.rc\"\nimport \"aliased.rc\" as a\nconst Local: u32 = 2\nx: u32\nfn main() { x += 1 }\n";
    let aliased = "edition \"2027\"\nconst Hidden: u32 = 9\n";
    let dir = tree(
        "doc-unqual",
        &[("lib.rc", lib), ("aliased.rc", aliased), ("app.rc", app)],
    );
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 13 checked, 0 broken"]);
    let (md, html) = pages(dir.path(), "app");
    has(
        &md,
        &[
            "[`Helper`](lib.md#struct.Helper)",
            "[`Point::ORIGIN`](lib.md#const.Point.ORIGIN)",
            "[`a::Hidden`](aliased.md#const.Hidden)",
            "[`Local`](#const.Local)",
        ],
    );
    has(
        &html,
        &[
            "<a href=\"lib.html#struct.Helper\"><code>Helper</code></a>",
            "<a href=\"#const.Local\"><code>Local</code></a>",
        ],
    );
    let leak_src = app.replace("[`a::Hidden`]", "[`Hidden`]");
    fs::write(dir.path().join("app.rc"), leak_src).unwrap();
    let leak = doc(dir.path(), &["--check"]);
    assert_eq!(leak.code, Exit::Diagnostics);
    has(&leak.out, &["1 broken", "`Hidden`"]);

    let std_dir = tree(
        "doc-std",
        &[
            ("spec/lang/examples/scoped/prng.rc", STD_PRNG),
            (
                "app.rc",
                "//! Uses [`prng::WEYL`].\nedition \"2027\"\nimport \"std/prng.rc\" as prng\nx: u32\nfn main() { x += prng::WEYL }\n",
            ),
            (
                "bare.rc",
                "//! Uses [`WEYL`].\nedition \"2027\"\nimport \"std/prng.rc\"\ny: u32\nfn main() { y += WEYL }\n",
            ),
        ],
    );
    assert_eq!(doc(std_dir.path(), &["--check"]).code, Exit::Ok);
    let prng = "spec/lang/examples/scoped/prng";
    let [(md, html), (bmd, _)] = pages_pair(std_dir.path(), "app", "bare");
    has(&md, &[&format!("[`prng::WEYL`]({prng}.md#const.WEYL)")]);
    let w_html = format!("<a href=\"{prng}.html#const.WEYL\"><code>prng::WEYL</code></a>");
    has(&html, &[&w_html]);
    has(&bmd, &[&format!("[`WEYL`]({prng}.md#const.WEYL)")]);
}

#[test]
fn doc_transitive_links_and_non_leak_guards() {
    let mid =
        "edition \"2027\"\nimport \"leaf.rc\"\nimport \"hidden.rc\" as h\nconst NEAR: u32 = 4\n";
    let side = "edition \"2027\"\nimport \"leaf.rc\"\nconst SIDE: u32 = 8\n";
    let hidden = "edition \"2027\"\nconst SECRET: u32 = 5\n";
    let far = "//! Far: [`DEEP`], [`Point::sum`].\nedition \"2027\"\nimport \"top.rc\"\n";
    let dir = tree(
        "doc-trans",
        &[
            ("leaf.rc", LEAF),
            ("mid.rc", mid),
            ("side.rc", side),
            ("hidden.rc", hidden),
            ("top.rc", TOP),
            ("far.rc", far),
            ("spec/lang/examples/scoped/prng.rc", STD_PRNG),
        ],
    );
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 9 checked, 0 broken"]);
    let [(md, html), (fmd, _)] = pages_pair(dir.path(), "top", "far");
    has(
        &md,
        &[
            "[`DEEP`](leaf.md#const.DEEP)",
            "[`Mode::Active`](leaf.md#variant.Mode.Active)",
            "[`NEAR`](mid.md#const.NEAR)",
            "[`SIDE`](side.md#const.SIDE)",
        ],
    );
    has(
        &html,
        &["<a href=\"leaf.html#const.DEEP\"><code>DEEP</code></a>"],
    );
    has(
        &fmd,
        &[
            "[`DEEP`](leaf.md#const.DEEP)",
            "[`Point::sum`](leaf.md#constfn.Point.sum)",
        ],
    );
    let leak_src = TOP.replace("[`WEYL`]", "[`SECRET`]");
    fs::write(dir.path().join("top.rc"), leak_src).unwrap();
    let leak = doc(dir.path(), &["--check"]);
    assert_eq!(leak.code, Exit::Diagnostics);
    has(&leak.out, &["1 broken", "top.rc:1 (module): `SECRET`"]);
}

#[test]
fn doc_labeled_links_render_escape_and_check() {
    let labels = "//! See [the helper][`helper`] and [`h`][`helper`].\n//! Escape [a < b & c][`helper`] here.\n//! Nested [a [b][`helper`] and bare [`Mode`].\n//! Skip `[code][`helper`]`, [web](https://example.com) and [`helper`](x.md).\n//!\n//! ```text\n//! [fenced][`helper`]\n//! ```\n//!\n//!     [indented][`helper`]\nedition \"2027\"\n/// Mode with [the active one][`Mode::Active`].\nenum Mode { Idle, Active }\n/// Uses [a missing thing][`Missing`].\nfn helper() {}\n";
    let dir = tree("doc-labels", &[("labels.rc", labels)]);
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics);
    has(
        &r.out,
        &[
            "doc links: 7 checked, 1 broken",
            "labels.rc:14 (fn helper): `Missing`",
        ],
    );
    let (md, html) = pages(dir.path(), "labels");
    has(
        &md,
        &[
            "See [the helper](#fn.helper) and [`h`](#fn.helper).",
            "Escape [a < b & c](#fn.helper) here.",
            "Nested [a [b](#fn.helper) and bare [`Mode`](#enum.Mode).",
            "Mode with [the active one](#variant.Mode.Active).",
            "Uses [a missing thing][`Missing`].",
        ],
    );
    has(
        &html,
        &[
            "See <a href=\"#fn.helper\">the helper</a> and <a href=\"#fn.helper\"><code>h</code></a>.",
            "Escape <a href=\"#fn.helper\">a &lt; b &amp; c</a> here.",
            "<a href=\"#variant.Mode.Active\">the active one</a>",
        ],
    );
    assert!(!html.contains("a < b") && !html.contains("\">code</a>") && !md.contains("[fenced](#"));
    let fixed = labels.replace("[`Missing`]", "[`helper`]");
    fs::write(dir.path().join("labels.rc"), fixed).unwrap();
    let ok = doc(dir.path(), &["--check"]);
    assert_eq!(ok.code, Exit::Ok);
    has(&ok.out, &["doc links: 7 checked, 0 broken"]);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: non-core node doc search execution"]
fn doc_search_index_items_and_variants_in_single_node_run() {
    let dir = tree(
        "doc-search",
        &[
            ("values-lib.rc", LIBRARY),
            ("values.rc", VALUES_SRC),
            ("generic.rc", GENERIC_SRC),
            ("variants.rc", VARIANTS_SRC),
        ],
    );
    let out = dir.path().join("site");
    let r = doc(dir.path(), &["--out", out.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let index = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("<input type=\"search\" id=\"search\""));
    assert!(!index.contains("innerHTML"));
    let data = index
        .split("<script type=\"application/json\" id=\"search-index\">")
        .nth(1)
        .and_then(|rest| rest.split("</script>").next())
        .unwrap();
    has(
        data,
        &[
            r"\u003c/script\u003e\u003cimg src=x onerror=alert(1)\u003e",
            r"Module \u003cb\u003edocs\u003c/b\u003e \u0026 more.",
            r#""name":"Mode::Active","module":"variants.rc","href":"modules/variants.html#variant.Mode.Active""#,
            r#""name":"Op::Lt","module":"variants.rc","href":"modules/variants.html#variant.Op.Lt","summary":"Lt(Buf\u003c4\u003e)""#,
        ],
    );
    assert!(!data.contains('<') && !data.contains('>') && !data.contains('&'));
    let code = index
        .split("<script>\n")
        .nth(1)
        .and_then(|rest| rest.split("\n</script>").next())
        .unwrap();
    let script = dir.path().join("search.js");
    fs::write(&script, code).unwrap();
    let runner = dir.path().join("runner.cjs");
    fs::write(&runner, NODE_SEARCH_ALL).unwrap();
    let run = Command::new("node")
        .arg(&runner)
        .arg(out.join("index.html"))
        .arg(&script)
        .output()
        .expect("Node.js is required for doc search tests");
    assert!(
        run.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    let again = dir.path().join("again");
    let r2 = doc(dir.path(), &["--out", again.to_str().unwrap()]);
    assert_eq!(r2.code, Exit::Ok, "{r2:?}");
    assert_eq!(index, fs::read_to_string(again.join("index.html")).unwrap());
}
