#![doc = "Document highlight write kinds for memory xor, const fn assignments and `&mut self` method receivers, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use std::collections::BTreeMap;
use support::*;

const URI: &str = "file:///highlight-writes/main.rc";
const LIB_URI: &str = "file:///highlight-writes/lib.rc";
const LIB: &str = "edition \"2027\"\nstruct Q { n: u32 }\nimpl Q {\n  fn poke(&mut self) { self.n += 1 }\n  fn look(&self, out: &mut u32) { out += self.n }\n}\n";
const MAIN: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nstruct P { x: u32 }\nstruct A { inner: P }\ni: u32\nt: u32\np: P\na: A\npts: [P; 2]\nq: lib::Q\nimpl P {\n  fn bump(&mut self) { self.x += 1 }\n  fn peek(&self, out: &mut u32) { out += self.x }\n  fn bump_k<const K: u32>(&mut self) { self.x += K }\n  fn both(&mut self) { cant self.bump(); cant self.peek(&mut t) }\n}\nfn main() {\n  cant p.bump()\n  recant p.bump()\n  cant p.peek(&mut t)\n  cant pts[i].bump()\n  cant a.inner.bump()\n  cant p.bump_k::<2>()\n  cant q.poke()\n  cant q.look(&mut t)\n}\n";
const MEM: &str = "edition \"2027\"\nx: word\ni: word\nfn main() {\n  x ^= m[i]\n  x <=> m[i]\n}\n";
const CONST: &str = "edition \"2027\"\nstruct In { x: u32 }\nstruct S { x: u32, inner: In }\nout: u32\nconst fn f(v: u32, i: u32, j: u32) -> u32 {\n  let mut sum: u32 = 0\n  let mut arr: [u32; 2] = [0, 0]\n  let mut grid: [[u32; 2]; 2] = [[0, 0], [0, 0]]\n  let mut s: S = S { x: 0, inner: In { x: 0 } }\n  let mut pts: [S; 2] = [s, s]\n  sum = v\n  sum += 1\n  sum ^= v\n  arr[i] = v\n  grid[i][j] += v\n  s.x = v\n  pts[i].x += v\n  s.inner.x = v\n  sum + arr[0] + grid[0][0] + pts[0].x + s.get() + s.add(1)\n}\nconst OUT: u32 = f(1, 0, 1)\nimpl S {\n  const fn get(self) -> u32 { self.x }\n  const fn add(self, d: u32) -> u32 { self.x + d }\n}\nfn main() { out += OUT }\n";
const BROKEN: [&str; 10] = [
    "edition \"2027\"\nx: u32\nfn main() {\n  x ^= m[\n}\n",
    "edition \"2027\"\nx: u32\nfn main() {\n  x ^=\n}\n",
    "edition \"2027\"\nx: u32\nfn main() {\n  x <=> m[x\n}\n",
    "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn bump(&mut self) { self.x += 1 } }\np: P\nfn main() {\n  cant p.\n}\n",
    "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn bump(&mut self) { self.x += 1 } }\np: P\nfn main() {\n  cant p.bump(\n}\n",
    "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn bump(&mut \np: P\nfn main() {\n  cant p.bump()\n}\n",
    "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn bump<const K: u32 }\np: P\nfn main() {\n  recant p.bump::<()\n  cant p[.bump()\n}\n",
    "edition \"2027\"\nconst fn f(v: u32) -> u32 {\n  let mut s: u32 = 0\n  s =\n  s +=\n  s[ = v\n  s\n}\n",
    "edition \"2027\"\nconst fn f(v: u32) -> u32 {\n  let mut s: [u32; 2] = [0, 0]\n  s[v] ^=\n  s[v].x.\n  s. = v\n",
    "edition \"2027\"\np: u32\nfn main() {\n  cant p.missing()\n  cant .bump()\n  recant p..bump()\n}\n",
];

fn client() -> Client {
    let mut c = Client::start();
    c.initialize();
    c
}

fn locate(text: &str, pre: &str, name: &str) -> usize {
    let needle = format!("{pre}{name}");
    text.find(&needle)
        .unwrap_or_else(|| panic!("Missing {needle:?}"))
        + pre.len()
}

fn kinds(c: &mut Client, uri: &str, text: &str, offset: usize) -> BTreeMap<usize, usize> {
    c.result("textDocument/documentHighlight", at(uri, text, offset))
        .array()
        .unwrap()
        .iter()
        .map(|mark| {
            (
                byte(text, field(field(mark, "range"), "start")),
                field(mark, "kind").integer().unwrap(),
            )
        })
        .collect()
}

fn expect(c: &mut Client, uri: &str, text: &str, name: &str, wants: &[(&str, usize)]) {
    let cursor = locate(text, wants[0].0, name);
    let found = kinds(c, uri, text, cursor);
    for (pre, kind) in wants {
        let offset = locate(text, pre, name);
        assert_eq!(
            found.get(&offset),
            Some(kind),
            "{name} after {pre:?}: {found:?}"
        );
    }
    assert_eq!(found.len(), wants.len(), "{name}: {found:?}");
}

fn compiles(text: &str) -> bool {
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("/highlight-writes/main.rc"),
        text,
        &|_| Ok(LIB.into()),
    )
    .is_ok()
}

#[test]
fn sources_compile() {
    assert!(compiles(MAIN));
    assert!(compiles(MEM));
    assert!(compiles(CONST));
}

#[test]
fn memory_xor_and_exchange_write_the_place() {
    let mut c = client();
    c.open(URI, MEM);
    expect(
        &mut c,
        URI,
        MEM,
        "x",
        &[("\n", 3), ("\n  ", 3), ("m[i]\n  ", 3)],
    );
    expect(
        &mut c,
        URI,
        MEM,
        "i",
        &[("word\n", 3), ("x ^= m[", 2), ("x <=> m[", 2)],
    );
    c.close();
}

#[test]
fn const_fn_assignments_write_their_targets() {
    let mut c = client();
    c.open(URI, CONST);
    expect(
        &mut c,
        URI,
        CONST,
        "sum",
        &[
            ("let mut ", 3),
            ("\n  ", 3),
            ("= v\n  ", 3),
            ("+= 1\n  ", 3),
            ("s.inner.x = v\n  ", 2),
        ],
    );
    expect(
        &mut c,
        URI,
        CONST,
        "arr",
        &[("let mut ", 3), ("\n  ", 3), ("sum + ", 2)],
    );
    expect(
        &mut c,
        URI,
        CONST,
        "grid",
        &[("let mut ", 3), ("\n  ", 3), ("arr[0] + ", 2)],
    );
    expect(
        &mut c,
        URI,
        CONST,
        "pts",
        &[("let mut ", 3), ("\n  ", 3), ("grid[0][0] + ", 2)],
    );
    expect(
        &mut c,
        URI,
        CONST,
        "s",
        &[
            ("[0, 0]]\n  let mut ", 3),
            ("let mut pts: [S; 2] = [", 2),
            ("= [s, ", 2),
            ("+= v\n  ", 3),
            ("pts[i].x += v\n  ", 3),
            ("pts[0].x + ", 2),
            ("s.get() + ", 2),
        ],
    );
    expect(
        &mut c,
        URI,
        CONST,
        "i",
        &[("v: u32, ", 3), ("arr[", 2), ("grid[", 2), ("pts[", 2)],
    );
    expect(&mut c, URI, CONST, "j", &[("i: u32, ", 3), ("grid[i][", 2)]);
    expect(
        &mut c,
        URI,
        CONST,
        "v",
        &[
            ("const fn f(", 3),
            ("sum = ", 2),
            ("sum ^= ", 2),
            ("arr[i] = ", 2),
            ("grid[i][j] += ", 2),
            ("s.x = ", 2),
            ("pts[i].x += ", 2),
            ("s.inner.x = ", 2),
        ],
    );
    let fields = kinds(&mut c, URI, CONST, locate(CONST, "\n  s.", "x"));
    for (pre, kind) in [
        ("struct S { ", 3),
        ("\n  s.", 3),
        ("pts[i].", 3),
        ("get(self) -> u32 { self.", 2),
        ("+ pts[0].", 2),
    ] {
        let offset = locate(CONST, pre, "x");
        assert_eq!(fields.get(&offset), Some(&kind), "{pre:?}: {fields:?}");
    }
    let nested = kinds(&mut c, URI, CONST, locate(CONST, "s.", "inner.x = v"));
    assert_eq!(
        nested.get(&locate(CONST, "\n  s.", "inner.x = v")),
        Some(&3),
        "{nested:?}"
    );
    let inner = kinds(&mut c, URI, CONST, locate(CONST, "s.inner.", "x = v"));
    assert_eq!(
        inner.get(&locate(CONST, "s.inner.", "x = v")),
        Some(&3),
        "{inner:?}"
    );
    c.close();
}

#[test]
fn mutable_self_methods_write_their_receiver() {
    let mut c = client();
    c.open(LIB_URI, LIB);
    c.open(URI, MAIN);
    expect(
        &mut c,
        URI,
        MAIN,
        "p",
        &[
            ("\n", 3),
            ("\n  cant ", 3),
            ("recant ", 3),
            ("recant p.bump()\n  cant ", 2),
            (
                "bump()\n  cant p.peek(&mut t)\n  cant pts[i].bump()\n  cant a.inner.bump()\n  cant ",
                3,
            ),
        ],
    );
    expect(&mut c, URI, MAIN, "pts", &[("\n", 3), ("cant ", 3)]);
    expect(&mut c, URI, MAIN, "i", &[("}\n", 3), ("cant pts[", 2)]);
    expect(&mut c, URI, MAIN, "a", &[("\n", 3), ("cant ", 3)]);
    expect(
        &mut c,
        URI,
        MAIN,
        "inner",
        &[("struct A { ", 3), ("cant a.", 3)],
    );
    expect(
        &mut c,
        URI,
        MAIN,
        "q",
        &[("\n", 3), ("cant ", 3), ("poke()\n  cant ", 2)],
    );
    expect(
        &mut c,
        URI,
        MAIN,
        "t",
        &[
            ("\n", 3),
            ("self.peek(&mut ", 3),
            ("p.peek(&mut ", 3),
            ("q.look(&mut ", 3),
        ],
    );
    c.close();
}

#[test]
fn self_receivers_and_method_names() {
    let mut c = client();
    c.open(LIB_URI, LIB);
    c.open(URI, MAIN);
    let own = kinds(&mut c, URI, MAIN, locate(MAIN, "cant ", "self.bump"));
    assert_eq!(
        own.get(&locate(MAIN, "cant ", "self.bump")),
        Some(&3),
        "{own:?}"
    );
    assert_eq!(
        own.get(&locate(MAIN, "cant ", "self.peek")),
        Some(&2),
        "{own:?}"
    );
    expect(
        &mut c,
        URI,
        MAIN,
        "bump",
        &[
            ("fn ", 3),
            ("cant self.", 2),
            ("cant p.", 2),
            ("recant p.", 2),
            ("pts[i].", 2),
            ("a.inner.", 2),
        ],
    );
    expect(
        &mut c,
        URI,
        MAIN,
        "peek",
        &[("fn ", 3), ("cant self.", 2), ("cant p.", 2)],
    );
    expect(&mut c, URI, MAIN, "bump_k", &[("fn ", 3), ("cant p.", 2)]);
    expect(&mut c, URI, MAIN, "poke", &[("cant q.", 2)]);
    expect(&mut c, URI, MAIN, "look", &[("cant q.", 2)]);
    c.close();
}

#[test]
fn const_fn_methods_keep_their_receiver_read() {
    let mut c = client();
    c.open(URI, CONST);
    let marks = kinds(&mut c, URI, CONST, locate(CONST, "+ ", "s.get()"));
    for (pre, name) in [("+ ", "s.get()"), ("+ ", "s.add(1)")] {
        assert_eq!(
            marks.get(&locate(CONST, pre, name)),
            Some(&2),
            "{name}: {marks:?}"
        );
    }
    expect(&mut c, URI, CONST, "get", &[("const fn ", 3), ("+ s.", 2)]);
    expect(&mut c, URI, CONST, "add", &[("const fn ", 3), ("+ s.", 2)]);
    c.close();
}

#[test]
fn broken_calls_and_assignments_survive() {
    let mut c = client();
    for (index, text) in BROKEN.iter().enumerate() {
        let uri = format!("file:///highlight-writes/broken{index}.rc");
        c.open(&uri, text);
        for offset in 0..=text.len() {
            let found = c.result("textDocument/documentHighlight", at(&uri, text, offset));
            assert!(found.array().is_some(), "{index}@{offset}: {found:?}");
        }
    }
    c.close();
}
