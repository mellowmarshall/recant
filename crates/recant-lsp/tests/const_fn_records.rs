#![doc = "Composite const functions through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-fn-records/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst fn point(x: u32, y: u32) -> Point { Point { x: x, y: y } }\nconst fn shift(p: Point, t: (u32, u32)) -> (Point, u32) { let mut q: Point = p; q.x += t.0; (q, t.1) }\nconst P: Point = point(1, 2)\nout: u32\nfn main() { out += point(3, 4).x + shift(P, (2, 3)).1 }\n";

#[test]
fn const_fn_records_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let offset = SOURCE.rfind("shift(P").unwrap();
    let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
    assert!(
        hover
            .encode()
            .contains("const fn shift(p: Point, t: (u32, u32)) -> (Point, u32)"),
        "{hover:?}"
    );
    let signature = client.result("textDocument/signatureHelp", at(URI, SOURCE, offset + 7));
    assert!(
        signature.encode().contains("t: (u32, u32)"),
        "{signature:?}"
    );
    assert!(
        signature.encode().contains("-> (Point, u32)"),
        "{signature:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"shift\""),
        "{symbols:?}"
    );
    let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
    assert!(definition.encode().contains("\"line\":3"), "{definition:?}");
    for prefix in ["point(3, 4).", "q.", "t.", "shift(P, (2, 3))."] {
        let offset = SOURCE.rfind(prefix).unwrap() + prefix.len();
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        let expected = if prefix == "t." || prefix.starts_with("shift") {
            "0"
        } else {
            "x"
        };
        assert!(
            completion
                .encode()
                .contains(&format!("\"label\":\"{expected}\"")),
            "{prefix}: {completion:?}"
        );
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains("range"),
            "{prefix}: {definition:?}"
        );
    }
    let mut params = at(URI, SOURCE, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let refs = client.result("textDocument/references", params);
    assert_eq!(refs.array().unwrap().len(), 2, "{refs:?}");
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "moved"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("moved").count(), 2);
    recant_syntax::parse_checked(&changed).unwrap();
    let field_offset = SOURCE.rfind("point(3, 4).x").unwrap() + "point(3, 4).".len();
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, field_offset, "horizontal"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("horizontal").count(), 4, "{changed}");
    recant_syntax::parse_checked(&changed).unwrap();
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "point"));
    invalid(&collision);
    client.close();
}
