#![doc = "Compile-time functions through the real language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-fn/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst fn add(n: u32) -> u32 { let mut sum: u32 = n; sum += 1; sum }\nconst TABLE: [u32; 4] = [add(i) for i in 0..4]\nx: u32\nfn main() { x += add(3) }\n";

#[test]
fn const_fn_symbols_navigation_and_hints() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let offset = SOURCE.rfind("add(3)").unwrap();
    let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
    assert!(
        hover.encode().contains("const fn add(n: u32) -> u32"),
        "{hover:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("\"name\":\"add\""), "{symbols:?}");
    let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
    assert!(definition.encode().contains("\"line\":1"), "{definition:?}");
    let completion = client.result("textDocument/completion", at(URI, SOURCE, offset + 2));
    assert!(
        completion.encode().contains("\"label\":\"add\""),
        "{completion:?}"
    );
    let mut params = at(URI, SOURCE, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let references = client.result("textDocument/references", params);
    assert_eq!(references.array().unwrap().len(), 3, "{references:?}");
    let highlights = client.result("textDocument/documentHighlight", at(URI, SOURCE, offset));
    assert_eq!(highlights.array().unwrap().len(), 3, "{highlights:?}");
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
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
    assert!(hints.encode().contains("n:"), "{hints:?}");
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "plus_one"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("plus_one").count(), 3);
    recant_syntax::parse_checked(&changed).unwrap();
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("sum:").unwrap(), "n"),
    );
    invalid(&collision);
    let local = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("sum +=").unwrap()),
    );
    assert!(local.encode().contains("\"line\":1"));
    let loop_var = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("add(i)").unwrap() + 4),
    );
    assert!(loop_var.encode().contains("\"line\":2"), "{loop_var:?}");
    client.close();
}
