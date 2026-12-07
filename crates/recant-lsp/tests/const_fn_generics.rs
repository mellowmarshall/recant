#![doc = "Const generic compile-time function integration."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-fn-generics/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst fn sum<const N: u32>(a: [u32; N]) -> u32 { let mut s: u32 = 0; for i in 0..N { s += a[i] }; s }\nconst fn iota<const N: u32>() -> [u32; N] { [i for i in 0..N] }\nconst TOTAL = sum::<3>([1, 2, 3])\nconst TABLE: [u32; 4] = iota::<4>()\nout: u32\nfn main() { out += TOTAL }\n";

#[test]
fn const_fn_generics_navigation_signature_and_values() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let call = SOURCE.find("sum::<3>").unwrap();
    let hover = client.result("textDocument/hover", at(URI, SOURCE, call));
    assert!(
        hover
            .encode()
            .contains("const fn sum<const N: u32>(a: [u32; N]) -> u32"),
        "{hover:?}"
    );
    let definition = client.result("textDocument/definition", at(URI, SOURCE, call));
    assert!(definition.encode().contains("\"line\":1"), "{definition:?}");
    let signature = client.result(
        "textDocument/signatureHelp",
        at(URI, SOURCE, call + "sum::<3>(".len()),
    );
    assert!(
        signature.encode().contains("const fn sum<const N: u32>"),
        "{signature:?}"
    );
    assert!(signature.encode().contains("a: [u32; N]"), "{signature:?}");
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("\"name\":\"sum\""), "{symbols:?}");
    let parameter = SOURCE.find("0..N").unwrap() + 3;
    let definition = client.result("textDocument/definition", at(URI, SOURCE, parameter));
    assert!(
        definition.encode().contains("\"character\":19"),
        "{definition:?}"
    );
    let hover = client.result("textDocument/hover", at(URI, SOURCE, parameter));
    assert!(hover.encode().contains("u32"), "{hover:?}");
    let mut params = at(URI, SOURCE, parameter);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let references = client.result("textDocument/references", params);
    assert_eq!(references.array().unwrap().len(), 3, "{references:?}");
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, parameter, "a"));
    invalid(&collision);
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, parameter, "SIZE"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("SIZE").count(), 3);
    assert!(changed.contains("iota<const N: u32>"));
    recant_syntax::parse_checked(&changed).unwrap();
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, call, "total"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert!(changed.contains("total::<3>"));
    assert!(changed.contains("const fn total<const N"));
    recant_syntax::parse_checked(&changed).unwrap();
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
    assert!(hints.encode().contains("= 6"), "{hints:?}");
    assert!(hints.encode().contains("= [0, 1, 2, 3]"), "{hints:?}");
    assert!(hints.encode().contains("a:"), "{hints:?}");
    client.close();
}

#[test]
fn imported_const_generics_through_stdio() {
    let lib_uri = "file:///const-fn-generics/lib.rc";
    let lib = "edition \"2027\"\nconst fn iota<const N: u32>() -> [u32; N] { [i for i in 0..N] }\n";
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst T: [u32; 3] = lib::iota::<3>()\nout: u32\nfn main() { out += T[2] }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(lib_uri, lib);
    client.open(URI, source);
    let call = source.find("iota::<3>").unwrap();
    let hover = client.result("textDocument/hover", at(URI, source, call));
    assert!(hover.encode().contains("iota<const N: u32>"), "{hover:?}");
    let definition = client.result("textDocument/definition", at(URI, source, call));
    assert!(definition.encode().contains(lib_uri), "{definition:?}");
    let signature = client.result(
        "textDocument/signatureHelp",
        at(URI, source, call + "iota::<3>(".len()),
    );
    assert!(
        signature.encode().contains("iota<const N: u32>"),
        "{signature:?}"
    );
    let renamed = client.result("textDocument/rename", rename(URI, source, call, "sequence"));
    assert!(
        field(&renamed, "changes").get(lib_uri).is_some(),
        "{renamed:?}"
    );
    assert!(apply(source, field(field(&renamed, "changes"), URI)).contains("lib::sequence::<3>"));
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(source, 0)),
            ("end", position(source, source.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    assert!(hints.encode().contains("= [0, 1, 2]"), "{hints:?}");
    client.close();
}
