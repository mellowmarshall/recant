#![doc = "Organize imports never crashes the stdio server and merges equivalent imports."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///organize-safety/main.rc";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(
        "file:///organize-safety/a.rc",
        "edition \"2027\"\nconst A = 1\n",
    );
    c.open(
        "file:///organize-safety/b.rc",
        "edition \"2027\"\nconst B = 2\n",
    );
    c.open(
        "file:///organize-safety/z.rc",
        "edition \"2027\"\nconst Z = 3\n",
    );
    c
}

fn organize(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    let mut p = doc(URI);
    let range = object([("start", position(text, 0)), ("end", position(text, 0))]);
    put(&mut p, "range", range);
    let context = object([
        ("diagnostics", Json::Array(vec![])),
        ("only", Json::Array(vec![string("source.organizeImports")])),
    ]);
    put(&mut p, "context", context);
    let response = c.request("textDocument/codeAction", p);
    assert!(response.get("error").is_none(), "{response:?}");
    field(&response, "result").clone()
}

fn alive(c: &mut Client) {
    let response = c.request("textDocument/documentSymbol", doc(URI));
    assert!(response.get("result").is_some(), "{response:?}");
}

fn organized(c: &mut Client, text: &str) -> String {
    let got = organize(c, text);
    let action = got
        .array()
        .unwrap()
        .iter()
        .find(|a| field(a, "title").str() == Some("Organize imports"))
        .unwrap_or_else(|| panic!("{got:?}"));
    let next = apply(text, field(field(field(action, "edit"), "changes"), URI));
    c.open(URI, &next);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        c.diagnostics.get(URI),
        Some(&Json::Array(vec![])),
        "{next:?} {:?}",
        c.diagnostics
    );
    assert!(organize(c, &next).array().unwrap().is_empty(), "{next:?}");
    next
}

#[test]
fn incomplete_or_malformed_imports_never_crash_the_server() {
    let mut c = start();
    for text in [
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as ",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as ;",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as fn main() {}\n",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as\n",
        "import \"b.rc\"\nimport \"a.rc\" as",
    ] {
        let got = organize(&mut c, text);
        assert!(
            !got.encode().contains("Organize imports"),
            "{text:?} {got:?}"
        );
        alive(&mut c);
    }
    c.close();
}

#[test]
fn equivalent_imports_collapse_and_distinct_aliases_survive() {
    let mut c = start();
    let cases = [
        (
            "edition \"2027\"\nimport \"b.rc\";\nimport \"a.rc\"\nimport \"a.rc\";\nfn main() {}\n",
            "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\";\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport  \"a.rc\"  as  a;\nimport \"a.rc\" as a\nfn main() {}\n",
            "edition \"2027\"\nimport  \"a.rc\"  as  a;\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as z;\nimport \"a.rc\" as a;\nimport \"a.rc\";\nfn main() {}\n",
            "edition \"2027\"\nimport \"a.rc\";\nimport \"a.rc\" as a;\nimport \"a.rc\" as z;\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport \"z.rc\" as z;\nimport \"std/bits.rc\" as bits\nimport \"a.rc\" as a;\nimport \"std/bits.rc\" as bits;\nfn main() {}\n",
            "edition \"2027\"\nimport \"std/bits.rc\" as bits\nimport \"a.rc\" as a;\nimport \"z.rc\" as z;\nfn main() {}\n",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(organized(&mut c, text), expected);
    }
    c.close();
}
