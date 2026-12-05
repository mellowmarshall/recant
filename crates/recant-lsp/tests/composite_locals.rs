#![doc = "Composite locals through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///composite-locals/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nout: u32\nfn main() {\n  with {\n    let p: Point = Point { x: 1, y: 2 }\n    let t: (u32, u64) = (p.x, 3)\n  } do {\n    out += p.y + t.0\n  }\n  local q: Point = Point { x: 1, y: 2 } {\n    out += q.x\n  } delocal q = Point { x: 1, y: 2 }\n}\n";

#[test]
fn composite_locals_lsp_surfaces() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (prefix, label) in [("p.", "x"), ("t.", "0"), ("q.", "y")] {
        let offset = SOURCE.rfind(prefix).unwrap() + prefix.len();
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        assert!(
            completion
                .encode()
                .contains(&format!("\"label\":\"{label}\"")),
            "{prefix}: {completion:?}"
        );
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset - 2));
        assert!(hover.encode().contains("contents"), "{hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset - 2));
        assert!(definition.encode().contains("range"), "{definition:?}");
        let mut params = at(URI, SOURCE, offset - 2);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert!(refs.array().unwrap().len() >= 2, "{refs:?}");
        let highlights = client.result(
            "textDocument/documentHighlight",
            at(URI, SOURCE, offset - 2),
        );
        assert!(highlights.array().unwrap().len() >= 2, "{highlights:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset - 2, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        recant_syntax::parse_checked(&changed).unwrap();
    }
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let folds = client.result("textDocument/foldingRange", doc(URI));
    assert!(folds.array().unwrap().len() >= 3, "{folds:?}");
    let mut params = doc(URI);
    put(
        &mut params,
        "positions",
        Json::Array(vec![
            field(&at(URI, SOURCE, SOURCE.rfind("q.x").unwrap()), "position").clone(),
        ]),
    );
    let selection = client.result("textDocument/selectionRange", params);
    assert!(selection.encode().contains("parent"), "{selection:?}");
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.rfind("p.y").unwrap(), "out"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn composite_locals_completion_in_unfinished_local_body() {
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nfn main() { local p: Point = Point { x: 1, y: 2 } { p. } delocal p = Point { x: 1, y: 2 } }";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, source);
    let offset = source.find("p. ").unwrap() + 2;
    let completion = client.result("textDocument/completion", at(URI, source, offset));
    assert!(
        completion.encode().contains("\"label\":\"x\""),
        "{completion:?}"
    );
    assert!(
        completion.encode().contains("\"label\":\"y\""),
        "{completion:?}"
    );
    client.close();
}
