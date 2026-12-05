#![doc = "Strided loops through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///strided/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst K = 3\nconst fn step(n: u32) -> u32 { n }\nconst fn sum() -> u32 { let mut a: u32 = 0; for j in (0..11).step_by(step(K)).rev() { a += j }; a }\nconst T: [u32; 4] = [i for i in (0..11).rev().step_by(step(K))]\nx: u32\nn: u32\nfn main() {\n  for i in (0..n).step_by(step(K)) {\n    x += i\n  }; x += T[0]\n}\n";

#[test]
fn strided_loops_language_server() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (name, count, line) in [("step", 4, 2), ("K", 4, 1)] {
        let offset = SOURCE.rfind(name).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(name), "{hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains(&format!("\"line\":{line}")),
            "{definition:?}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), count, "{refs:?}");
        let highlights = client.result("textDocument/documentHighlight", at(URI, SOURCE, offset));
        assert_eq!(highlights.array().unwrap().len(), count, "{highlights:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "stride_value"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        assert_eq!(changed.matches("stride_value").count(), count);
        recant_syntax::parse_checked(&changed).unwrap();
    }
    for use_at in [
        SOURCE.find("a += j").unwrap() + 5,
        SOURCE.find("[i for").unwrap() + 1,
        SOURCE.find("x += i").unwrap() + 5,
    ] {
        let def = client.result("textDocument/definition", at(URI, SOURCE, use_at));
        assert!(def != Json::Null, "{def:?}");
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
    assert!(hints.encode().contains("n:"), "{hints:?}");
    let folds = client.result("textDocument/foldingRange", doc(URI));
    assert!(!folds.array().unwrap().is_empty());
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let mut params = doc(URI);
    put(
        &mut params,
        "positions",
        Json::Array(vec![position(SOURCE, SOURCE.rfind("step(K)").unwrap())]),
    );
    let ranges = client.result("textDocument/selectionRange", params);
    assert_eq!(ranges.array().unwrap().len(), 1);
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("K =").unwrap(), "step"),
    );
    invalid(&collision);
    client.close();
}
