//! `recant doc` v2 (#1357): `const fn`s, `const assert`s, evaluated constant
//! values and the offline search index, against the real `recant` binary.

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const LIBRARY: &str = "edition \"2027\"\n/// Base value.\nconst BASE: u32 = 7\n";

const SOURCE: &str = r#"//! Module <b>docs</b> & more.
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

const NODE_SEARCH: &str = r#"const fs = require('node:fs');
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
new Function(code)();
const items = JSON.parse(data);
for (const item of items) {
  const [file, anchor] = item.href.split('#');
  const page = fs.readFileSync(path.join(root, file), 'utf8');
  if (anchor) assert.ok(page.includes(`id="${anchor}"`), `missing #${anchor} in ${file}`);
}
const kinds = new Set(items.map((i) => i.kind));
for (const k of ['module', 'const', 'struct', 'enum', 'const fn', 'const assert', 'global', 'fn', 'type', 'array']) {
  assert.ok(kinds.has(k), `kind ${k}`);
}
function query(q) {
  nodes.search.value = q;
  nodes.search.listeners.input();
  return nodes['search-results'].children.map((li) => ({
    kind: li.children[0].textContent, name: li.children[1].textContent,
    href: li.children[1].attrs.href, meta: li.children[2].textContent }));
}
const norm = query('norm2');
assert.equal(norm[0].name, 'Point::norm2');
assert.equal(norm[0].kind, 'const fn');
assert.equal(norm[0].href, 'modules/values.html#constfn.Point.norm2');
const xss = query('onerror');
assert.equal(xss[0].kind, 'const assert');
assert.ok(xss[0].meta.includes('</script><img src=x onerror=alert(1)>'));
assert.equal(query('const fn cap')[0].name, 'Buf::cap');
assert.equal(query('').length, 0);
assert.equal(query('Alias')[0].kind, 'type');
console.log('ok', items.length);
"#;

fn write_sources(dir: &Path) {
    fs::write(dir.join("values-lib.rc"), LIBRARY).unwrap();
    fs::write(dir.join("values.rc"), SOURCE).unwrap();
    fs::write(
        dir.join("generic.rc"),
        "edition \"2027\"\n/// Word alias.\ntype Alias = u32\ntable: [u32; 4]\nstruct Buf<const K: u32> { data: [u32; K] }\nimpl<const K: u32> Buf<K> {\n    /// Capacity.\n    const fn cap(self) -> u32 { return K }\n}\nfn main() {}\n",
    )
    .unwrap();
}

fn doc(args: &[&str]) -> String {
    let result = recant(args);
    assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    result.out
}

#[test]
fn doc_v2_json_const_fns_asserts_and_values() {
    let dir = Temp::new("doc-v2-json");
    fs::create_dir(dir.path()).unwrap();
    write_sources(dir.path());
    let file = dir.path().join("values.rc");
    let out = doc(&["doc", file.to_str().unwrap(), "--json"]);
    for want in [
        r#"{"name":"fib","signature":"const fn fib(n: u32) -> u32","doc":"Fibonacci.","line":8}"#,
        r#"{"name":"shift","signature":"const fn shift<const K: u32>(x: u32) -> u32","doc":"Generic offset.","line":20}"#,
        r#"{"name":"Point::new","signature":"const fn new(x: u32, y: u32) -> Self","doc":"Make a point.","line":37}"#,
        r#"{"name":"Point::norm2","signature":"const fn norm2(self) -> u32","doc":null,"line":38}"#,
        r#"{"name":"Point::bump","signature":"const fn bump(mut self) -> Self","doc":null,"line":39}"#,
        r#"{"name":"Op::eval","signature":"const fn eval(self) -> u32","doc":null,"line":44}"#,
        r#""const_asserts":[{"expr":"TOTAL == 55","message":"</script><img src=x onerror=alert(1)>","doc":"Must hold.","line":30},{"expr":"N > 0","message":null,"doc":null,"line":31}]"#,
        r#"{"name":"N","expr":"42","value":"42","doc":"Answer.","line":22}"#,
        r#"{"name":"TOTAL","expr":"fib(10)","value":"55","doc":null,"line":23}"#,
        r#"{"name":"P","expr":"Point::new(3, 4)","value":"Point { x: 3, y: 4 }""#,
        r#"{"name":"ARR","expr":"[N, 2, 3]","value":"[42, 2, 3]""#,
        r#"{"name":"OP","expr":"Op::Add { a: 3, b: 4 }","value":"Op::Add { a: 3, b: 4 }""#,
        r#"{"name":"IMPORTED","expr":"lib::BASE + 1","value":"8""#,
        r#"{"name":"Point::ORIGIN","expr":"Point::new(0, 0)","value":"Point { x: 0, y: 0 }""#,
    ] {
        assert!(out.contains(want), "missing {want}\n{out}");
    }
    assert!(!out.contains("inner body assert"), "{out}");
    let generic = dir.path().join("generic.rc");
    let generic = doc(&["doc", generic.to_str().unwrap(), "--json"]);
    let want = r#""const_fns":[{"name":"Buf::cap","signature":"impl<const K: u32> Buf<K>\nconst fn cap(self) -> u32","doc":"Capacity.","line":8}]"#;
    assert!(generic.contains(want), "{generic}");
    assert!(out.contains(r#""procedures":[{"name":"main""#), "{out}");
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v2_markdown_and_html_sections() {
    let dir = Temp::new("doc-v2-md");
    fs::create_dir(dir.path()).unwrap();
    write_sources(dir.path());
    let file = dir.path().join("values.rc");
    let md = doc(&["doc", file.to_str().unwrap()]);
    for want in [
        "## Const Functions",
        "### `Point::bump`\n\n```recant\nconst fn bump(mut self) -> Self\n```",
        "const fn shift<const K: u32>(x: u32) -> u32",
        "## Compile-Time Assertions",
        "- line 30: `const assert TOTAL == 55` — </script><img src=x onerror=alert(1)> (Must hold.)",
        "- line 31: `const assert N > 0`\n",
        "| `N` | `42` | Answer. |",
        "| `TOTAL` | `fib(10)` → `55` |",
        "| `P` | `Point::new(3, 4)` → `Point { x: 3, y: 4 }` |",
        "| `ARR` | `[N, 2, 3]` → `[42, 2, 3]` |",
        "| `OP` | `Op::Add { a: 3, b: 4 }` |",
        "| `IMPORTED` | `lib::BASE + 1` → `8` |",
    ] {
        assert!(md.contains(want), "missing {want}\n{md}");
    }
    let html = doc(&["doc", file.to_str().unwrap(), "--format", "html"]);
    for want in [
        "<tr id=\"const.TOTAL\"><td><code>TOTAL</code></td><td><code>fib(10)</code> &rarr; <code class=\"value\">55</code></td>",
        "<tr id=\"const.N\"><td><code>N</code></td><td><code>42</code></td>",
        "<section class=\"card\" id=\"constfn.Point.norm2\">",
        "<li id=\"assert.1\">line 30 <code>const assert TOTAL == 55</code> &mdash; &lt;/script&gt;&lt;img src=x onerror=alert(1)&gt;",
        "<h2>Compile-Time Assertions</h2>",
    ] {
        assert!(html.contains(want), "missing {want}\n{html}");
    }
    assert!(!html.contains("</script><img"), "{html}");
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v2_search_index_runs_in_node() {
    let dir = Temp::new("doc-v2-src");
    fs::create_dir(dir.path()).unwrap();
    write_sources(dir.path());
    let out = dir.path().join("site");
    doc(&[
        "doc",
        dir.path().to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    let index = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        index.contains("<input type=\"search\" id=\"search\""),
        "{index}"
    );
    assert!(!index.contains("innerHTML"), "{index}");
    let data = index
        .split("<script type=\"application/json\" id=\"search-index\">")
        .nth(1)
        .and_then(|rest| rest.split("</script>").next())
        .unwrap();
    assert!(data.contains(r"\u003c/script\u003e\u003cimg src=x onerror=alert(1)\u003e"));
    assert!(data.contains(r"Module \u003cb\u003edocs\u003c/b\u003e \u0026 more."));
    assert!(!data.contains('<') && !data.contains('>') && !data.contains('&'));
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
    fs::write(&runner, NODE_SEARCH).unwrap();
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
    let again = dir.path().join("again");
    doc(&[
        "doc",
        dir.path().to_str().unwrap(),
        "--out",
        again.to_str().unwrap(),
    ]);
    assert_eq!(index, fs::read_to_string(again.join("index.html")).unwrap());
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn doc_v2_generic_impl_const_fn_beside_record_enum() {
    let dir = Temp::new("doc-v2-generic-enum");
    fs::create_dir(dir.path()).unwrap();
    let file = dir.path().join("both.rc");
    fs::write(
        &file,
        "edition \"2027\"\n/// Fixed buffer.\nstruct Buf<const N: u32> { data: [u32; N] }\n/// Operation.\nenum Op { Nop, Add { a: u32, b: u32 } }\nconst SUM: u32 = Op::eval(Op::Add { a: 3, b: 4 }) + Buf::<4>::cap()\nb: Buf<4>\nx: u32\nimpl<const N: u32> Buf<N> {\n    /// Capacity.\n    const fn cap() -> u32 { N }\n    fn fill(&mut self) { self.data[0] += N }\n}\nimpl Op {\n    const fn eval(self) -> u32 { match self { Self::Add { a, b } => a + b, Self::Nop => 0 } }\n}\nfn main() { x += SUM }\n// run: [0, 0] -> [11, 0]\n",
    )
    .unwrap();
    let path = file.to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both"],
        vec!["fmt", path],
        vec!["mir", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let out = doc(&["doc", path, "--json"]);
    for want in [
        r#"{"name":"Buf::cap","signature":"impl<const N: u32> Buf<N>\nconst fn cap() -> u32","doc":"Capacity.","line":11}"#,
        r#"{"name":"Op::eval","signature":"const fn eval(self) -> u32","doc":null,"line":15}"#,
        r#""variants":["Nop","Add { a: u32, b: u32 }"]"#,
        r#"{"name":"SUM","expr":"Op::eval(Op::Add { a: 3, b: 4 }) + Buf::<4>::cap()","value":"11""#,
        r#""signature":"struct Buf<const N: u32>""#,
    ] {
        assert!(out.contains(want), "missing {want}\n{out}");
    }
    let markdown = dir.path().join("out");
    doc(&["doc", path, "--out", markdown.to_str().unwrap()]);
    fs::remove_dir_all(dir.path()).unwrap();
}
