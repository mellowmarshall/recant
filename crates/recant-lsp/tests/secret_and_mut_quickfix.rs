#![doc = "Quick fixes that mark a public flow target `secret` and make an assigned const fn binding `mut`, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///secret-mut-quickfix/main.rc";
const LIB_URI: &str = "file:///secret-mut-quickfix/lib.rc";

const LIB: &str = "edition \"2027\"
struct LP { x: u32, y: u32 }
const fn lf(n: u32) -> u32 {
  n += 1
  n
}
";

const HEAD: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
struct Outer { p: Point, n: u32 }
enum Mode { A, B }
enum Opt { No, Yes(u32) }
sx: secret u32
sm: secret Mode
sp: secret Point
out: u32
sout: secret u32
";

const LEGACY: &str = "struct Point { u32 x, u32 y }
enum Mode { A, B }
secret u32 sx
secret u32 sout
u32 out
";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c
}

fn open(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].clone()
}

fn fixes(c: &mut Client, text: &str) -> Vec<(String, String)> {
    assert_ne!(open(c, text), Json::Array(vec![]), "{text}");
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    put(
        &mut params,
        "context",
        object([
            ("diagnostics", Json::Array(vec![])),
            ("only", Json::Array(vec![string("quickfix")])),
        ]),
    );
    let offered = c.result("textDocument/codeAction", params);
    let mut found = Vec::new();
    for action in offered.array().unwrap() {
        let Some(edit) = action.get("edit") else {
            continue;
        };
        let edits = field(field(edit, "changes"), URI);
        let edited = apply(text, edits);
        assert!(!edited.contains("declassify"), "{edited}");
        assert!(!edited.contains("secret secret"), "{edited}");
        assert!(!edited.contains("mut mut"), "{edited}");
        assert_eq!(open(c, &edited), Json::Array(vec![]), "{edited}");
        found.push((field(action, "title").str().unwrap().to_owned(), edited));
    }
    found
}

fn fixed(c: &mut Client, text: &str, title: &str, written: &str) -> String {
    let found = fixes(c, text);
    assert_eq!(found.len(), 1, "{text}: {found:?}");
    let (offered, edited) = &found[0];
    assert_eq!(offered, title, "{text}");
    assert!(edited.contains(written), "{written}: {edited}");
    edited.clone()
}

fn unfixed(c: &mut Client, text: &str) {
    assert_eq!(fixes(c, text), Vec::new(), "{text}");
}

#[test]
fn modern_declarations_are_marked_secret() {
    let mut c = start();
    for (decls, body, name, written) in [
        ("y: u32\n", "y ^= sx", "y", "\ny: secret u32\n"),
        ("y: u32\n", "y ^= sx\n  y ^= sout", "y", "\ny: secret u32\n"),
        (
            "sx64: secret u64\ny: u64\n",
            "y ^= sx64",
            "y",
            "\ny: secret u64\n",
        ),
        (
            "si64: secret i64\ny: i64\n",
            "y ^= si64",
            "y",
            "\ny: secret i64\n",
        ),
        (
            "p: Point\nimpl Point { fn foo(&mut self, o: &u32) { sout ^= o } }\n",
            "cant p.foo(sx)",
            "o",
            "o: &secret u32",
        ),
        (
            "impl Point { fn bar(o: &u32) { sout ^= o } }\n",
            "cant Point::bar(sx)",
            "o",
            "o: &secret u32",
        ),
        ("y: u32\n", "y <=> sx", "y", "\ny: secret u32\n"),
        ("a: [u32; 4]\n", "a[0] ^= sx", "a", "\na: secret [u32; 4]\n"),
        ("p: Point\n", "p.x ^= sx", "p", "\np: secret Point\n"),
        ("md: Mode\n", "md.tag ^= sx", "md", "\nmd: secret Mode\n"),
        ("md: Mode\n", "md <=> sm", "md", "\nmd: secret Mode\n"),
        (
            "t: (u32, u32)\n",
            "t.0 ^= sx",
            "t",
            "\nt: secret (u32, u32)\n",
        ),
        (
            "",
            "with { let sv: u32 = sx } do { out += 1 }",
            "sv",
            "let sv: secret u32 = sx }",
        ),
        (
            "",
            "with { let sv = sx } do { out += 1 }",
            "sv",
            "let sv: secret u32 = sx }",
        ),
        (
            "",
            "with { let b = sx == 0 } do { out += 1 }",
            "b",
            "let b: secret bool = sx == 0 }",
        ),
        (
            "",
            "with { let e = sm } do { out += 1 }",
            "e",
            "let e: secret Mode = sm }",
        ),
        (
            "",
            "with { let e: Mode = sm } do { out += 1 }",
            "e",
            "let e: secret Mode = sm }",
        ),
        (
            "",
            "with { let u32 sv = sx } do { out += 1 }",
            "sv",
            "let secret u32 sv = sx }",
        ),
        (
            "",
            "local sv: u32 = sx { skip } delocal sv = sx",
            "sv",
            "local sv: secret u32 = sx { skip }",
        ),
        (
            "",
            "local sv = sx { skip } delocal sv = sx",
            "sv",
            "local sv: secret u32 = sx { skip }",
        ),
        (
            "fn f(o: &mut u32) { o ^= sx }\n",
            "cant f(sout)",
            "o",
            "fn f(o: &mut secret u32) {",
        ),
        (
            "fn f(o: &u32) { sout ^= o }\n",
            "cant f(sx)",
            "o",
            "fn f(o: &secret u32) {",
        ),
        (
            "fn f(q: &mut Point) { q.x += 1 }\n",
            "cant f(sp)",
            "q",
            "fn f(q: &mut secret Point) {",
        ),
        (
            "y: u32\nfn f(o: &mut secret u32) { o ^= sx }\n",
            "cant f(y)",
            "y",
            "\ny: secret u32\n",
        ),
    ] {
        let text = format!("{HEAD}{decls}fn main() {{ {body} }}\n");
        let title = format!("Mark `{name}` as secret");
        fixed(&mut c, &text, &title, written);
    }
    c.close();
}

#[test]
fn legacy_declarations_are_marked_secret() {
    let mut c = start();
    for (decls, body, name, written) in [
        ("u32 y\n", "y ^= sx", "y", "\nsecret u32 y\n"),
        (
            "array u32 a[4]\n",
            "a[0] ^= sx",
            "a",
            "\nsecret array u32 a[4]\n",
        ),
        (
            "struct Point p\n",
            "p.x ^= sx",
            "p",
            "\nsecret struct Point p\n",
        ),
        (
            "enum Mode md\n",
            "md.tag ^= sx",
            "md",
            "\nsecret enum Mode md\n",
        ),
        (
            "",
            "local u32 sv = sx do out += 1 delocal sv = sx",
            "sv",
            "local secret u32 sv = sx do",
        ),
        (
            "",
            "local sv = sx do out += 1 delocal sv = sx",
            "sv",
            "local secret sv = sx do",
        ),
        (
            "",
            "with let sv = sx do out += 1 end",
            "sv",
            "with let secret sv = sx do",
        ),
        (
            "procedure f(u32 o)\n  o ^= sx\n",
            "call f(sout)",
            "o",
            "procedure f(secret u32 o)\n",
        ),
        (
            "procedure f(&mut u32 o)\n  o ^= sx\n",
            "call f(sout)",
            "o",
            "procedure f(secret &mut u32 o)\n",
        ),
        (
            "procedure f(&u32 o)\n  sout ^= o\n",
            "call f(sx)",
            "o",
            "procedure f(secret &u32 o)\n",
        ),
    ] {
        let text = format!("{LEGACY}{decls}procedure main\n  {body}\n");
        let title = format!("Mark `{name}` as secret");
        fixed(&mut c, &text, &title, written);
    }
    c.close();
}

#[test]
fn branched_struct_marks_the_written_field() {
    let mut c = start();
    let text = format!(
        "{HEAD}p: Point\nfn main() {{ p.x ^= sx; if p.y == 0 {{ out += 1 }} fi p.y == 0 }}\n"
    );
    fixed(
        &mut c,
        &text,
        "Mark field `Point.x` as secret",
        "struct Point { x: secret u32, y: u32 }",
    );
    let text = format!(
        "{HEAD}o: Outer\nfn main() {{ o.p.x ^= sx; if o.n == 0 {{ out += 1 }} fi o.n == 0 }}\n"
    );
    fixed(
        &mut c,
        &text,
        "Mark field `Point.x` as secret",
        "struct Point { x: secret u32, y: u32 }",
    );
    let text = format!(
        "{HEAD}o: Outer\nfn main() {{ o.p.x ^= sx; if o.p.y == 0 {{ out += 1 }} fi o.p.y == 0 }}\n"
    );
    fixed(
        &mut c,
        &text,
        "Mark field `Point.x` as secret",
        "struct Point { x: secret u32, y: u32 }",
    );
    let text = format!(
        "{LEGACY}struct Point p\nprocedure main\n  p.x ^= sx;\n  if p.y == 0 then out += 1 else skip fi p.y == 0\n"
    );
    fixed(
        &mut c,
        &text,
        "Mark field `Point.x` as secret",
        "struct Point { secret u32 x, u32 y }",
    );
    c.close();
}

#[test]
fn unsound_or_foreign_secret_marks_are_withheld() {
    let mut c = start();
    for text in [
        format!("{HEAD}y: u32\nfn main() {{ y ^= sx; if y == 0 {{ out += 1 }} fi y == 0 }}\n"),
        format!(
            "{HEAD}fn f(o: &u32) {{ if o == 0 {{ out += 1 }} fi o == 0 }}\nfn main() {{ cant f(sx) }}\n"
        ),
        format!(
            "{HEAD}s: Opt\nfn main() {{ match s {{ Opt::Yes(v) => {{ v ^= sx }}, Opt::No => {{}} }} }}\n"
        ),
        "edition \"2027\"\nimport \"lib.rc\"\nsx: secret u32\nout: u32\np: LP\nfn main() { p.x ^= sx; if p.y == 0 { out += 1 } fi p.y == 0 }\n".to_owned(),
    ] {
        unfixed(&mut c, &text);
    }
    c.close();
}

#[test]
fn assigned_const_fn_bindings_become_mutable() {
    let mut c = start();
    for (function, call, name, written) in [
        (
            "const fn f(n: u32) -> u32 {\n  let x = n\n  x += 1\n  x\n}",
            "f(1)",
            "x",
            "let mut x = n\n",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let x: u32 = n\n  x <<= 1\n  x\n}",
            "f(1)",
            "x",
            "let mut x: u32 = n\n",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let xs = [n, n]\n  xs[0] = 1\n  xs[0]\n}",
            "f(1)",
            "xs",
            "let mut xs = [n, n]\n",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let (a, b) = (n, n)\n  a += b\n  a\n}",
            "f(1)",
            "a",
            "let (mut a, b) = (n, n)\n",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let [a, b] = [n, n]\n  b += a\n  b\n}",
            "f(1)",
            "b",
            "let [a, mut b] = [n, n]\n",
        ),
        (
            "const fn f(p: Point) -> u32 {\n  let Point { x, y } = p\n  x += y\n  x\n}",
            "f(Point { x: 1, y: 2 })",
            "x",
            "let Point { mut x, y } = p\n",
        ),
        (
            "const fn f(p: Point) -> u32 {\n  let Point { x: px, y } = p\n  px += y\n  px\n}",
            "f(Point { x: 1, y: 2 })",
            "px",
            "let Point { x: mut px, y } = p\n",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  n += 1\n  n\n}",
            "f(1)",
            "n",
            "const fn f(mut n: u32) -> u32 {",
        ),
        (
            "const fn f(p: Point) -> u32 {\n  p.x = 1\n  p.x\n}",
            "f(Point { x: 1, y: 2 })",
            "p",
            "const fn f(mut p: Point) -> u32 {",
        ),
        (
            "const fn f((a, b): (u32, u32)) -> u32 {\n  a += b\n  a\n}",
            "f((1, 2))",
            "a",
            "const fn f((mut a, b): (u32, u32)) -> u32 {",
        ),
        (
            "const fn f(Point { x, y }: Point) -> u32 {\n  y += x\n  y\n}",
            "f(Point { x: 1, y: 2 })",
            "y",
            "const fn f(Point { x, mut y }: Point) -> u32 {",
        ),
        (
            "impl Point {\n  const fn bump(self) -> Self {\n    self.x += 1\n    self\n  }\n}",
            "Point { x: 1, y: 2 }.bump().x",
            "self",
            "const fn bump(mut self) -> Self {",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let mut t = 0\n  for i in [n, n] {\n    i += 1\n    t += i\n  }\n  t\n}",
            "f(1)",
            "i",
            "for mut i in [n, n] {",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let mut t = 0\n  for (a, b) in [(n, n), (n, n)] {\n    a += b\n    t += a\n  }\n  t\n}",
            "f(1)",
            "a",
            "for (mut a, b) in [(n, n), (n, n)] {",
        ),
        (
            "const fn f(n: u32) -> u32 {\n  let mut t = 0\n  for Point { x, y } in [Point { x: n, y: n }] {\n    x += y\n    t += x\n  }\n  t\n}",
            "f(1)",
            "x",
            "for Point { mut x, y } in [Point { x: n, y: n }] {",
        ),
        (
            "const fn f(c: u32) -> u32 {\n  let mut t = c\n  if t == 1 {\n    let x = 5\n    t += x\n  } else {\n    let x = 6\n    x += 1\n    t += x\n  }\n  t\n}",
            "f(1)",
            "x",
            "let x = 5\n    t += x\n  } else {\n    let mut x = 6\n",
        ),
    ] {
        let text = format!("{HEAD}const K = {call}\n{function}\nfn main() {{ out += K }}\n");
        let title = format!("Make `{name}` mutable");
        fixed(&mut c, &text, &title, written);
    }
    let unused = format!(
        "{HEAD}const fn f(n: u32) -> u32 {{\n  let x = n\n  x += 1\n  x\n}}\nfn main() {{ out += 1 }}\n"
    );
    let edited = fixed(&mut c, &unused, "Make `x` mutable", "let mut x = n\n");
    assert_eq!(open(&mut c, &edited), Json::Array(vec![]));
    c.close();
}

#[test]
fn unbindable_const_fn_assignments_offer_no_edit() {
    let mut c = start();
    for function in [
        "const fn f(n: u32) -> u32 {\n  out += n\n  n\n}\nconst K = f(1)",
        "const fn f(o: Opt) -> u32 {\n  match o {\n    Opt::Yes(v) => {\n      v += 1\n      v\n    },\n    Opt::No => 0\n  }\n}\nconst K = f(Opt::Yes(1))",
        "const fn f(o: Opt) -> u32 {\n  let mut t = 0\n  if let Opt::Yes(v) = o {\n    v += 1\n    t = v\n  }\n  t\n}\nconst K = f(Opt::Yes(1))",
        "const fn f(n: u32) -> u32 {\n  let mut t = n\n  t += q\n  t\n}\nconst K = f(1)",
    ] {
        let text = format!("{HEAD}{function}\nfn main() {{ out += K }}\n");
        unfixed(&mut c, &text);
    }
    unfixed(
        &mut c,
        "edition \"2027\"\nimport \"lib.rc\"\nout: u32\nconst K = lf(1)\nfn main() { out += K }\n",
    );
    c.close();
}
