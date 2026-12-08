#![doc = "Const array value iteration bindings through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-iter/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]\nconst PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\nconst XS: [u32; 3] = [5, 6, 7]\nconst fn dot(pairs: [(u32, u32); 2]) -> u32 {\nlet mut acc: u32 = 0\nfor (a, b) in pairs {\nacc += a * b\n}\nacc\n}\nconst fn total(pts: [Point; 2]) -> u32 {\nlet mut acc: u32 = 0\nfor Point { x, y } in pts.rev() {\nacc += x + y\n}\nacc\n}\nconst fn sum(xs: [u32; 3]) -> u32 {\nlet mut acc: u32 = 0\nfor mut item in xs.step_by(2) {\nitem += 1\nacc += item\n}\nacc\n}\nconst SUMS: [u32; 2] = [px + py for Point { x: px, y: py } in PTS]\nconst DOUBLED: [u32; 3] = [value * 2 for value in XS.rev()]\nconst fn first(pts: [Point; 2], grid: [[u32; 2]; 2]) -> u32 {\nlet mut acc: u32 = 0\nfor p in pts {\nacc += p.x\n}\nfor row in grid {\nacc += row[0]\n}\nacc\n}\nconst RESULT = dot(PAIRS) + total(PTS) + sum(XS) + SUMS[0] + DOUBLED[0] + first(PTS, [[1, 2], [3, 4]])\nfn main() {}\n";

fn offsets() -> Vec<(&'static str, usize)> {
    [
        ("a", "a * b"),
        ("b", "b\n}\nacc\n}\nconst fn total"),
        ("x", "x + y\n"),
        ("y", "y\n}\nacc\n}\nconst fn sum"),
        ("item", "item\n}"),
        ("px", "px + py for"),
        ("py", "py for"),
        ("value", "value * 2"),
    ]
    .into_iter()
    .map(|(name, anchor)| (name, SOURCE.find(anchor).unwrap()))
    .collect()
}

#[test]
fn value_iteration_bindings_protocol_and_rename_round_trips() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (name, offset) in offsets() {
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let hover = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(hover.contains("variable · u32"), "{name}: {hover}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        let start = byte(SOURCE, field(field(&definition, "range"), "start"));
        assert_ne!(start, offset, "{name}: {definition:?}");
        assert!(SOURCE[start..].starts_with(name), "{name}: {definition:?}");
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert!(refs.array().unwrap().len() >= 2, "{name}: {refs:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        assert!(changed.contains("renamed"), "{name}: {changed}");
        recant_syntax::parse_checked(&changed)
            .unwrap_or_else(|e| panic!("{name}: {changed}\n{e:?}"));
    }
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    for offset in [
        SOURCE.find("Point { x, y } in").unwrap(),
        SOURCE.find("x: px").unwrap(),
    ] {
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains("range"),
            "offset {offset}: {definition:?}"
        );
    }
    let offset = SOURCE.find("p.x").unwrap();
    let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
    assert!(hover.encode().contains("variable · Point"), "{hover:?}");
    let definition = client.result("textDocument/definition", at(URI, SOURCE, offset + 2));
    let start = byte(SOURCE, field(field(&definition, "range"), "start"));
    assert!(SOURCE[start..].starts_with("x: u32"), "{definition:?}");
    let row = client.result(
        "textDocument/hover",
        at(URI, SOURCE, SOURCE.find("row[0]").unwrap()),
    );
    assert!(row.encode().contains("variable · [u32;2]"), "{row:?}");
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params).encode();
    assert!(hints.contains(": u32"), "{hints}");
    assert!(!hints.contains(": [u32;3]"), "{hints}");
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("a * b").unwrap(), "b"),
    );
    invalid(&collision);
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("\"name\":\"dot\""), "{symbols:?}");
    client.close();
}

#[test]
fn value_iteration_bindings_complete_only_in_scope() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (anchor, inside, outside) in [
        ("a * b", vec!["a", "b", "acc", "pairs"], vec!["item", "px"]),
        ("x + y\n", vec!["x", "y", "pts"], vec!["a", "value"]),
        ("item\n}", vec!["item", "xs"], vec!["x", "py"]),
        ("px + py for", vec!["px", "py"], vec!["a", "item"]),
        ("value * 2", vec!["value"], vec!["px", "acc"]),
        (
            "dot(PAIRS)",
            vec!["PAIRS", "dot"],
            vec!["a", "x", "item", "px", "value"],
        ),
    ] {
        let offset = SOURCE.find(anchor).unwrap();
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        let items = completion
            .get("items")
            .and_then(Json::array)
            .or_else(|| completion.array())
            .unwrap_or_else(|| panic!("{anchor}: {completion:?}"));
        let labels: Vec<_> = items
            .iter()
            .filter_map(|item| field(item, "label").str())
            .collect();
        for name in inside {
            assert!(labels.contains(&name), "{anchor}: {name} in {labels:?}");
        }
        for name in outside {
            assert!(!labels.contains(&name), "{anchor}: {name} in {labels:?}");
        }
    }
    client.close();
}

#[test]
fn value_iteration_errors_are_published() {
    for (body, message) in [
        ("for x in 5 {\nacc += x\n}", "constant array or byte string"),
        ("for (p, q) in XS {\nacc += p\n}", "tuple or struct"),
        ("for acc in XS {\n}", "shadowed"),
        ("let bad = [v for mut v in XS]", "cannot be mut"),
    ] {
        let source = format!(
            "edition \"2027\"\nconst XS: [u32; 3] = [5, 6, 7]\nconst fn f() -> u32 {{\nlet mut acc: u32 = 0\n{body}\nacc\n}}\nconst RESULT = f()\nfn main() {{}}\n"
        );
        let mut client = Client::start();
        client.initialize();
        client.open(URI, &source);
        client.result("textDocument/documentSymbol", doc(URI));
        let diagnostics = client.diagnostics[URI].encode();
        assert!(diagnostics.contains("R-WF-017"), "{body}: {diagnostics}");
        assert!(diagnostics.contains(message), "{body}: {diagnostics}");
        client.close();
    }
}
