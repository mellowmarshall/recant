#![doc = "Evaluated values, checked cleanup edits and import links over real LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::*;

const URI: &str = "file:///lsp-v5/main.rc";

fn ranged(uri: &str, text: &str, start: usize, end: usize) -> Json {
    let mut params = doc(uri);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, start)),
            ("end", position(text, end)),
        ]),
    );
    params
}

fn clean(client: &mut Client, uri: &str) {
    client.result("textDocument/documentSymbol", doc(uri));
    assert_eq!(
        client.diagnostics.get(uri),
        Some(&Json::Array(vec![])),
        "{:?}",
        client.diagnostics
    );
}

fn change(client: &mut Client, uri: &str, text: &str) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(uri)), ("version", number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(text))])]),
                ),
            ]),
        ),
    ]));
    clean(client, uri);
}

fn actions(
    client: &mut Client,
    text: &str,
    start: usize,
    end: usize,
    only: Option<&[&str]>,
) -> Vec<Json> {
    let mut params = ranged(URI, text, start, end);
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(
            &mut context,
            "only",
            Json::Array(only.iter().map(|s| string(*s)).collect()),
        );
    }
    put(&mut params, "context", context);
    client
        .result("textDocument/codeAction", params)
        .array()
        .unwrap()
        .to_vec()
}

fn apply_action(client: &mut Client, text: &str, action: &Json) -> String {
    assert_eq!(field(action, "kind").str(), Some("refactor.rewrite"));
    let edits = field(field(field(action, "edit"), "changes"), URI);
    let next = apply(text, edits);
    assert_ne!(next, text);
    change(client, URI, &next);
    next
}

#[test]
fn capabilities_links_validation_and_unknown_document() {
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    assert_eq!(field(caps, "documentLinkProvider"), &object([]));
    for key in ["inlayHintProvider", "codeActionProvider", "hoverProvider"] {
        assert_eq!(field(caps, key), &Json::Bool(true));
    }
    for params in [
        Json::Null,
        object([]),
        number(2),
        string("bad"),
        doc_bad_uri(number(3)),
        object([("textDocument", string(URI))]),
    ] {
        invalid(&client.request("textDocument/documentLink", params));
    }
    assert_eq!(
        client.result("textDocument/documentLink", doc(URI)),
        Json::Array(vec![])
    );
    for uri in [
        "",
        "not-a-uri",
        "file:///bad%",
        "file:///bad%xx",
        "file:///bad path",
        "1file:///bad",
    ] {
        invalid(&client.request("textDocument/documentLink", doc(uri)));
    }
    assert_eq!(
        client.result("textDocument/documentLink", doc("untitled:main")),
        Json::Array(vec![])
    );
    client.close();
}

fn doc_bad_uri(uri: Json) -> Json {
    object([("textDocument", object([("uri", uri)]))])
}

#[test]
fn evaluated_constants_hints_hover_and_utf16_ranges() {
    let text = "edition \"2027\"\r\nstruct Point { x: u32, y: u32 }\r\nconst fn sum(a: u32, b: u32) -> u32 { a + b }\r\nconst N: u32 = 5\r\nconst NEG: i32 = -5\r\nconst FLAG: bool = true\r\nconst TOTAL = 100 + 10\r\nconst CALL = sum(7, 3)\r\nconst POINT = Point { x: 1, y: 2 }\r\nconst PAIR = (10, 20)\r\nconst SHORT: [u32; 4] = [0, 1, 1, 2]\r\nconst LONG: [u32; 16] = [i for i in 0..16]\r\nconst SIGNED: i32 = -3 - 4\r\nconst YES: bool = 1 == 1\r\nx: u32\r\nfn main() { x += TOTAL } // 😀\r\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    clean(&mut client, URI);
    let hints = client.result("textDocument/inlayHint", ranged(URI, text, 0, text.len()));
    let values: Vec<_> = hints
        .array()
        .unwrap()
        .iter()
        .filter(|h| field(h, "label").str().unwrap().starts_with("= "))
        .collect();
    let expected = [
        ("100 + 10", "110"),
        ("sum(7, 3)", "10"),
        ("Point { x: 1, y: 2 }", "Point { x: 1, y: 2 }"),
        ("(10, 20)", "(10, 20)"),
        ("[0, 1, 1, 2]", "[0, 1, 1, 2]"),
        ("[i for i in 0..16]", "[0, 1, 2, 3, 4, 5, ... (16)]"),
        ("-3 - 4", "-7"),
        ("1 == 1", "true"),
    ];
    assert_eq!(values.len(), expected.len(), "{values:?}");
    for (expr, value) in expected {
        let offset = text.find(expr).unwrap() + expr.len();
        let hint = values
            .iter()
            .find(|h| field(h, "position") == &position(text, offset))
            .unwrap();
        assert_eq!(
            field(hint, "label").str(),
            Some(format!("= {value}").as_str())
        );
        assert_eq!(field(hint, "paddingLeft"), &Json::Bool(true));
        let selected = client.result("textDocument/inlayHint", ranged(URI, text, offset, offset));
        assert!(selected.array().unwrap().contains(hint));
    }
    let prefix = text.find("const TOTAL").unwrap();
    assert!(
        client
            .result("textDocument/inlayHint", ranged(URI, text, 0, prefix))
            .array()
            .unwrap()
            .is_empty()
    );
    for (marker, value) in [
        ("TOTAL =", "110"),
        ("TOTAL }", "110"),
        ("NEG:", "-5"),
        ("FLAG:", "true"),
        ("PAIR =", "(10, 20)"),
    ] {
        let hover = client.result(
            "textDocument/hover",
            at(URI, text, text.find(marker).unwrap()),
        );
        let markdown = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(
            markdown.contains(&format!(
                "Value: {}{}{}",
                char::from(96),
                value,
                char::from(96)
            )),
            "{markdown}"
        );
        assert!(markdown.contains("constant"));
    }
    client.close();
}

#[test]
fn scalar_widths_and_nested_constant_values() {
    let mut client = Client::start();
    client.initialize();
    for (ty, expr, expected) in [
        ("u8", "1 + 2", "3"),
        ("i8", "-3 - 4", "-7"),
        ("u16", "256 + 1", "257"),
        ("i16", "-256 - 1", "-257"),
        ("u32", "100 + 10", "110"),
        ("i32", "-3 - 4", "-7"),
        ("u64", "4294967296 + 1", "4294967297"),
        ("i64", "-4294967296 - 1", "-4294967297"),
    ] {
        let text = format!("edition \"2027\"\nconst VALUE: {ty} = {expr}\nfn main() {{}}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let hints = client.result("textDocument/inlayHint", ranged(URI, &text, 0, text.len()));
        assert!(
            hints
                .array()
                .unwrap()
                .iter()
                .any(|h| field(h, "label").str() == Some(format!("= {expected}").as_str())),
            "{text}\n{hints:?}"
        );
    }
    client.close();
}

#[test]
fn zero_updates_operators_spellings_fields_tuples_and_legacy_blocks() {
    let mut client = Client::start();
    client.initialize();
    for op in ["+=", "-=", "^=", "rotl=", "rotr="] {
        for zero in ["0", "0x0", "0b0", "(0)", "0 as u32"] {
            let text = format!("edition \"2027\"\nx: u32\nfn main() {{ x {op} {zero}; }}\n");
            client.open(URI, &text);
            clean(&mut client, URI);
            let found = actions(
                &mut client,
                &text,
                0,
                text.len(),
                Some(&["refactor.rewrite"]),
            );
            let action = found
                .iter()
                .find(|a| field(a, "title").str().unwrap().contains("zero-update"))
                .unwrap_or_else(|| panic!("{text}: {found:?}"));
            apply_action(&mut client, &text, action);
        }
    }
    for (header, body) in [
        ("struct Point { x: u32 }\np: Point", "p.x += 0"),
        ("p: (u32, u32)", "p.1 += 0"),
    ] {
        let text = format!("edition \"2027\"\n{header}\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        apply_action(&mut client, &text, &found[0]);
    }
    let text = "u32 x\nprocedure main\nx += // 😀 retained\n0\n";
    client.open(URI, text);
    clean(&mut client, URI);
    let found = actions(&mut client, text, 0, text.len(), None);
    assert_eq!(found.len(), 1);
    let next = apply_action(&mut client, text, &found[0]);
    assert!(next.contains("skip"));
    assert!(next.contains("// 😀 retained"));
    client.close();
}

#[test]
fn inverse_pairs_comments_skip_identity_cast_and_action_filters() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "x += y; x -= y",
        "x -= y; x += y",
        "x ^= y; x ^= y",
        "x rotl= y; x rotr= y",
        "x rotr= y; x rotl= y",
    ] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            field(&found[0], "title")
                .str()
                .unwrap()
                .contains("inverse-pair")
        );
        apply_action(&mut client, &text, &found[0]);
    }
    for body in ["x <=> y; x <=> y", "x <=> y; y <=> x"] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            field(&found[0], "title")
                .str()
                .unwrap()
                .contains("double-swap")
        );
        apply_action(&mut client, &text, &found[0]);
    }
    for (body, rule, retained) in [
        ("skip; // keep 😀\n", "redundant-skip", "// keep 😀"),
        ("x += y as // keep 😀\n u32", "identity-cast", "// keep 😀"),
        ("x += y; // keep 😀\n x -= y", "inverse-pair", "// keep 😀"),
    ] {
        let text = format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{ {body} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        for only in [
            None,
            Some(&[][..]),
            Some(&["refactor"][..]),
            Some(&["refactor.rewrite"][..]),
        ] {
            let found = actions(&mut client, &text, 0, text.len(), only);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(field(&found[0], "title").str().unwrap().contains(rule));
        }
        for only in [
            "quickfix",
            "source.organizeImports",
            "refactor.extract",
            "refactor.rewrite.extra",
        ] {
            assert!(actions(&mut client, &text, 0, text.len(), Some(&[only])).is_empty());
        }
        assert!(actions(&mut client, &text, 0, 4, None).is_empty());
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert!(apply_action(&mut client, &text, &found[0]).contains(retained));
    }
    client.close();
}

#[test]
fn unsafe_cleanup_candidates_and_invalid_documents_are_not_offered() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "a[i] += 0",
        "x += y / z; x -= y / z",
        "x += y % z; x -= y % z",
        "x += a[i]; x -= a[i]",
        "cant f(&mut x); recant f(&mut x)",
        "x += y; x -= z",
        "x += (y as u8) as u32",
        "x += 1 as u32",
    ] {
        let text = format!(
            "edition \"2027\"\nx: u32\ny: u32\nz: u32\ni: u32\na: [u32; 4]\nfn f(v: &mut u32) {{ v += 1 }}\nfn main() {{ {body} }}\n"
        );
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(
            actions(&mut client, &text, 0, text.len(), Some(&["refactor"])).is_empty(),
            "{body}"
        );
    }
    let text = "edition \"2027\"\nx: u32\nfn main() { x += 0; missing += 1 }\n";
    client.open(URI, text);
    assert!(actions(&mut client, text, 0, text.len(), Some(&["refactor"])).is_empty());
    assert!(!client.diagnostics[URI].array().unwrap().is_empty());
    client.close();
}

#[test]
fn imported_values_open_buffer_changes_and_document_links() {
    let dir = std::env::temp_dir().join(format!("recant-lsp-v5-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("dep/src")).unwrap();
    std::fs::write(dir.join("recant.toml"), "[package]\nname = \"test\"\nversion = \"0.1.0\"\nedition = \"2027\"\n[dependencies]\nutil = { path = \"dep\" }\n").unwrap();
    std::fs::write(
        dir.join("lib.rc"),
        "edition \"2027\"\nconst CONST = 100 + 10\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("dep/src/math.rc"),
        "edition \"2027\"\nconst TWO = 1 + 1\n",
    )
    .unwrap();
    let uri = format!("file://{}", dir.join("main.rc").display());
    let lib_uri = format!("file://{}", dir.join("lib.rc").display());
    let text = "edition \"2027\"\nimport \"lib.rc\" as lib\nimport \"util/math.rc\" as util\nx: u32\nfn main() { x += lib::CONST }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(&uri, text);
    clean(&mut client, &uri);
    let hover = client.result(
        "textDocument/hover",
        at(&uri, text, text.find("CONST }").unwrap()),
    );
    assert!(hover.encode().contains("110"), "{hover:?}");
    let links = client.result("textDocument/documentLink", doc(&uri));
    assert_eq!(links.array().unwrap().len(), 2, "{links:?}");
    for (link, literal, target) in [
        (&links.array().unwrap()[0], "\"lib.rc\"", dir.join("lib.rc")),
        (
            &links.array().unwrap()[1],
            "\"util/math.rc\"",
            dir.join("dep/src/math.rc"),
        ),
    ] {
        let r = field(link, "range");
        assert_eq!(
            &text[byte(text, field(r, "start"))..byte(text, field(r, "end"))],
            literal
        );
        assert_eq!(
            field(link, "target").str(),
            Some(format!("file://{}", target.canonicalize().unwrap().display()).as_str())
        );
    }
    client.open(&lib_uri, "edition \"2027\"\nconst CONST = 200 + 20\n");
    let hover = client.result(
        "textDocument/hover",
        at(&uri, text, text.find("CONST }").unwrap()),
    );
    assert!(hover.encode().contains("220"), "{hover:?}");
    let missing = "edition \"2027\"\nimport \"missing.rc\"\nfn main() {}";
    client.open(&uri, missing);
    assert_eq!(
        client.result("textDocument/documentLink", doc(&uri)),
        Json::Array(vec![])
    );
    let std_text = "edition \"2027\"\nimport \"std/bits.rc\"\nfn main() {}";
    client.open(&uri, std_text);
    let links = client.result("textDocument/documentLink", doc(&uri));
    assert_eq!(links.array().unwrap().len(), 1, "{links:?}");
    assert!(
        field(&links.array().unwrap()[0], "target")
            .str()
            .unwrap()
            .ends_with("/bits.rc")
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn casts_preserve_narrow_normalization_and_follow_nested_cast_types() {
    let mut client = Client::start();
    client.initialize();
    for ty in ["u8", "i8", "u16", "i16", "bool"] {
        let text = format!("edition \"2027\"\nx: {ty}\ny: {ty}\nfn main() {{ x ^= y as {ty} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(
            actions(&mut client, &text, 0, text.len(), None).is_empty(),
            "{text}"
        );
    }
    for (ty, expr) in [
        ("u32", "(y as u8) as u32 as u32"),
        ("i32", "y as i32"),
        ("u64", "y as u64"),
        ("i64", "y as i64"),
    ] {
        let text = format!("edition \"2027\"\nx: {ty}\ny: {ty}\nfn main() {{ x += {expr} }}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        let found = actions(&mut client, &text, 0, text.len(), None);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        apply_action(&mut client, &text, &found[0]);
    }
    client.close();
}

#[test]
fn diagnostic_quickfix_filters_remain_independent() {
    let text = "fn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for only in [None, Some(&[][..]), Some(&["quickfix"][..])] {
        let found = actions(&mut client, text, 0, text.len(), only);
        assert!(!found.is_empty());
        assert!(
            found
                .iter()
                .all(|a| field(a, "kind").str() == Some("quickfix"))
        );
    }
    for only in ["refactor", "refactor.rewrite", "source.organizeImports"] {
        assert!(actions(&mut client, text, 0, text.len(), Some(&[only])).is_empty());
    }
    client.close();
}

#[test]
fn composite_const_function_results_and_imported_initializers() {
    let text = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst fn point(n: u32) -> Point { Point { x: n, y: n + 1 } }\nconst fn pair(n: u32) -> (u32, u32) { (n, n + 1) }\nconst P = point(3)\nconst T = pair(4)\nconst A: [Point; 2] = [point(1), point(2)]\nfn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    clean(&mut client, URI);
    let hints = client.result("textDocument/inlayHint", ranged(URI, text, 0, text.len()));
    for expected in [
        "= Point { x: 3, y: 4 }",
        "= (4, 5)",
        "= [Point { x: 1, y: 2 }, Point { x: 2, y: 3 }]",
    ] {
        assert!(
            hints
                .array()
                .unwrap()
                .iter()
                .any(|h| field(h, "label").str() == Some(expected)),
            "{hints:?}"
        );
    }
    client.open(
        "file:///lsp-v5/lib.rc",
        "edition \"2027\"\nconst V = 20 + 2\nconst fn twice(n: u32) -> u32 { n * 2 }\n",
    );
    let text = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst RESULT = lib::twice(lib::V)\nx: u32\nfn main() { x += RESULT }\n";
    client.open(URI, text);
    clean(&mut client, URI);
    let hints = client.result("textDocument/inlayHint", ranged(URI, text, 0, text.len()));
    assert!(
        hints
            .array()
            .unwrap()
            .iter()
            .any(|h| field(h, "label").str() == Some("= 44")),
        "{hints:?}"
    );
    client.close();
}

#[test]
fn import_link_ranges_cover_unicode_literals_and_skip_missing_neighbors() {
    let dir = std::env::temp_dir().join(format!("recant-lsp-v5-unicode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("value 😀.rc"), "const VALUE = 1 + 2\n").unwrap();
    let uri = format!("file://{}", dir.join("main.rc").display());
    let text = "import \"value 😀.rc\"\r\nimport \"missing.rc\"\r\nprocedure main skip\r\n";
    let mut client = Client::start();
    client.initialize();
    client.open(&uri, text);
    let links = client.result("textDocument/documentLink", doc(&uri));
    assert_eq!(links.array().unwrap().len(), 1);
    let link = &links.array().unwrap()[0];
    assert_eq!(
        field(link, "range"),
        &object([
            ("start", position(text, 7)),
            ("end", position(text, text.find('\r').unwrap()))
        ])
    );
    let expected = format!(
        "file://{}/value%20%F0%9F%98%80.rc",
        dir.canonicalize().unwrap().display()
    );
    assert_eq!(field(link, "target").str(), Some(expected.as_str()));
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn signed_partial_operations_memory_syntax_and_legacy_skip_are_retained() {
    let mut client = Client::start();
    client.initialize();
    for body in [
        "x += y /$ z; x -= y /$ z",
        "x += y %$ z; x -= y %$ z",
        "skip",
    ] {
        let text = format!("x\ny\nz\nprocedure main {body}\n");
        client.open(URI, &text);
        clean(&mut client, URI);
        assert!(actions(&mut client, &text, 0, text.len(), None).is_empty());
    }
    let text = "edition \"2027\"\ni: u32\nfn main() { m[i] += 0 }\n";
    client.open(URI, text);
    assert!(actions(&mut client, text, 0, text.len(), Some(&["refactor"])).is_empty());
    client.close();
}
