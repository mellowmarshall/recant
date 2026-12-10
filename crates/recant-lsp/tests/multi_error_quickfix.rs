#![doc = "Verified quick fixes stay available in files with several unrelated errors, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///multi-error-quickfix/main.rc";

const HEAD: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum State { Idle, Busy, Off }
sx: secret u32
out: u32
sout: secret u32
";

const HEADER: &str = "Add edition \"2027\" header";

fn errors(c: &mut Client, text: &str) -> usize {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].array().unwrap().len()
}

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    assert_ne!(errors(c, text), 0, "{text}");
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
    let result = c.result("textDocument/codeAction", params);
    let mut found = Vec::new();
    for action in result.array().unwrap() {
        let Some(edit) = action.get("edit") else {
            continue;
        };
        let edited = apply(text, field(field(edit, "changes"), URI));
        found.push((field(action, "title").str().unwrap().to_owned(), edited));
    }
    found
}

fn titles(c: &mut Client, text: &str) -> Vec<String> {
    let mut found: Vec<_> = offered(c, text).into_iter().map(|(t, _)| t).collect();
    found.sort();
    found
}

fn take(c: &mut Client, text: &str, title: &str) -> String {
    let found = offered(c, text);
    let hit = found.iter().find(|(t, _)| t == title);
    hit.unwrap_or_else(|| panic!("{title}: {found:?}"))
        .1
        .clone()
}

fn chain(c: &mut Client, text: &str, steps: &[&str]) -> String {
    let mut text = text.to_owned();
    for title in steps {
        text = take(c, &text, title);
    }
    assert_eq!(errors(c, &text), 0, "{text}");
    text
}

fn sorted(items: &[&str]) -> Vec<String> {
    let mut items: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
    items.sort();
    items
}

#[test]
fn independent_secret_targets_are_each_fixable() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{HEAD}y: u32\nz: u32\nfn main() {{ y ^= sx; z ^= sx }}\n");
    assert_eq!(errors(&mut c, &text), 2);
    assert_eq!(
        titles(&mut c, &text),
        sorted(&["Mark `y` as secret", "Mark `z` as secret"])
    );
    let once = take(&mut c, &text, "Mark `y` as secret");
    assert_eq!(titles(&mut c, &once), sorted(&["Mark `z` as secret"]));
    let done = chain(&mut c, &once, &["Mark `z` as secret"]);
    assert!(done.contains("\ny: secret u32\nz: secret u32\n"), "{done}");
    chain(&mut c, &text, &["Mark `z` as secret", "Mark `y` as secret"]);
    c.close();
}

#[test]
fn const_fn_mutability_and_duplicate_secret_errors() {
    let mut c = Client::start();
    c.initialize();
    let text = format!(
        "{HEAD}y: u32\nconst K = f(1)\nconst fn f(n: u32) -> u32 {{\n  n += 1\n  n\n}}\nfn main() {{ y ^= sx; y ^= sx; out += K }}\n"
    );
    assert_eq!(errors(&mut c, &text), 4);
    assert_eq!(
        titles(&mut c, &text),
        sorted(&["Make `n` mutable", "Mark `y` as secret"])
    );
    chain(&mut c, &text, &["Make `n` mutable", "Mark `y` as secret"]);
    chain(&mut c, &text, &["Mark `y` as secret", "Make `n` mutable"]);
    c.close();
}

#[test]
fn fixes_that_reveal_a_new_error_are_withheld() {
    let mut c = Client::start();
    c.initialize();
    let text = format!(
        "{HEAD}y: u32\nz: u32\nfn main() {{ y ^= sx; y ^= sout; if y == 0 {{ out += 1 }} fi y == 0; z ^= sx }}\n"
    );
    assert_eq!(errors(&mut c, &text), 3);
    assert_eq!(titles(&mut c, &text), sorted(&["Mark `z` as secret"]));
    let next = take(&mut c, &text, "Mark `z` as secret");
    assert_eq!(errors(&mut c, &next), 2);
    assert_eq!(titles(&mut c, &next), Vec::<String>::new());
    c.close();
}

#[test]
fn struct_field_fallback_beside_another_error() {
    let mut c = Client::start();
    c.initialize();
    let text = format!(
        "{HEAD}p: Point\nz: u32\nfn main() {{ p.x ^= sx; if p.y == 0 {{ out += 1 }} fi p.y == 0; z ^= sx }}\n"
    );
    assert_eq!(
        titles(&mut c, &text),
        sorted(&["Mark `z` as secret", "Mark field `Point.x` as secret"])
    );
    let done = chain(
        &mut c,
        &text,
        &["Mark field `Point.x` as secret", "Mark `z` as secret"],
    );
    assert!(
        done.contains("struct Point { x: secret u32, y: u32 }"),
        "{done}"
    );
    c.close();
}

#[test]
fn other_fix_families_survive_unrelated_errors() {
    let mut c = Client::start();
    c.initialize();
    let fill = "Fill missing struct fields";
    let borrow = "Change parameter to &mut";
    let borrows = format!(
        "{HEAD}y: u32\nfn f(x: &u32) {{ x += 1 }}\nfn g(w: &u32) {{ w += 1 }}\nfn main() {{ y ^= sx }}\n"
    );
    assert_eq!(errors(&mut c, &borrows), 3);
    let found = titles(&mut c, &borrows);
    assert_eq!(found, sorted(&[borrow, borrow, "Mark `y` as secret"]));
    let done = chain(&mut c, &borrows, &[borrow, "Mark `y` as secret", borrow]);
    assert!(done.contains("fn f(x: &mut u32)"), "{done}");
    assert!(done.contains("fn g(w: &mut u32)"), "{done}");
    let fields = format!(
        "{HEAD}const A: Point = Point {{ x: 1 }}\nconst B: Point = Point {{ y: 2 }}\nfn main() {{ out += 1 }}\n"
    );
    let done = chain(&mut c, &fields, &[fill, fill]);
    assert!(done.contains("Point { x: 1, y: 0 }"), "{done}");
    assert!(done.contains("Point { y: 2, x: 0 }"), "{done}");
    let delocal =
        format!("{HEAD}y: u32\nfn main() {{ local v = 0 {{}} delocal w = 0; y ^= sx }}\n");
    chain(
        &mut c,
        &delocal,
        &["Rename delocal to v", "Mark `y` as secret"],
    );
    let fns = format!(
        "{HEAD}const K = f(1)\nconst J = g(2)\nconst fn f(n: u32) -> u32 {{\n  n += 1\n  n\n}}\nconst fn g(k: u32) -> u32 {{\n  k += 2\n  k\n}}\nfn main() {{ out += K + J }}\n"
    );
    assert_eq!(
        titles(&mut c, &fns),
        sorted(&["Make `k` mutable", "Make `n` mutable"])
    );
    chain(&mut c, &fns, &["Make `k` mutable", "Make `n` mutable"]);
    c.close();
}

#[test]
fn edition_header_reveals_semantic_fixes() {
    let mut c = Client::start();
    c.initialize();
    let text = "sx: secret u32\ny: u32\nfn main() { y ^= sx }\n";
    assert_eq!(titles(&mut c, text), sorted(&[HEADER]));
    let headed = take(&mut c, text, HEADER);
    assert!(headed.starts_with("edition \"2027\"\n"), "{headed}");
    assert_eq!(titles(&mut c, &headed), sorted(&["Mark `y` as secret"]));
    chain(&mut c, &headed, &["Mark `y` as secret"]);
    assert_eq!(titles(&mut c, "fn main() { @@@ }\n"), Vec::<String>::new());
    c.close();
}
