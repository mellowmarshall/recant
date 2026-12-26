#![doc = "LSP symbols, hover, definition, completion, semantic tokens, and diagnostics for Edition 2027 SIMD, fixed-point, and law/proof."]

use crate::json::Json;
use crate::protocol::{at, doc, field, file_uri};
use crate::queries::started;
use std::path::Path;

#[test]
fn simd_fixed_law_stdio_navigation_hover_completion_and_diagnostics() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/simd_fixed_law.rc")
        .canonicalize()
        .unwrap();
    let uri = file_uri(&path);
    let src = std::fs::read_to_string(&path).unwrap();
    let mut client = started();
    client.open(&uri, &src);

    let syms = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
    let sym_text = syms.encode();
    for want in [
        r#""name":"SimdStep""#,
        r#""name":"simd_rot_roundtrip""#,
        r#""name":"q16_lift_invertible""#,
        r#""name":"q32_lift_invertible""#,
    ] {
        assert!(sym_text.contains(want), "{want}: {sym_text}");
    }

    for (needle, offset, expect) in [
        ("simd<u32, 4>", 1, "simd"),
        ("q16 =", 1, "Q16.16"),
        ("q32 =", 1, "Q32.32"),
        ("qmul(r, HALF_Q16)", 1, "qmul"),
        ("splat(Self::GAIN)", 1, "splat"),
        ("rotl_lanes(v, 1)", 1, "rotl_lanes"),
        ("rotr_lanes(v, 1)", 1, "rotr_lanes"),
        ("swap_lanes(v, 0, 2)", 1, "swap_lanes"),
        ("law simd_rot_roundtrip", 1, "law"),
        ("proof q16_lift_invertible", 1, "proof"),
    ] {
        let pos = src.find(needle).unwrap() + offset;
        let hover = client
            .result("textDocument/hover", at(&uri, &src, pos))
            .encode();
        assert!(
            hover.contains(expect),
            "hover on `{needle}` missing `{expect}`: {hover}"
        );
    }

    let proof_target = src.find("for q16_lift(").unwrap() + 5;
    let target_def = client
        .result("textDocument/definition", at(&uri, &src, proof_target))
        .encode();
    assert!(
        target_def.contains("range"),
        "proof target def: {target_def}"
    );

    let call_law = src.find("cant simd_rot_roundtrip(").unwrap() + 6;
    let law_def = client
        .result("textDocument/definition", at(&uri, &src, call_law))
        .encode();
    assert!(law_def.contains("range"), "law call def: {law_def}");

    let call_proof = src.find("cant q16_lift_invertible(").unwrap() + 6;
    let proof_def = client
        .result("textDocument/definition", at(&uri, &src, call_proof))
        .encode();
    assert!(proof_def.contains("range"), "proof call def: {proof_def}");

    let tokens = client.result("textDocument/semanticTokens/full", doc(&uri));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());

    let comp_off = src.find("fn exercise()").unwrap();
    let comp = client.result("textDocument/completion", at(&uri, &src, comp_off));
    let items = comp.array().unwrap();
    for kw in [
        "simd",
        "q16",
        "q32",
        "law",
        "proof",
        "qmul",
        "splat",
        "rotl_lanes",
    ] {
        assert!(
            items.iter().any(|x| field(x, "label").str() == Some(kw)),
            "edition 2027 completion should offer `{kw}`"
        );
    }

    let q16_uri = "file:///q16-member-comp.rc";
    let q16_src =
        "edition \"2027\"\nconst C: q16 = q16::MIN\nconst D: q16 = q16::\nfn main() { skip }\n";
    client.open(q16_uri, q16_src);
    let q16_min_pos = q16_src.find("q16::MIN").unwrap() + 6;
    let q16_min_hover = client
        .result("textDocument/hover", at(q16_uri, q16_src, q16_min_pos))
        .encode();
    assert!(
        q16_min_hover.contains("signed fixed-point") && !q16_min_hover.contains("unsigned"),
        "q16::MIN hover must describe signed fixed-point: {q16_min_hover}"
    );
    let q16_pos = q16_src.find("q16::\n").unwrap() + 5;
    let q16_comp = client.result("textDocument/completion", at(q16_uri, q16_src, q16_pos));
    let q16_items = q16_comp.array().unwrap();
    for member in ["from_raw", "to_raw", "from_int", "ONE", "FRAC_BITS"] {
        assert!(
            q16_items
                .iter()
                .any(|x| field(x, "label").str() == Some(member)),
            "q16:: completion missing `{member}`"
        );
    }

    let broken = src.replace("for q16_lift(", "for missing_proc(");
    client.did_change(&uri, 2, &broken);
    client.result("textDocument/documentSymbol", doc(&uri));
    assert!(
        client.diagnostics[&uri].encode().contains("missing_proc"),
        "{:?}",
        client.diagnostics[&uri]
    );

    let legacy_uri = "file:///legacy-no-simd.rc";
    let legacy = "edition \"2026\"\nx\nprocedure main\n  x += 1\n";
    client.open(legacy_uri, legacy);
    let legacy_comp = client.result("textDocument/completion", at(legacy_uri, legacy, 15));
    let legacy_items = legacy_comp.array().unwrap();
    for kw in [
        "simd",
        "q16",
        "q32",
        "law",
        "proof",
        "qmul",
        "splat",
        "rotl_lanes",
    ] {
        assert!(
            !legacy_items
                .iter()
                .any(|x| field(x, "label").str() == Some(kw)),
            "edition 2026 completion must not offer `{kw}`"
        );
    }

    let legacy_q16_uri = "file:///legacy-q16-member.rc";
    let legacy_q16 = "edition \"2026\"\nprocedure main\n  q16::\n";
    client.open(legacy_q16_uri, legacy_q16);
    let legacy_q16_pos = legacy_q16.find("q16::").unwrap() + 5;
    let legacy_q16_comp = client.result(
        "textDocument/completion",
        at(legacy_q16_uri, legacy_q16, legacy_q16_pos),
    );
    assert!(
        !legacy_q16_comp
            .array()
            .unwrap()
            .iter()
            .any(|x| field(x, "label").str() == Some("from_raw")),
        "edition 2026 must not offer q16:: fixed-point members"
    );
    client.close();
}
