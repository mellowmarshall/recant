#![doc = "Const arrays, const expressions, and const generic types/procedures over LSP stdio."]

use crate::json::Json;
use crate::protocol::{at, doc, field, file_uri};
use crate::queries::started;
use std::path::Path;

fn ed2027_file(name: &str) -> (String, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(name)
        .canonicalize()
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    (file_uri(&path), text)
}

#[test]
fn const_arrays_stdio_hover_definition_completion() {
    let lib = "edition \"2027\"\nconst K: [u8; 2] = [1, 2]\n";
    let src = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst K: [u8; 2] = [3, 4]\nstruct Aes { x: u32 }\nout: u8\ni: u32\nimpl Aes { const SBOX: [u8; 2] = [5, 6] fn read(&self, out: &mut u8, i: u32) { out ^= Self::SBOX[i] } }\nfn main() { out ^= K[i]; out ^= lib::K[i]; out ^= Aes::SBOX[i] }\n";
    let uri = "file:///const-arrays/main.rc";
    let mut client = started();
    client.open("file:///const-arrays/lib.rc", lib);
    client.open(uri, src);
    let cases = [
        ("hover", "out ^= K"),
        ("definition", "out ^= K"),
        ("completion", "out ^= K"),
        ("hover", "Self::SBO"),
        ("definition", "Self::SBO"),
        ("completion", "Self::"),
        ("hover", "lib::K"),
        ("definition", "lib::K"),
        ("completion", "lib::"),
        ("hover", "Aes::SBO"),
        ("definition", "Aes::SBO"),
        ("completion", "Aes::"),
    ];
    for (method, marker) in cases {
        let end = src.rfind(marker).unwrap() + marker.len() - usize::from(method != "completion");
        let result = client.result(&format!("textDocument/{method}"), at(uri, src, end));
        let text = result.encode();
        assert_ne!(text, "null", "{method} {marker}: {text}");
        if method == "hover" {
            assert!(text.contains("[u8; 2]"), "{text}");
        }
        if method == "definition" {
            assert!(text.contains("range"), "{text}");
            if marker.starts_with("lib") {
                assert!(text.contains("lib.rc"), "{text}");
            }
        }
        if method == "completion" {
            let name = if marker.contains("Self") || marker.contains("Aes") {
                "SBOX"
            } else {
                "K"
            };
            assert!(
                result
                    .array()
                    .unwrap()
                    .iter()
                    .any(|x| field(x, "label").str() == Some(name)),
                "{text}"
            );
        }
    }
    client.close();
}

#[test]
fn const_exprs_requests_over_stdio() {
    let (uri, base) = ed2027_file("const_exprs.rc");
    let source = base.replace("(WIDTH >> 1)", "(1 << (K - 1))");
    let mut client = started();
    client.open(&uri, &source);
    let mut combined = String::new();
    for (method, marker) in [
        ("signatureHelp", "cant half::<(1 << (K - 1))>("),
        ("signatureHelp", "cant half::<N / 2>("),
        ("signatureHelp", "cant double("),
        ("definition", "0..N"),
        ("hover", "0..N"),
        ("definition", "[Point; N"),
        ("completion", "[Point; N"),
        ("completion", "0..N"),
        ("hover", "cant stencil"),
        ("definition", "cant stencil"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let offset = end - usize::from(matches!(method, "hover" | "definition"));
        let req = format!("textDocument/{method}");
        let res = client.result(&req, at(&uri, &source, offset));
        let encoded = res.encode();
        assert_ne!(encoded, "null", "{method} {marker}");
        combined.push_str(&encoded);
    }
    let syms = client.result("textDocument/documentSymbol", doc(&uri));
    let sym_text = syms.encode();
    assert_ne!(sym_text, "null");
    combined.push_str(&sym_text);
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
    for expected in [
        "fn half<const H: u32>",
        "fn double<const N: u32>",
        "const N: u32",
        r#""name":"N""#,
        r#""label":"N""#,
    ] {
        assert!(combined.contains(expected), "{expected}: {combined}");
    }
    let broken = source.replace("N / 2", "N / 0");
    client.did_change(&uri, 2, &broken);
    client.result("textDocument/documentSymbol", doc(&uri));
    assert!(client.diagnostics[&uri].encode().contains("R-WF-017"));
    client.close();
}

#[test]
fn const_generic_types_editor_requests() {
    let uri = "file:///generic-types.rc";
    let src = "edition \"2027\"\nstruct Ring<const N: u32> { x: u32, buf: [u32; N] }\nenum Choice<const N: u32> { Empty }\ntype Ring4 = Ring<4>\nr: Ring4\nv: u32\nimpl<const N: u32> Ring<N> { fn write_xor(&mut self, value: &u32) { self.x ^= value } }\nfn main() { cant r.write_xor(&v); recant r.write_xor(&v); cant Ring4::write_xor(&mut r, &v); cant Ring::<4>::write_xor(&mut r, &v) }\n";
    let mut client = started();
    client.open(uri, src);
    let mut results = std::collections::BTreeMap::new();
    for (id, method, marker) in [
        (2, "completion", "cant r."),
        (3, "hover", "r.write"),
        (4, "definition", "r.write"),
        (5, "signatureHelp", "r.write_xor("),
        (6, "completion", "cant Ring4::"),
        (7, "hover", "u32; N"),
        (8, "definition", "u32; N"),
        (9, "hover", "type Ring4 = Ri"),
        (14, "completion", "cant Ring::<4>::"),
        (15, "definition", "Ring::<4>::write"),
        (16, "signatureHelp", "Ring::<4>::write_xor("),
    ] {
        let end = src.find(marker).unwrap() + marker.len() - usize::from(id == 7 || id == 8);
        let res = client.result(&format!("textDocument/{method}"), at(uri, src, end));
        results.insert(id, res);
    }
    results.insert(10, client.result("textDocument/documentSymbol", doc(uri)));
    for (version, tail, id) in [
        (2, "fn main() { local tmp: Ring<4> { cant tmp.", 11),
        (
            3,
            "fn main() { with { let tmp: Ring<4> } do { cant tmp.",
            12,
        ),
        (
            4,
            "impl<const N: u32> Ring<N> { fn partial(&mut self) { cant self.",
            13,
        ),
    ] {
        let prefix = if id == 13 {
            src.split("impl<const").next().unwrap()
        } else {
            src.split("fn main").next().unwrap()
        };
        let changed = format!("{prefix}\n{tail}");
        client.did_change(uri, version, &changed);
        let marker = if id == 13 { "cant self." } else { "cant tmp." };
        let end = changed.find(marker).unwrap() + marker.len();
        let res = client.result("textDocument/completion", at(uri, &changed, end));
        results.insert(id, res);
    }
    client.close();

    for id in [2, 11, 12, 13] {
        let encoded = results[&id].encode();
        assert!(encoded.contains("\"label\":\"x\""), "{id}: {encoded}");
    }
    assert!(results[&2].encode().contains("write_xor"));
    let sig = &field(&results[&5], "signatures").array().unwrap()[0];
    assert_eq!(field(sig, "parameters").array().unwrap().len(), 1);
    assert!(field(sig, "label").str().unwrap().contains("write_xor"));
    for id in [3, 5, 6, 11, 12, 14, 16] {
        let encoded = results[&id].encode();
        assert!(encoded.contains("write_xor"), "{id}: {encoded}");
    }
    for id in [4, 8, 15] {
        assert_ne!(results[&id].encode(), "null", "request {id}");
    }
    assert!(results[&7].encode().contains("const N"));
    assert!(results[&9].encode().contains("Ring"));
    let symbols = results[&10].encode();
    for name in ["Ring", "Choice", "impl Ring"] {
        assert!(symbols.contains(name), "{symbols}");
    }
}

#[test]
fn const_generics_requests_over_stdio() {
    let (uri, base) = ed2027_file("const_generics.rc");
    let source = base.replace(
        "cant add::<4, 2>(&mut out)",
        "cant add::<4, 2>(&mut out)\n  recant add::<4, 2>(&mut out)",
    );
    let mut client = started();
    client.open(&uri, &source);
    let mut combined = String::new();
    for (method, marker) in [
        ("signatureHelp", "cant add::<4, 2>("),
        ("signatureHelp", "cant lib::sum::<lib::TWO>("),
        ("signatureHelp", "recant add::<4, 2>("),
        ("definition", "local tmp: Word = N"),
        ("hover", "local tmp: Word = N"),
        ("definition", "buf: &[Word; N"),
        ("completion", "buf: &[Word; N"),
        ("completion", "local tmp: Word = N"),
        ("hover", "cant lib::sum"),
        ("definition", "cant lib::sum"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let offset = end - usize::from(matches!(method, "hover" | "definition"));
        let req = format!("textDocument/{method}");
        let res = client.result(&req, at(&uri, &source, offset));
        let encoded = res.encode();
        assert_ne!(encoded, "null", "{method} {marker}");
        combined.push_str(&encoded);
    }
    let syms = client.result("textDocument/documentSymbol", doc(&uri));
    let sym_text = syms.encode();
    assert_ne!(sym_text, "null");
    combined.push_str(&sym_text);
    for expected in [
        "fn add<const N: u32, const K: u32>",
        "fn sum<const N: u32>",
        "const N: u32",
        r#""name":"N""#,
        r#""label":"N""#,
    ] {
        assert!(combined.contains(expected), "{expected}: {combined}");
    }
    client.close();
}
