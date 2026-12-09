#![doc = "Chained index-after-field `const fn` assignment targets over stdio: no diagnostics, and hover, definition, references and rename on every name of the target."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///lsp-v23/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct In { vals: [u32; 2] }\nstruct Bx { inner: In }\nstruct P { arr: [u32; 2] }\nconst fn p(arr: [u32; 2]) -> P {\n  P { arr, }\n}\nconst fn bx(vals: [u32; 2]) -> Bx {\n  Bx { inner: In { vals, } }\n}\nconst fn table(v: u32) -> u32 {\n  let mut rows = [([1, 2], 3), ([4, 5], 6)]\n  let mut ps = [p([1, 2]), p([3, 4])]\n  let mut boxes = [bx([1, 2])]\n  rows[0].0[1] = 9\n  ps[0].arr[1] += 2\n  boxes[0].inner.vals[1] ^= v\n  rows[0].0[1] + ps[0].arr[1] + boxes[0].inner.vals[1]\n}\nconst T: u32 = table(1)\nout: u32\nfn main() { out += T }\n";

const TARGETS: [(&str, &str, &str, &str); 7] = [
    (
        "rows[0].0[1] = 9",
        "let mut rows",
        "let mut rows",
        "renamed[0].0[1] = 9",
    ),
    (
        "ps[0].arr[1] += 2",
        "let mut ps",
        "let mut ps",
        "renamed[0].arr[1] += 2",
    ),
    (
        "arr[1] += 2",
        "arr: [u32; 2]",
        "arr: [u32; 2] }",
        "ps[0].renamed[1] += 2",
    ),
    (
        "boxes[0].inner.vals[1] ^=",
        "let mut boxes",
        "let mut boxes",
        "renamed[0].inner.vals[1] ^= v",
    ),
    (
        "inner.vals[1] ^=",
        "inner: In",
        "inner: In }",
        "boxes[0].renamed.vals[1] ^= v",
    ),
    (
        "vals[1] ^=",
        "vals: [u32; 2]",
        "vals: [u32; 2] }",
        "boxes[0].inner.renamed[1] ^= v",
    ),
    ("v\n  rows", "v", "v: u32", "vals[1] ^= renamed\n"),
];

fn start(text: &str, declaration: &str) -> usize {
    let at = text.find(declaration).unwrap();
    at + declaration.strip_prefix("let mut ").map_or(0, |_| 8)
}

#[test]
fn chained_const_writes_navigate_and_rename_without_diagnostics() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (marker, label, declaration, written) in TARGETS {
        let offset = SOURCE.find(marker).unwrap();
        let name = &SOURCE[offset..]
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let value = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(value.contains(label), "{marker}: {value}");
        let range = field(&hover, "range");
        assert_eq!(byte(SOURCE, field(range, "start")), offset, "{marker}");
        assert_eq!(
            byte(SOURCE, field(range, "end")),
            offset + name.len(),
            "{marker}"
        );
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert_eq!(
            byte(SOURCE, field(field(&definition, "range"), "start")),
            start(SOURCE, declaration),
            "{marker}: {definition:?}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        let refs = refs.array().unwrap();
        assert!(
            refs.iter()
                .any(|r| byte(SOURCE, field(field(r, "range"), "start")) == offset),
            "{marker}: {refs:?}"
        );
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        assert!(changed.contains(written), "{marker}: {changed}");
        let read = written.split(' ').next().unwrap();
        assert_eq!(changed.matches(read).count(), 2, "{marker}: {changed}");
        assert_eq!(
            changed.matches("renamed").count(),
            refs.len(),
            "{marker}: {changed}"
        );
        recant_syntax::parse_checked(&changed).unwrap_or_else(|e| panic!("{changed}\n{e:?}"));
    }
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
}

#[test]
fn rejected_chained_writes_report_one_invalid_const_diagnostic() {
    let text = SOURCE.replace("let mut rows", "let rows");
    let mut client = Client::start();
    client.initialize();
    client.open(URI, &text);
    client.result("textDocument/hover", at(URI, &text, 0));
    let diagnostics = client.diagnostics[URI].array().unwrap();
    assert!(!diagnostics.is_empty());
    for diagnostic in diagnostics {
        assert_eq!(field(diagnostic, "code").str(), Some("R-WF-017"));
        let start = byte(&text, field(field(diagnostic, "range"), "start"));
        assert_eq!(start, text.find("rows[0].0[1] = 9").unwrap());
    }
}

#[test]
fn array_typed_fields_rename_through_record_literal_labels() {
    let text = "edition \"2027\"\nstruct P { arr: [u32; 2] }\nconst fn f() -> u32 {\n  let mut ps = [P { arr: [1, 2] }, P { arr: [3, 4] }]\n  ps[1].arr[0] *= 5\n  ps[1].arr[0]\n}\nconst assert f() == 15\nfn main() {}\n";
    recant_syntax::parse_checked(text).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    let offset = text.find("arr[0] *=").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, text, offset, "cells"));
    let changed = apply(text, field(field(&renamed, "changes"), URI));
    assert_eq!(changed, text.replace("arr", "cells"));
    recant_syntax::parse_checked(&changed).unwrap();
    assert!(client.diagnostics[URI].array().unwrap().is_empty());
}
