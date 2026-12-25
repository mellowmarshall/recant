#![doc = "Tuple language services and procedure-call const holes over LSP stdio."]

use crate::json::Json;
use crate::protocol::{Client, at, doc, field, file_uri};
use crate::queries::started;
use std::collections::BTreeMap;
use std::path::Path;

fn ed2027_uri(file: &str) -> (String, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(file)
        .canonicalize()
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    (file_uri(&path), text)
}

#[test]
fn tuples_hover_completion_highlight_and_tokens() {
    let (uri, source) = ed2027_uri("tuples.rc");
    let mut client = started();
    client.open(&uri, &source);
    for prefix in ["p.", "nested.0.", "node.pos.", "pairs[index].", "temp."] {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "hover", "documentHighlight"] {
            let offset = if method == "completion" { end } else { end + 1 };
            let req = format!("textDocument/{method}");
            let result = client.result(&req, at(&uri, &source, offset)).encode();
            assert_ne!(result, "null", "{method} {prefix}: {result}");
            match method {
                "completion" => {
                    assert!(result.contains(r#""label":"0""#), "{prefix}: {result}");
                    assert!(result.contains(r#""label":"1""#), "{prefix}: {result}");
                }
                "hover" => assert!(result.contains("field"), "{prefix}: {result}"),
                "documentHighlight" => {
                    assert!(result.contains(r#""kind":3"#), "{prefix}: {result}");
                }
                _ => unreachable!(),
            }
        }
    }
    let tokens = client.result("textDocument/semanticTokens/full", doc(&uri));
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
    client.close();

    let data: Vec<usize> = field(&tokens, "data")
        .array()
        .unwrap()
        .iter()
        .map(|n| n.integer().unwrap())
        .collect();
    let (mut line, mut character) = (0, 0);
    let mut positions = Vec::new();
    for token in data.as_chunks::<5>().0 {
        if token[0] > 0 {
            character = 0;
        }
        line += token[0];
        character += token[1];
        if token[3] == 8 {
            positions.push((line, character));
        }
    }
    for prefix in ["p.", "nested.0.", "node.pos.", "pairs[index]."] {
        let offset = source.find(prefix).unwrap() + prefix.len();
        let line = source[..offset].bytes().filter(|b| *b == b'\n').count();
        let character = source[..offset]
            .rsplit('\n')
            .next()
            .unwrap()
            .encode_utf16()
            .count();
        assert!(
            positions.contains(&(line, character)),
            "missing tuple property token: {prefix}"
        );
    }
}

fn query_holes(
    client: &mut Client,
    uri: &str,
    source: &str,
    requests: &[(usize, &str, &str)],
) -> (Json, BTreeMap<usize, Json>) {
    client.open(uri, source);
    let mut out = BTreeMap::new();
    for &(id, method, marker) in requests {
        let end = source
            .find(marker)
            .unwrap_or_else(|| panic!("missing `{marker}`"))
            + marker.len();
        let offset = end - usize::from(matches!(method, "hover" | "definition"));
        let req = format!("textDocument/{method}");
        out.insert(id, client.result(&req, at(uri, source, offset)));
    }
    if requests.is_empty() {
        client.result("textDocument/documentSymbol", doc(uri));
    }
    (client.diagnostics[uri].clone(), out)
}

#[test]
fn proc_call_holes_lsp_hover_definition_signature_and_clean_diagnostics() {
    let (uri, _) = ed2027_uri("number_showcase.rc");
    let source = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const POLY8: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8]\n",
        "const NTT8: [u32; 8] = num::ntt_ref::<_, 3329, 749>(POLY8)\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  bins ^= POLY8\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "  recant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "  bins ^= POLY8\n",
        "}\n",
    );
    let mut client = started();
    let (diags, res) = query_holes(
        &mut client,
        &uri,
        source,
        &[
            (2, "hover", "cant num::ntt_radix2"),
            (3, "definition", "cant num::ntt_radix2"),
            (4, "hover", "recant num::ntt_radix2"),
            (5, "definition", "recant num::ntt_radix2"),
            (6, "signatureHelp", "cant num::ntt_radix2::<"),
            (7, "signatureHelp", "cant num::ntt_radix2::<_, 3329, 749>("),
            (8, "signatureHelp", "recant num::ntt_radix2::<_, "),
            (9, "hover", "cant num::ntt_radix2::<_"),
            (10, "definition", "cant num::ntt_radix2::<_"),
            (11, "hover", "(&mut bins"),
            (12, "definition", "(&mut bins"),
        ],
    );
    client.close();
    assert_eq!(
        diags,
        Json::Array(vec![]),
        "expected zero diagnostics: {diags:?}"
    );
    for id in [2, 3, 4, 5, 6, 7, 8, 11, 12] {
        assert_ne!(
            res[&id],
            Json::Null,
            "expected non-null response for id {id}"
        );
    }
    let hover_hole = res[&9].encode();
    assert!(
        !hover_hole.contains("**const"),
        "unbound `_` hover should not resolve a const symbol: {hover_hole}"
    );
    assert_eq!(
        res[&10],
        Json::Null,
        "unbound `_` definition should be null"
    );
    let combined: String = res.values().map(Json::encode).collect();
    assert!(
        combined.contains("fn ntt_radix2<const N: u32, const Q: u32, const ROOT: u32>"),
        "{combined}"
    );
    assert!(combined.contains("number.rc"), "{combined}");
}

#[test]
fn proc_call_holes_lsp_reports_diagnostics_and_resolves_bound_const_underscore() {
    let (uri, _) = ed2027_uri("number_showcase.rc");
    let mut client = started();

    let bad_hole = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<8, _, 749>(&mut bins)\n",
        "}\n",
    );
    let (diags_hole, _) = query_holes(&mut client, &uri, bad_hole, &[]);
    let out_hole = diags_hole.encode();
    assert!(out_hole.contains("R-WF-017"), "{out_hole}");
    assert!(
        out_hole.contains("cannot infer const parameter"),
        "{out_hole}"
    );

    let bound_bad = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const _: u32 = 9\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "}\n",
    );
    let (diags_bad, _) = query_holes(&mut client, &uri, bound_bad, &[]);
    assert!(diags_bad.encode().contains("R-WF-014"), "{diags_bad:?}");

    let bound_ok = concat!(
        "edition \"2027\"\n",
        "import \"std/number.rc\" as num\n",
        "const _: u32 = 8\n",
        "bins: [u32; 8]\n",
        "fn main() {\n",
        "  cant num::ntt_radix2::<_, 3329, 749>(&mut bins)\n",
        "}\n",
    );
    let (diags_ok, res_ok) = query_holes(
        &mut client,
        &uri,
        bound_ok,
        &[
            (2, "hover", "cant num::ntt_radix2::<_"),
            (3, "definition", "cant num::ntt_radix2::<_"),
        ],
    );
    client.close();
    assert_eq!(diags_ok, Json::Array(vec![]), "{diags_ok:?}");
    assert_ne!(res_ok[&2], Json::Null);
    assert_ne!(res_ok[&3], Json::Null);
    assert!(
        res_ok[&2].encode().contains("Value: `8`"),
        "{:?}",
        res_ok[&2]
    );
}
