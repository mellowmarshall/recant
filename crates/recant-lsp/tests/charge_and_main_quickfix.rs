#![doc = "Edition upgrade, end-parked wake, redundant wake/park and missing-main quick fixes, each verified against the full check pipeline, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///charge-and-main-quickfix/main.rc";

const MODERN: &str = "edition \"2027\"\n";

fn codes(c: &mut Client, text: &str) -> Vec<String> {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI]
        .array()
        .unwrap()
        .iter()
        .map(|d| field(d, "code").str().unwrap_or("").to_owned())
        .collect()
}

fn offered(c: &mut Client, text: &str) -> Vec<(String, String)> {
    assert!(!codes(c, text).is_empty(), "{text}");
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
    offered(c, text).into_iter().map(|(t, _)| t).collect()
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
    assert_eq!(codes(c, &text), Vec::<String>::new(), "{text}");
    text
}

fn only(c: &mut Client, text: &str, code: &str, title: &str) -> String {
    assert_eq!(codes(c, text), [code], "{text}");
    assert_eq!(titles(c, text), [title], "{text}");
    chain(c, text, &[title])
}

const TO_WAKEZ: &str = "Replace `wake` with `wakez`";

const TO_2027: &str = "Change edition to \"2027\"";
const WAKES: &str = "Wake parked variables at end of `main`";

fn wake(var: &str) -> String {
    format!("Wake `{var}` at end of `main`")
}

fn remove(kw: &str) -> String {
    format!("Remove redundant `{kw}`")
}

#[test]
fn edition_2026_with_modern_keywords_upgrades_to_2027() {
    let mut c = Client::start();
    c.initialize();
    let done = only(
        &mut c,
        "edition \"2026\"\nfn main() {}\n",
        "R-SYN-001",
        TO_2027,
    );
    assert_eq!(done, "edition \"2027\"\nfn main() {}\n");
    let secret = "edition \"2026\"\ny: u32\nsx: secret u32\nfn main() { y ^= sx }\n";
    assert_eq!(titles(&mut c, secret), [TO_2027]);
    let done = chain(&mut c, secret, &[TO_2027, "Mark `y` as secret"]);
    assert!(
        done.starts_with("edition \"2027\"\ny: secret u32\n"),
        "{done}"
    );
    let broken = "edition \"2026\"\nfn main() { @@@ }\n";
    assert_eq!(codes(&mut c, broken), ["R-SYN-001"]);
    assert_eq!(titles(&mut c, broken), Vec::<String>::new());
    c.close();
}

#[test]
fn end_parked_wakes_in_single_line_main() {
    let mut c = Client::start();
    c.initialize();
    for (decls, body, title, written) in [
        ("x: u32\n", "park x", wake("x"), "{ park x; wake x }"),
        ("x: u32\n", "parkz x", wake("x"), "{ parkz x; wakez x }"),
        (
            "x: u32\ny: u32\n",
            "park x; parkz y",
            WAKES.into(),
            "{ park x; parkz y; wake x; wakez y }",
        ),
        (
            "struct P { x: u32, y: u32 }\np: P\n",
            "park p.x",
            wake("p.x"),
            "{ park p.x; wake p.x }",
        ),
        (
            "struct Q { a: u32 }\nstruct P { q: Q }\np: P\n",
            "park p.q.a",
            wake("p.q.a"),
            "{ park p.q.a; wake p.q.a }",
        ),
        ("x: u64\n", "park x", wake("x"), "{ park x; wake x }"),
        ("x: u32\n", "park x;", wake("x"), "{ park x; wake x }"),
    ] {
        let text = format!("{MODERN}{decls}fn main() {{ {body} }}\n");
        let done = only(&mut c, &text, "R-CHG-008", &title);
        assert!(done.contains(written), "{done}");
    }
    c.close();
}

#[test]
fn end_parked_wakes_in_multi_line_and_legacy_main() {
    let mut c = Client::start();
    c.initialize();
    let text =
        format!("{MODERN}x: u32\ny: u32\nfn main() {{\n    park x\n    parkz y\n    // keep\n}}\n");
    let done = only(&mut c, &text, "R-CHG-008", WAKES);
    assert!(
        done.ends_with("    parkz y\n    // keep\n    wake x\n    wakez y\n}\n"),
        "{done}"
    );
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  park x\n",
        "R-CHG-008",
        &wake("x"),
    );
    assert_eq!(done, "x\n\nprocedure main\n  park x;\n  wake x\n");
    let done = only(
        &mut c,
        "x y\n\nprocedure main\n  parkz x;\n  park y\n",
        "R-CHG-008",
        WAKES,
    );
    assert!(
        done.ends_with("  park y;\n  wakez x;\n  wake y\n"),
        "{done}"
    );
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  park x // keep\n",
        "R-CHG-008",
        &wake("x"),
    );
    assert_eq!(done, "x\n\nprocedure main\n  park x; // keep\n  wake x\n");
    let impl_called = format!(
        "{MODERN}struct S {{ a: u32 }}\ns: S\nx: u32\n\
         impl S {{ fn main(&mut self) {{ self.a += 1 }} }}\n\
         fn main() {{ park x; cant s.main() }}\n"
    );
    let done = only(&mut c, &impl_called, "R-CHG-008", &wake("x"));
    assert!(
        done.contains("impl S { fn main(&mut self) { self.a += 1 } }\n")
            && done.contains("fn main() { park x; cant s.main(); wake x }\n"),
        "{done}"
    );
    let impl_unused = format!(
        "{MODERN}struct S {{ a: u32 }}\nx: u32\n\
         impl S {{ fn main(&mut self) {{ self.a += 1 }} }}\n\
         fn main() {{ park x }}\n"
    );
    let done = only(&mut c, &impl_unused, "R-CHG-008", &wake("x"));
    assert!(
        done.contains("impl S { fn main(&mut self) { self.a += 1 } }\n")
            && done.contains("fn main() { park x; wake x }\n"),
        "{done}"
    );
    c.close();
}

#[test]
fn end_parked_wakes_beside_another_charge_error() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{MODERN}x: u32\ny: u32\nfn main() {{ parkz x; wake x; park y }}\n");
    assert_eq!(codes(&mut c, &text), ["R-CHG-008", "R-CHG-003"]);
    let wake_y = wake("y");
    assert_eq!(titles(&mut c, &text), [wake_y.as_str(), TO_WAKEZ]);
    let done = chain(&mut c, &text, &[&wake_y, TO_WAKEZ]);
    assert!(
        done.contains("{ parkz x; wakez x; park y; wake y }"),
        "{done}"
    );
    chain(&mut c, &text, &[TO_WAKEZ, &wake_y]);
    c.close();
}

#[test]
fn redundant_wake_or_park_is_removed() {
    let mut c = Client::start();
    c.initialize();
    let rm_wake = remove("wake");
    let rm_wakez = remove("wakez");
    let rm_park = remove("park");
    let rm_parkz = remove("parkz");
    for (body, code, title, written) in [
        (
            "wake x; x += 1",
            "R-CHG-002",
            &rm_wake,
            "fn main() { x += 1 }",
        ),
        (
            "x += 1; wakez x",
            "R-CHG-002",
            &rm_wakez,
            "fn main() { x += 1 }",
        ),
        ("wake x", "R-CHG-002", &rm_wake, "fn main() { }"),
        ("wake x; ", "R-CHG-002", &rm_wake, "fn main() { }"),
        (
            "park x; park x; wake x",
            "R-CHG-004",
            &rm_park,
            "fn main() { park x; wake x }",
        ),
        (
            "parkz x; parkz x; wakez x",
            "R-CHG-004",
            &rm_parkz,
            "fn main() { parkz x; wakez x }",
        ),
    ] {
        let text = format!("{MODERN}x: u32\nfn main() {{ {body} }}\n");
        let done = only(&mut c, &text, code, title);
        assert!(done.contains(written), "{done}");
    }
    let lines = format!("{MODERN}x: u32\nfn main() {{\n  x += 1\n  wake x\n  x += 2\n}}\n");
    let done = only(&mut c, &lines, "R-CHG-002", &rm_wake);
    assert!(done.ends_with("{\n  x += 1\n  x += 2\n}\n"), "{done}");
    c.close();
}

#[test]
fn redundant_wake_in_legacy_blocks_is_removed() {
    let mut c = Client::start();
    c.initialize();
    let rm_wake = remove("wake");
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  wake x\n",
        "R-CHG-002",
        &rm_wake,
    );
    assert_eq!(done, "x\n\nprocedure main\n  skip\n");
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  x += 1;\n  wake x\n",
        "R-CHG-002",
        &rm_wake,
    );
    assert_eq!(done, "x\n\nprocedure main\n  x += 1\n");
    let done = only(
        &mut c,
        "x\n\nprocedure main\n  wakez x;\n  x += 1\n",
        "R-CHG-002",
        &remove("wakez"),
    );
    assert_eq!(done, "x\n\nprocedure main\n  x += 1\n");
    let block =
        "x y\n\nprocedure main\n  if y == 0 then\n    wake x\n  else\n    skip\n  fi y == 0\n";
    let done = only(&mut c, block, "R-CHG-002", &rm_wake);
    assert!(done.contains("then\n    skip\n  else"), "{done}");
    c.close();
}

#[test]
fn removal_that_would_drop_a_comment_is_withheld() {
    let mut c = Client::start();
    c.initialize();
    for text in [
        format!("{MODERN}x: u32\nfn main() {{\n  x += 1\n  wake x // keep\n}}\n"),
        format!("{MODERN}x: u32\nfn main() {{ x += 1; wake x // keep\n}}\n"),
        "x\n\nprocedure main\n  x += 1;\n  wake x // keep\n".into(),
    ] {
        assert_eq!(codes(&mut c, &text), ["R-CHG-002"], "{text}");
        assert_eq!(titles(&mut c, &text), Vec::<String>::new(), "{text}");
    }
    c.close();
}

#[test]
fn missing_main_is_added() {
    let mut c = Client::start();
    c.initialize();
    let text = format!("{MODERN}x: u32\nfn f() {{ x += 1 }}\n");
    let done = only(&mut c, &text, "R-WF-002", "Add empty `fn main()`");
    assert!(
        done.ends_with("fn f() { x += 1 }\n\nfn main() {}\n"),
        "{done}"
    );
    let done = only(
        &mut c,
        "edition \"2027\"\nfn f() {}",
        "R-WF-002",
        "Add empty `fn main()`",
    );
    assert_eq!(done, "edition \"2027\"\nfn f() {}\n\nfn main() {}\n");
    let done = only(
        &mut c,
        "x\n\nprocedure f\n  x += 1\n",
        "R-WF-002",
        "Add empty `procedure main`",
    );
    assert_eq!(
        done,
        "x\n\nprocedure f\n  x += 1\n\nprocedure main\n  skip\n"
    );
    c.close();
}
