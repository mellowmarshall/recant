#![doc = "Array const functions and match through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-fn-arrays/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst fn table(a: [u32; 2]) -> [u32; 2] {\n    let mut b = a\n    match b[0] {\n        0 => { b[1] += 1 },\n        _ => { b[1] ^= 2 },\n    }\n    b\n}\nout: u32\nfn main() { out += table([1, 2])[1] }\n";

#[test]
fn arrays_match_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let offset = SOURCE.rfind("table(").unwrap();
    let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
    assert!(
        hover
            .encode()
            .contains("const fn table(a: [u32; 2]) -> [u32; 2]"),
        "{hover:?}"
    );
    let signature = client.result("textDocument/signatureHelp", at(URI, SOURCE, offset + 6));
    assert!(signature.encode().contains("a: [u32; 2]"), "{signature:?}");
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"table\""),
        "{symbols:?}"
    );
    let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
    assert!(definition.encode().contains("\"line\":1"), "{definition:?}");
    let completion = client.result("textDocument/completion", at(URI, SOURCE, offset + 2));
    assert!(
        completion.encode().contains("\"label\":\"table\""),
        "{completion:?}"
    );
    let mut params = at(URI, SOURCE, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let refs = client.result("textDocument/references", params);
    assert_eq!(refs.array().unwrap().len(), 2, "{refs:?}");
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "lookup"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("lookup").count(), 2);
    recant_syntax::parse_checked(&changed).unwrap();
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let folds = client.result("textDocument/foldingRange", doc(URI));
    assert!(folds.encode().contains("\"startLine\":3"), "{folds:?}");
    let mut params = doc(URI);
    put(
        &mut params,
        "positions",
        Json::Array(vec![position(SOURCE, SOURCE.find("b[1] +=").unwrap())]),
    );
    let selection = client.result("textDocument/selectionRange", params);
    assert!(selection.encode().contains("parent"), "{selection:?}");
    let local = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("b[1] +=").unwrap()),
    );
    assert!(local.encode().contains("\"line\":2"), "{local:?}");
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn call_result_array_fields_protocol() {
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst fn points() -> [Point; 2] { [Point { x: 1, y: 2 }; 2] }\nout: u32\nfn main() { out += points()[1].x }\n";
    recant_syntax::parse_checked(source).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, source);
    let offset = source.rfind(".x").unwrap() + 1;
    let completion = client.result("textDocument/completion", at(URI, source, offset));
    assert!(
        completion.encode().contains("\"label\":\"x\""),
        "{completion:?}"
    );
    let definition = client.result("textDocument/definition", at(URI, source, offset));
    assert!(definition.encode().contains("\"line\":1"), "{definition:?}");
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, source, offset, "horizontal"),
    );
    let changed = apply(source, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("horizontal").count(), 3, "{changed}");
    recant_syntax::parse_checked(&changed).unwrap();
    client.close();
}
