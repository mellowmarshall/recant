#![doc = "Runtime range loops and scalar casts over the LSP stdio protocol."]

use crate::json::{Json, object};
use crate::protocol::{at, doc, field, put, rename};
use crate::queries::started;

#[test]
fn runtime_for_stdio_bounds_index_and_incomplete_scope() {
    let uri = "file:///runtime-for.rc";
    let mut client = started();
    for range in ["lo..hi", "(lo..hi).rev()", "(lo + 1)..hi"] {
        for close in ["}}", ""] {
            let src = format!(
                "edition \"2027\"\nlo: u32\nhi: u32\nx: u32\nfn main() {{\nfor i in {range} {{\nx += i\n{close}"
            );
            client.open(uri, &src);
            let lo_marker = if range.starts_with('(') {
                "in (l"
            } else {
                "in l"
            };
            let queries = [
                (2, "hover", "x += i"),
                (3, "definition", "x += i"),
                (4, "hover", "..h"),
                (5, "definition", "..h"),
                (6, "hover", "in "),
                (7, "completion", "x += "),
                (8, "hover", lo_marker),
                (9, "definition", lo_marker),
            ];
            for (id, method, marker) in queries {
                let end = src.rfind(marker).unwrap() + marker.len();
                let req = format!("textDocument/{method}");
                let result = client.result(&req, at(uri, &src, end));
                let text = result.encode();
                if id == 7 {
                    assert!(
                        result
                            .array()
                            .unwrap()
                            .iter()
                            .any(|item| field(item, "label").str() == Some("i")),
                        "{result:?}"
                    );
                } else if id != 6 {
                    assert_ne!(text, "null", "{src}: {id} {method} {marker}");
                    if id == 2 {
                        assert!(text.contains("u32"), "{result:?}");
                    }
                    if id == 3 {
                        assert!(text.contains(r#""line":5"#), "{result:?}");
                    }
                    if id == 5 {
                        assert!(text.contains(r#""line":2"#), "{result:?}");
                    }
                    if id == 9 {
                        assert!(text.contains(r#""line":1"#), "{result:?}");
                    }
                }
            }
        }
    }
    client.close();
}

#[test]
fn scalar_cast_alias_navigation_and_semantic_tokens() {
    let source =
        "edition \"2027\";\ntype Byte = u8;\nx: u32;\nfn main() { x ^= (255 as Byte) as u32 }\n";
    let uri = "file:///scalar-casts.rc";
    let mut client = started();
    client.open(uri, source);
    let byte_off = source.find("Byte)").unwrap();
    let as_off = source.find("as Byte").unwrap();

    let def = client.result("textDocument/definition", at(uri, source, byte_off));
    let hov = client.result("textDocument/hover", at(uri, source, byte_off));
    let mut ref_params = at(uri, source, byte_off);
    put(
        &mut ref_params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    let refs = client.result("textDocument/references", ref_params);
    let ren = client.result(
        "textDocument/rename",
        rename(uri, source, byte_off, "Octet"),
    );
    let as_hov = client.result("textDocument/hover", at(uri, source, as_off));
    let tokens = client.result("textDocument/semanticTokens/full", doc(uri));
    assert_eq!(client.diagnostics[uri], Json::Array(vec![]));
    client.close();

    assert!(def.encode().contains("\"line\":1"));
    assert!(hov.encode().contains("type Byte = u8"));
    assert_eq!(refs.array().unwrap().len(), 2);
    assert_eq!(ren.encode().matches("\"newText\":\"Octet\"").count(), 2);
    assert!(as_hov.encode().contains("Converts a scalar value"));

    let data = field(&tokens, "data").array().unwrap();
    let (mut line, mut col) = (0, 0);
    let mut found = Vec::new();
    for token in data.as_chunks::<5>().0 {
        let delta = token[0].integer::<usize>().unwrap();
        line += delta;
        col = if delta > 0 { 0 } else { col } + token[1].integer::<usize>().unwrap();
        let len = token[2].integer::<usize>().unwrap();
        if line == 3 {
            let text = &source.lines().nth(line).unwrap()[col..col + len];
            if matches!(text, "as" | "Byte" | "u32") {
                found.push((text, token[3].integer::<usize>().unwrap()));
            }
        }
    }
    assert_eq!(found, [("as", 0), ("Byte", 1), ("as", 0), ("u32", 1)]);
}

#[test]
fn deep_cast_chains_get_symbols_and_diagnostics() {
    let chain = (0..24).fold("x".to_string(), |e, _| format!("(({e} as i8) as i16)"));
    let modern = |tail: &str| {
        format!("edition \"2027\"\nx: u32\no: u32\nfn main() {{\n  o ^= {chain} as u32{tail}\n}}\n")
    };
    let legacy = format!(
        "x o\n\nprocedure main\n  o ^= {}x{}\n",
        "(".repeat(48),
        ")".repeat(47)
    );
    let docs = [
        ("file:///deep-casts/valid.rc", modern(""), "main", None),
        (
            "file:///deep-casts/broken.rc",
            modern(" +"),
            "main",
            Some(5),
        ),
        ("file:///deep-casts/legacy.rc", legacy, "o", Some(3)),
    ];
    let mut client = started();
    for (uri, text, symbol, line) in &docs {
        client.open(uri, text);
        let syms = client
            .result("textDocument/documentSymbol", doc(uri))
            .encode();
        assert!(syms.contains(&format!("\"{symbol}\"")), "{syms}");
        let found = client.diagnostics[*uri].encode();
        match line {
            None => assert_eq!(found, "[]"),
            Some(line) => {
                assert_eq!(found.matches("\"message\"").count(), 1, "{found}");
                assert!(found.contains("R-SYN-001"), "{found}");
                assert!(found.contains(&format!("\"line\":{line}")), "{found}");
            }
        }
    }
    client.close();
}
