#![doc = "Const function pattern bindings through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-destructure/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype P = Point\nconst fn divmod(n: u32, d: u32) -> (u32, u32) { (n / d, n % d) }\nconst fn f(p: P) -> u32 {\nlet (mut q, r) = divmod(17, 5)\nlet P { x: px, y: mut py } = p\nlet Point { x, mut y } = p\nlet (mut copied, (_, nested)) = (p, (1, 2))\nq += 1; py += 1; y += 1; copied.x += 1\nq + r + px + py + x + y + copied.x + nested\n}\nconst RESULT = f(Point { x: 1, y: 2 })\nfn main() {}\n";

#[test]
fn destructured_bindings_protocol_and_rename_round_trips() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for name in ["q", "r", "px", "py", "x", "y", "nested"] {
        let offset = if name == "x" {
            SOURCE.find("+ x +").unwrap() + 2
        } else {
            SOURCE
                .rfind(&format!("+ {name}"))
                .map(|i| i + 2)
                .unwrap_or_else(|| SOURCE.rfind("q + r").unwrap())
        };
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
        assert!(refs.array().unwrap().len() >= 2, "{name}: {refs:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        recant_syntax::parse_checked(&changed)
            .unwrap_or_else(|e| panic!("{name}: {changed}\n{e:?}"));
        if matches!(name, "x" | "y") {
            assert!(
                changed.contains(&format!(
                    "{name}: {}renamed",
                    if name == "y" { "mut " } else { "" }
                )),
                "{changed}"
            );
        }
    }
    for offset in [
        SOURCE.find("P { x:").unwrap(),
        SOURCE.find("x: px").unwrap(),
        SOURCE.rfind("copied.x").unwrap() + 7,
    ] {
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(
            definition.encode().contains("range"),
            "offset {offset}: {definition:?}"
        );
    }
    let offset = SOURCE.find("x: u32").unwrap();
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "horizontal"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert!(changed.contains("horizontal: x"), "{changed}");
    assert!(changed.contains("horizontal: px"), "{changed}");
    recant_syntax::parse_checked(&changed).unwrap_or_else(|e| panic!("{changed}\n{e:?}"));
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
    assert!(hints.encode().contains(": u32"), "{hints:?}");
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(!symbols.encode().contains("\"name\":\"_\""));
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.rfind("q + r").unwrap(), "r"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn imported_pattern_types_fields_and_tuple_results() {
    let library_uri = "file:///const-destructure/lib.rc";
    let library = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype P = Point\nconst fn divmod(n: u32, d: u32) -> (u32, u32) { (n / d, n % d) }";
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn f() -> u32 { let (q, r) = lib::divmod(17, 5); let lib::P { x: a, .. } = lib::Point { x: 1, y: 2 }; q + r + a }\nconst RESULT = f()\nfn main() {}";
    let mut client = Client::start();
    client.initialize();
    client.open(library_uri, library);
    client.open(URI, source);
    for name in ["q", "r", "a"] {
        let offset = source.rfind(&format!("{name} ")).unwrap();
        let hover = client.result("textDocument/hover", at(URI, source, offset));
        assert!(hover.encode().contains("u32"), "{name}: {hover:?}");
    }
    for offset in [source.find("P {").unwrap(), source.find("x: a").unwrap()] {
        let definition = client.result("textDocument/definition", at(URI, source, offset));
        assert!(definition.encode().contains(library_uri), "{definition:?}");
    }
    client.close();
}
