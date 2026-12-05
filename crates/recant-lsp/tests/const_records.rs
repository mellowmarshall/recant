#![doc = "Constant records through the real language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-records/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst P: Point = Point { x: 1, y: 2 }\nconst T: ((u32, u32), u64) = ((3, 4), 5)\nconst A: [Point; 4] = [Point { x: i, y: i + 1 } for i in 0..4]\nout: u32\ni: u32\nfn main() { out += P.x + T.0.1 + A[i].y }\n";

#[test]
fn const_records_lsp_navigation_rename_completion_tokens() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    for name in ["P", "T", "A"] {
        assert!(
            symbols.encode().contains(&format!("\"name\":\"{name}\"")),
            "{symbols:?}"
        );
    }
    for (prefix, label) in [("P.", "x"), ("T.0.", "1"), ("A[i].", "y")] {
        let offset = SOURCE.rfind(prefix).unwrap() + prefix.len();
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        assert!(
            completion
                .encode()
                .contains(&format!("\"label\":\"{label}\"")),
            "{prefix}: {completion:?}"
        );
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains("field"), "{prefix}: {hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains("range"),
            "{prefix}: {definition:?}"
        );
    }
    let offset = SOURCE.rfind("P.x").unwrap();
    let mut params = at(URI, SOURCE, offset + 2);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let references = client.result("textDocument/references", params);
    assert_eq!(references.array().unwrap().len(), 4, "{references:?}");
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "ORIGIN"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("ORIGIN").count(), 2);
    recant_syntax::parse_checked(&changed).unwrap();
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset + 2, "horizontal"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("horizontal").count(), 4, "{changed}");
    recant_syntax::parse_checked(&changed).unwrap();
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "T"));
    invalid(&collision);
    client.close();
}
