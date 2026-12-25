#![doc = "Core language LSP smoke tests: borrows, edition 2027, extended arithmetic, and associated constants."]

use crate::json::{Json, number, object};
use crate::protocol::{at, doc, field, put};
use crate::queries::{assert_clean, diag_codes, started};

fn pos_params(uri: &str, line: usize, character: usize) -> Json {
    let mut params = doc(uri);
    put(
        &mut params,
        "position",
        object([("line", number(line)), ("character", number(character))]),
    );
    params
}

#[test]
fn stdio_reports_signatures_definitions_and_charge_diagnostics() {
    let uri = "file:///borrows.rc";
    let v1 = "u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b)\n b += a\nprocedure main call read(&x, &mut out)";
    let v2 = "u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b) b += a\nprocedure main park x; call read(&x, &mut out); wake x";
    let v3 = "u32 x\nu32 out\nprocedure read(&u32 a, &mut u32 b) a += b\nprocedure main call read(&x, &mut out)";
    let mut client = started();
    client.open(uri, v1);
    let sig = client
        .result("textDocument/signatureHelp", pos_params(uri, 4, 28))
        .encode();
    let hov = client
        .result("textDocument/hover", pos_params(uri, 3, 6))
        .encode();
    let def = client
        .result("textDocument/definition", pos_params(uri, 4, 26))
        .encode();
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    assert!(
        sig.contains(r#""label":"procedure read(&u32 a, &mut u32 b)""#),
        "{sig}"
    );
    assert!(sig.contains(r#""activeParameter":1"#), "{sig}");
    assert!(sig.contains(r#""label":"&mut u32 b""#), "{sig}");
    assert!(hov.contains("&u32 a"), "{hov}");
    assert!(def.contains(r#""character":4,"line":0"#), "{def}");

    client.did_change(uri, 2, v2);
    client.result("textDocument/documentSymbol", doc(uri));
    assert!(client.diagnostics[uri].encode().contains("R-CHG-001"));

    client.did_change(uri, 3, v3);
    client.result("textDocument/documentSymbol", doc(uri));
    assert!(client.diagnostics[uri].encode().contains("R-CHG-009"));
    client.close();
}

#[test]
fn stdio_exposes_modern_symbols_and_reports_the_original_mutation_span() {
    let uri = "file:///modern.rc";
    let v1 = "edition \"2027\";\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { b += a }\nfn main() {\n  cant add(&input, &mut output)\n  recant add(&input, &mut output)\n  for i in 0..2 {}\n}";
    let v2 = "edition \"2027\"\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { a += b }\nfn main() { cant add(&input, &mut output) }";
    let v3 = "edition \"2027\"\ninput: u32\noutput: u32\nfn add(a: &u32, b: &mut u32) { b += a }\nfn main() {\n  cant add(&input, &mut out";
    let mut client = started();
    client.open(uri, v1);
    let sig1 = client
        .result("textDocument/signatureHelp", pos_params(uri, 5, 22))
        .encode();
    let def = client
        .result("textDocument/definition", pos_params(uri, 6, 10))
        .encode();
    let syms = client
        .result("textDocument/documentSymbol", doc(uri))
        .encode();
    let comp = client
        .result("textDocument/completion", pos_params(uri, 5, 8))
        .encode();
    let h_fn = client
        .result("textDocument/hover", pos_params(uri, 3, 1))
        .encode();
    let h_cant = client
        .result("textDocument/hover", pos_params(uri, 5, 3))
        .encode();
    let h_recant = client
        .result("textDocument/hover", pos_params(uri, 6, 3))
        .encode();
    let h_in = client
        .result("textDocument/hover", pos_params(uri, 7, 8))
        .encode();
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    assert!(
        sig1.contains(r#""label":"fn add(a: &u32, b: &mut u32)""#),
        "{sig1}"
    );
    assert!(sig1.contains(r#""activeParameter":1"#), "{sig1}");
    assert!(def.contains(r#""character":3,"line":3"#), "{def}");
    assert!(syms.contains(r#""name":"main""#), "{syms}");
    assert!(comp.contains(r#""label":"add""#), "{comp}");
    assert!(h_fn.contains("**fn**"), "{h_fn}");
    assert!(h_cant.contains("**cant**"), "{h_cant}");
    assert!(h_recant.contains("**recant**"), "{h_recant}");
    assert!(h_in.contains("**in**"), "{h_in}");

    client.did_change(uri, 2, v2);
    client.result("textDocument/documentSymbol", doc(uri));
    let diags = client.diagnostics[uri].encode();
    assert!(diags.contains(r#""code":"R-CHG-009""#), "{diags}");
    assert!(
        diags.contains(r#""start":{"character":31,"line":3}"#),
        "{diags}"
    );

    client.did_change(uri, 3, v3);
    let sig2 = client
        .result("textDocument/signatureHelp", pos_params(uri, 5, 26))
        .encode();
    assert!(
        sig2.contains(r#""label":"fn add(a: &u32, b: &mut u32)""#),
        "{sig2}"
    );
    client.close();
}

#[test]
fn shadowed_cant_and_recant_callees_resolve_to_procedures() {
    let uri = "file:///shadow.rc";
    let src = "edition \"2027\"\nfn add(a: &u32, b: &mut u32) { b += a }\nfn shadow_test(add: &u32, dst: &mut u32) {\n  cant add(&add, &mut dst)\n  recant add(&add, &mut dst)\n}\nfn main() {}";
    let mut client = started();
    client.open(uri, src);
    let d1 = client
        .result("textDocument/definition", pos_params(uri, 3, 8))
        .encode();
    let d2 = client
        .result("textDocument/definition", pos_params(uri, 4, 10))
        .encode();
    let hov = client
        .result("textDocument/hover", pos_params(uri, 3, 8))
        .encode();
    let s1 = client
        .result("textDocument/signatureHelp", pos_params(uri, 3, 18))
        .encode();
    let s2 = client
        .result("textDocument/signatureHelp", pos_params(uri, 4, 20))
        .encode();
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    for def in [&d1, &d2] {
        assert!(
            def.contains(r#""start":{"character":3,"line":1}"#),
            "cant/recant definitions must target fn add: {def}"
        );
    }
    assert!(
        hov.contains("procedure") && hov.contains("fn add(a: &u32, b: &mut u32)"),
        "{hov}"
    );
    for sig in [&s1, &s2] {
        assert!(
            sig.contains(r#""label":"fn add(a: &u32, b: &mut u32)""#),
            "cant/recant signatureHelp must resolve fn add: {sig}"
        );
    }
    client.close();
}

#[test]
fn accepts_extended_ops_in_a_with_setup_and_refuses_unscoped_mutation() {
    let uri = "file:///extended-arithmetic.rc";
    let ok = "a b out\nprocedure main\n with if a then a -= 1 fi do out ^= (a / b) >>$ b end";
    let bad = "a b out\nprocedure main\n if a then a -= 1 fi";
    let mut client = started();
    assert_clean(&mut client, uri, ok);
    let codes = diag_codes(&mut client, uri, bad);
    assert!(codes.iter().any(|c| c == "R-WF-026"), "{codes:?}");
    client.close();
}

#[test]
fn navigates_enum_variants_and_completes_a_match_pattern() {
    let uri = "file:///wide.rc";
    let src = "enum State { Idle, Bytes(u64) }\nenum State s\nu64 x\nprocedure main\n match s { State::Idle => {x ^= 'A'}, State::Bytes(n) => {n ^= 0x1_0000_0000} }";
    let mut client = started();
    client.open(uri, src);
    let def = client
        .result("textDocument/definition", pos_params(uri, 4, 46))
        .encode();
    let comp = client
        .result("textDocument/completion", pos_params(uri, 4, 46))
        .encode();
    let hov = client
        .result("textDocument/hover", pos_params(uri, 4, 46))
        .encode();
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    assert!(comp.contains(r#""label":"Bytes""#), "{comp}");
    assert!(hov.contains("**variant**"), "{hov}");
    assert!(def.contains(r#""character":19,"line":0"#), "{def}");
    client.close();
}

#[test]
fn swaps_len_stdio_features_and_partial_completion() {
    let uri = "file:///swaps-len.rc";
    let src = "edition \"2027\"\nstruct Point { x: u32 }\ntype Ring4 = Point\npts: [Point; 4]\nx: u32\nimpl Point { const DIMS = 2 fn count(&self, out: &mut u32) { out += Self::DIMS } }\nfn main() { x += Point::DIMS; x += Ring4::DIMS; x += len(pts) }\n";
    let mut client = started();
    client.open(uri, src);
    let cases = [
        ("completion", "Point::"),
        ("completion", "Ring4::"),
        ("completion", "Self::"),
        ("hover", "Point::DIM"),
        ("definition", "Self::DIM"),
        ("hover", "len(pt"),
        ("documentSymbol", "fn main"),
    ];
    for (idx, (method, marker)) in cases.iter().enumerate() {
        let end = src.rfind(marker).unwrap() + marker.len();
        let params = if *method == "documentSymbol" {
            doc(uri)
        } else {
            at(uri, src, end)
        };
        let result = client.result(&format!("textDocument/{method}"), params);
        let encoded = result.encode();
        assert_ne!(encoded, "null", "{method} {marker}: {encoded}");
        if idx < 3 {
            assert!(
                result
                    .array()
                    .unwrap()
                    .iter()
                    .any(|x| field(x, "label").str() == Some("DIMS")),
                "{marker}: {encoded}"
            );
        }
        if idx == 6 {
            assert!(encoded.contains("DIMS"), "{encoded}");
        }
    }
    for owner in ["Point", "Self", "Ring4"] {
        let partial = format!(
            "edition \"2027\"\nstruct Point {{ x: u32 }}\ntype Ring4 = Point\nimpl Point {{ const DIMS = 2 fn count(&self, out: &mut u32) {{ out += {owner}::"
        );
        client.open(uri, &partial);
        let needle = format!("{owner}::");
        let end = partial.rfind(&needle).unwrap() + needle.len();
        let got = client
            .result("textDocument/completion", at(uri, &partial, end))
            .encode();
        assert!(got.contains("DIMS"), "{owner}: {got}");
    }
    client.close();
}
