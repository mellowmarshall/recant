#![doc = "Compile-time value expressions through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///value-expressions/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst MASK: u32 = if true {\n    let bits: u32 = 255\n    bits + 1\n} else { 0 }\nconst VALUE: u32 = match MASK {\n    256 => { let answer: u32 = 7; answer },\n    _ => 8,\n}\nconst fn choose(c: bool) -> u32 {\n    let n = if c { let inner: u32 = 3; inner } else { 0 }\n    n\n}\nfn main() {}\n";

#[test]
fn evaluated_values_and_branch_scope_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (name, value) in [("MASK", "256"), ("VALUE", "7")] {
        let hover = client.result(
            "textDocument/hover",
            at(URI, SOURCE, SOURCE.find(name).unwrap()),
        );
        assert!(
            hover.encode().contains(&format!("Value: `{value}`")),
            "{hover:?}"
        );
    }
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    for value in ["= 256", "= 7"] {
        assert!(hints.encode().contains(value), "{hints:?}");
    }
    for name in ["bits", "answer", "inner"] {
        let offset = SOURCE.rfind(name).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains("u32"), "{name}: {hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains("range"),
            "{name}: {definition:?}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), 2, "{name}: {refs:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        assert_eq!(changed.matches("renamed").count(), 2);
        recant_syntax::parse_checked(&changed).unwrap();
    }
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"MASK\""),
        "{symbols:?}"
    );
    let folds = client.result("textDocument/foldingRange", doc(URI));
    for line in [1, 5, 9] {
        assert!(
            folds.encode().contains(&format!("\"startLine\":{line}")),
            "{folds:?}"
        );
    }
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("MASK").unwrap(), "VALUE"),
    );
    invalid(&collision);
    client.close();
}
