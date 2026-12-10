#![doc = "`recant doc` v4 (#1650): intra-doc links through transitive unqualified imports, `[label][`Target`]` links, and enum variants in the offline search index, against the real `recant` binary."]

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const LEAF: &str = r#"edition "2027"
/// Deep constant.
const DEEP: u32 = 1
/// Mode.
enum Mode { Idle, Active }
/// Point.
struct Point { x: u32, y: u32 }
impl Point {
    /// Sum.
    const fn sum(self) -> u32 { return self.x + self.y }
}
"#;

const MID: &str = r#"edition "2027"
import "leaf.rc"
import "hidden.rc" as h
/// Near constant.
const NEAR: u32 = 4
"#;

const SIDE: &str = r#"edition "2027"
import "leaf.rc"
/// Side constant.
const SIDE: u32 = 8
"#;

const HIDDEN: &str = "edition \"2027\"\n/// Only through an alias.\nconst SECRET: u32 = 5\n";

const TOP: &str = r#"//! Links: [`DEEP`], [`Mode::Active`], [`Point::sum`], [`NEAR`],
//! [`SIDE`], [`LOCAL`], [`WEYL`].
edition "2027"
import "mid.rc"
import "side.rc"
import "std/prng.rc"
/// Local wins.
const LOCAL: u32 = 6
x: u32
fn main() { x += 1 }
"#;

const STD_PRNG: &str = "edition \"2027\"\n/// Weyl increment.\nconst WEYL: u32 = 0x9E3779B9\n";

const LABELS: &str = r#"//! See [the helper][`helper`] and [`h`][`helper`].
//! Escape [a < b & c][`helper`] here.
//! Then [not a link] and [the helper][`helper`] again.
//! Nested [a [b][`helper`] and bare [`Mode`].
//! Skip `[code][`helper`]`, [web](https://example.com) and [`helper`](x.md).
//!
//! ```text
//! [fenced][`helper`]
//! ```
//!
//!     [indented][`helper`]
edition "2027"
/// Mode with [the active one][`Mode::Active`].
enum Mode { Idle, Active }
/// Uses [a missing thing][`Missing`].
fn helper() {}
"#;

const VARIANTS: &str = r#"//! Variant search.
edition "2027"
/// Mode.
enum Mode { Idle, Active }
/// Shape.
enum Shape { Dot, Circle(u32), Rect { w: u32, h: u32 } }
/// Buffer.
struct Buf<const N: u32> { a: u32 }
/// Op.
enum Op { Lt(Buf<4>), Note }
fn main() {}
"#;

const NODE: &str = r#"const fs = require('node:fs');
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
    addEventListener(k, f) { this.listeners[k] = f; } };
}
const nodes = { search: el(), 'search-results': el(), 'search-index': el() };
nodes['search-index'].textContent = data;
global.document = { getElementById: (id) => nodes[id], createElement: () => el() };
new Function(code)();
function query(q) {
  nodes.search.value = q;
  nodes.search.listeners.input();
  return nodes['search-results'].children.map((li) => ({
    kind: li.children[0].textContent, name: li.children[1].textContent,
    href: li.children[1].attrs.href, meta: li.children[2].textContent }));
}
function anchored(href) {
  const [file, anchor] = href.split('#');
  const page = fs.readFileSync(path.join(root, file), 'utf8');
  assert.ok(page.includes(`id="${anchor}"`), `missing #${anchor} in ${file}`);
}
const active = query('Active');
assert.equal(active[0].kind, 'variant');
assert.equal(active[0].name, 'Mode::Active');
assert.equal(active[0].href, 'modules/variants.html#variant.Mode.Active');
anchored(active[0].href);
assert.equal(query('Mode::Active')[0].name, 'Mode::Active');
const all = query('variant');
const names = all.filter((h) => h.kind === 'variant').map((h) => h.name).sort();
assert.deepEqual(names, ['Mode::Active', 'Mode::Idle', 'Op::Lt', 'Op::Note',
  'Shape::Circle', 'Shape::Dot', 'Shape::Rect']);
for (const h of all.filter((h) => h.kind === 'variant')) anchored(h.href);
const rect = query('Shape::Rect')[0];
assert.equal(rect.href, 'modules/variants.html#variant.Shape.Rect');
assert.ok(rect.meta.includes('Rect { w: u32, h: u32 }'), rect.meta);
assert.ok(query('Circle')[0].meta.includes('Circle(u32)'));
assert.ok(query('Op::Lt')[0].meta.includes('Lt(Buf<4>)'));
console.log('ok');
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

fn lacks(text: &str, parts: &[&str]) {
    for p in parts {
        assert!(!text.contains(p), "unexpected {p:?} in:\n{text}");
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

fn transitive() -> Temp {
    tree(
        "doc-v4-transitive",
        &[
            ("leaf.rc", LEAF),
            ("mid.rc", MID),
            ("hidden.rc", HIDDEN),
            ("top.rc", TOP),
            ("side.rc", SIDE),
            ("spec/lang/examples/scoped/prng.rc", STD_PRNG),
        ],
    )
}

#[test]
fn doc_v4_transitive_unqualified_imports_resolve() {
    let dir = transitive();
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 7 checked, 0 broken"]);
    let prng = "spec/lang/examples/scoped/prng";
    let (md, html) = pages(dir.path(), "top");
    has(
        &md,
        &[
            "[`DEEP`](leaf.md#const.DEEP)",
            "[`Mode::Active`](leaf.md#variant.Mode.Active)",
            "[`Point::sum`](leaf.md#constfn.Point.sum)",
            "[`NEAR`](mid.md#const.NEAR)",
            "[`SIDE`](side.md#const.SIDE)",
            "[`LOCAL`](#const.LOCAL)",
            &format!("[`WEYL`]({prng}.md#const.WEYL)"),
        ],
    );
    has(
        &html,
        &[
            "<a href=\"leaf.html#const.DEEP\"><code>DEEP</code></a>",
            "<a href=\"leaf.html#variant.Mode.Active\"><code>Mode::Active</code></a>",
            "<a href=\"side.html#const.SIDE\"><code>SIDE</code></a>",
        ],
    );
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v4_three_hops_and_aliased_imports_do_not_leak() {
    let dir = transitive();
    let three = "//! Far: [`DEEP`], [`Point::sum`].\nedition \"2027\"\nimport \"top.rc\"\n";
    fs::write(dir.path().join("far.rc"), three).unwrap();
    let (md, _) = pages(dir.path(), "far");
    has(
        &md,
        &[
            "[`DEEP`](leaf.md#const.DEEP)",
            "[`Point::sum`](leaf.md#constfn.Point.sum)",
        ],
    );
    let leak = TOP.replace("[`WEYL`]", "[`SECRET`]");
    fs::write(dir.path().join("top.rc"), leak).unwrap();
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(&r.out, &["1 broken", "top.rc:2 (module): `SECRET`"]);
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v4_labeled_links_render_and_check() {
    let dir = tree("doc-v4-labels", &[("labels.rc", LABELS)]);
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "doc links: 8 checked, 1 broken",
            "labels.rc:15 (fn helper): `Missing`",
        ],
    );
    let (md, html) = pages(dir.path(), "labels");
    has(
        &md,
        &[
            "See [the helper](#fn.helper) and [`h`](#fn.helper).",
            "Escape [a < b & c](#fn.helper) here.",
            "Then [not a link] and [the helper](#fn.helper) again.",
            "Nested [a [b](#fn.helper) and bare [`Mode`](#enum.Mode).",
            "Skip `[code][`helper`]`, [web](https://example.com) and [`helper`](x.md).",
            "[fenced][`helper`]",
            "    [indented][`helper`]",
            "Mode with [the active one](#variant.Mode.Active).",
            "Uses [a missing thing][`Missing`].",
        ],
    );
    has(
        &html,
        &[
            "See <a href=\"#fn.helper\">the helper</a> and <a href=\"#fn.helper\"><code>h</code></a>.",
            "Escape <a href=\"#fn.helper\">a &lt; b &amp; c</a> here.",
            "Then [not a link] and <a href=\"#fn.helper\">the helper</a> again.",
            "Nested [a <a href=\"#fn.helper\">b</a> and bare <a href=\"#enum.Mode\"><code>Mode</code></a>.",
            "<a href=\"#variant.Mode.Active\">the active one</a>",
            "Uses [a missing thing][`Missing`].",
            "[fenced][`helper`]",
        ],
    );
    lacks(
        &html,
        &["a < b", "\">code</a>", "\">web</a>", "\">fenced</a>"],
    );
    lacks(&md, &["[code](#", "[fenced](#", "[indented](#", "[web](#"]);
    let fixed = LABELS.replace("[`Missing`]", "[`helper`]");
    fs::write(dir.path().join("labels.rc"), fixed).unwrap();
    let r = doc(dir.path(), &["--check"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    has(&r.out, &["doc links: 8 checked, 0 broken"]);
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v4_variants_in_search_index_run_in_node() {
    let dir = tree("doc-v4-variants", &[("variants.rc", VARIANTS)]);
    let out = dir.path().join("site");
    let r = doc(dir.path(), &["--out", out.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let index = fs::read_to_string(out.join("index.html")).unwrap();
    let data = index
        .split("<script type=\"application/json\" id=\"search-index\">")
        .nth(1)
        .and_then(|rest| rest.split("</script>").next())
        .unwrap();
    has(
        data,
        &[
            r#"{"kind":"variant","name":"Mode::Active","module":"variants.rc","href":"modules/variants.html#variant.Mode.Active","summary":"Active"}"#,
            r#""name":"Op::Lt","module":"variants.rc","href":"modules/variants.html#variant.Op.Lt","summary":"Lt(Buf\u003c4\u003e)"}"#,
            r#""name":"Shape::Rect","module":"variants.rc","href":"modules/variants.html#variant.Shape.Rect","summary":"Rect { w: u32, h: u32 }"}"#,
        ],
    );
    assert!(!data.contains('<') && !data.contains('>') && !data.contains('&'));
    let page = fs::read_to_string(out.join("modules/variants.html")).unwrap();
    has(
        &page,
        &["id=\"variant.Mode.Active\"", "id=\"variant.Shape.Rect\""],
    );
    let code = index
        .split("<script>\n")
        .nth(1)
        .and_then(|rest| rest.split("\n</script>").next())
        .unwrap();
    let script = dir.path().join("search.js");
    fs::write(&script, code).unwrap();
    let check = Command::new("node").arg("--check").arg(&script).output();
    let check = check.expect("Node.js is required for doc search tests");
    assert!(check.status.success(), "{check:?}");
    let runner = dir.path().join("runner.cjs");
    fs::write(&runner, NODE).unwrap();
    let run = Command::new("node")
        .arg(&runner)
        .arg(out.join("index.html"))
        .arg(&script)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    fs::remove_dir_all(dir.path()).unwrap();
}
