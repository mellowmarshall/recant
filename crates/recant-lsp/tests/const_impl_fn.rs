#![doc = "Associated constant functions through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-impl-fn/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32 }\nconst P: Point = Point::new(3)\nconst N: u32 = P.shifted(2).value()\nx: u32\nimpl Point {\n const fn new(x: u32) -> Self { Self { x: x } }\n const fn shifted(mut self, dx: u32) -> Self { self.x += dx; self }\n const fn value(self) -> u32 { self.x }\n}\nfn main() { x += N }\n";

#[test]
fn const_impl_fn_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (call, declaration) in [("new(3)", 6), ("shifted(2)", 7), ("value()", 8)] {
        let offset = SOURCE.find(call).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains("const fn"), "{call}: {hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition
                .encode()
                .contains(&format!("\"line\":{declaration}")),
            "{call}: {definition:?}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), 2, "{call}: {refs:?}");
        let edit = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&edit, "changes"), URI));
        recant_syntax::parse_checked(&changed).unwrap();
        assert_eq!(changed.matches("renamed").count(), 2);
    }
    let signature = client.result(
        "textDocument/signatureHelp",
        at(URI, SOURCE, SOURCE.find("shifted(2)").unwrap() + 8),
    );
    assert!(
        signature.encode().contains("shifted(dx: u32)"),
        "{signature:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("impl Point"), "{symbols:?}");
    assert!(
        symbols.encode().contains("\"name\":\"shifted\""),
        "{symbols:?}"
    );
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
    assert!(hints.encode().contains("= 5"), "{hints:?}");
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("shifted(2)").unwrap(), "new"),
    );
    invalid(&collision);
    client.close();
}
