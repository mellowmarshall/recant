#![doc = "Compile-time assertion source and tool checks."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-assert/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst assert LIMIT == checked(3), \"limit\"\nconst LIMIT = 3\nconst fn checked(n: u32) -> u32 { assert n == LIMIT; n }\nfn main() {}\n";

#[test]
fn const_assert_navigation_diagnostics_and_tokens() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for offset in [
        SOURCE.find("LIMIT ==").unwrap(),
        SOURCE.find("LIMIT;").unwrap(),
    ] {
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains("LIMIT"), "{hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(definition.encode().contains("\"line\":2"), "{definition:?}");
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), 3, "{refs:?}");
    }
    let hover = client.result(
        "textDocument/hover",
        at(URI, SOURCE, SOURCE.find("checked(3)").unwrap()),
    );
    assert!(hover.encode().contains("const fn checked"), "{hover:?}");
    let local = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("n ==").unwrap()),
    );
    assert!(local.encode().contains("\"line\":3"), "{local:?}");
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(symbols.array().unwrap().len(), 3, "{symbols:?}");
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    let data = field(&tokens, "data").array().unwrap();
    let (mut line, mut column) = (0, 0);
    let mut positions = Vec::new();
    let (encoded, remainder) = data.as_chunks::<5>();
    assert!(remainder.is_empty());
    for token in encoded {
        let delta: usize = token[0].integer().unwrap();
        line += delta;
        column = if delta == 0 { column } else { 0 } + token[1].integer::<usize>().unwrap();
        positions.push((line, column));
    }
    assert!(positions.contains(&(1, 13)), "{positions:?}");
    assert!(positions.contains(&(3, 43)), "{positions:?}");
    let offset = SOURCE.find("LIMIT ==").unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "BOUND"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("BOUND").count(), 3);
    recant_syntax::parse_checked(&changed).unwrap();
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "checked"),
    );
    invalid(&collision);
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    client.close();
}

#[test]
fn const_assert_failures_through_stdio() {
    for (declaration, message) in [
        (
            "const assert false, \"broken table\"",
            "const assert failed: broken table",
        ),
        (
            "const fn f() -> u32 { assert false, \"bad input\"; 1 }\nconst A = f()",
            "const fn assert failed: bad input",
        ),
        (
            "const fn f(n: u32) -> u32 { if false { assert n }; 1 }",
            "condition requires bool or word",
        ),
    ] {
        let mut client = Client::start();
        client.initialize();
        client.open(
            URI,
            &format!("edition \"2027\"\n{declaration}\nfn main() {{}}\n"),
        );
        client.result("textDocument/documentSymbol", doc(URI));
        let diagnostics = &client.diagnostics[URI];
        assert!(diagnostics.encode().contains(message), "{diagnostics:?}");
        client.close();
    }
}
