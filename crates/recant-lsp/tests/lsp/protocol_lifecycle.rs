#![doc = "Protocol lifecycle, framing, diagnostics, and endpoint parameter validation."]

use crate::json::{Json, number, object, string};
use crate::protocol::{Client, at, doc, example_source, field, invalid, position, put};
use crate::queries::{range_between, ranged_doc};

fn span(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("Cannot find {needle:?} in source"))
}

fn range(text: &str, offset: usize, width: usize) -> Json {
    range_between(text, offset, offset + width)
}

fn diagnostic<'a>(diagnostics: &'a [Json], code: &str) -> &'a Json {
    diagnostics
        .iter()
        .find(|diagnostic| field(diagnostic, "code").str() == Some(code))
        .unwrap_or_else(|| panic!("Missing diagnostic {code} in {diagnostics:?}"))
}

fn change_published(client: &mut Client, uri: &str, text: &str, version: i32) -> Vec<Json> {
    client.did_change(uri, version, text);
    client.published(uri, Some(version))
}

#[test]
fn park_diagnostics_self_update_actions_and_utf16_ranges() {
    let mut client = Client::start();
    client.initialize();
    client.notify("initialized", object([]));
    let (_, uri, text) = example_source("memory/park_stops.rc");
    client.open(&uri, &text);
    let diagnostics = client.published(&uri, Some(1));
    assert_eq!(diagnostics.len(), 2);
    let park = diagnostic(&diagnostics, "R-CHG-001");
    assert_eq!(
        field(park, "range"),
        &range(&text, text.rfind("a += b").unwrap(), "a += b".len())
    );
    assert_eq!(field(park, "severity").integer::<i32>(), Some(1));
    assert_eq!(field(park, "source").str(), Some("recant"));
    assert!(field(park, "message").str().unwrap().contains("L2"));
    diagnostic(&diagnostics, "R-CHG-008");

    let broken = text
        .replace("\na b\n", "\nx b\n")
        .replace("  parkz b;\n  a += b", "  skip;\n  x += x")
        .replace('\n', "\r\n");
    let diagnostics = change_published(&mut client, &uri, &broken, 2);
    assert_eq!(diagnostics.len(), 1);
    let update = diagnostic(&diagnostics, "R-WF-004");
    assert_eq!(
        field(update, "range"),
        &range(&broken, span(&broken, "x += x") + 5, 1)
    );
    assert!(field(update, "message").str().unwrap().contains("L1"));
    let hint = field(field(update, "data"), "hint").str().unwrap();
    assert!(hint.contains("use a"));
    let actions = client.result(
        "textDocument/codeAction",
        object([
            ("textDocument", object([("uri", string(&uri))])),
            ("range", field(update, "range").clone()),
            (
                "context",
                object([
                    ("diagnostics", Json::Array(diagnostics.clone())),
                    ("only", Json::Array(vec![string("quickfix")])),
                ]),
            ),
        ]),
    );
    let actions = actions.array().unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(field(&actions[0], "title").str(), Some(hint));
    assert_eq!(field(&actions[0], "kind").str(), Some("quickfix"));
    let cmd = field(&actions[0], "command");
    client.send_raw(
        &object([
            ("jsonrpc", string("2.0")),
            ("id", string("hint")),
            ("method", string("workspace/executeCommand")),
            ("params", cmd.clone()),
        ])
        .encode(),
    );
    let notice = client.read_msg();
    assert_eq!(field(&notice, "method").str(), Some("window/showMessage"));
    assert_eq!(field(field(&notice, "params"), "message").str(), Some(hint));
    assert_eq!(field(&client.read_msg(), "id").str(), Some("hint"));

    let fixed = broken.replace("x += x", "x += b");
    assert!(change_published(&mut client, &uri, &fixed, 3).is_empty());
    let missing_path = "import \"🧪-missing.rc\"";
    let shifted = format!("{missing_path}\r\n{fixed}");
    let diagnostics = change_published(&mut client, &uri, &shifted, 4);
    let import = diagnostics
        .iter()
        .find(|item| {
            field(item, "message")
                .str()
                .unwrap()
                .contains("🧪-missing.rc")
        })
        .unwrap();
    assert_eq!(
        field(import, "range"),
        &range(&shifted, 0, missing_path.len())
    );
    assert_eq!(
        field(field(field(import, "range"), "end"), "character").integer::<usize>(),
        Some(22)
    );

    let lex = fixed.replace("  x += b", "  🧪🧪");
    let diagnostics = change_published(&mut client, &uri, &lex, 5);
    let bad = diagnostic(&diagnostics, "R-LEX-001");
    assert_eq!(
        field(bad, "range"),
        &range(&lex, span(&lex, "🧪🧪"), "🧪🧪".len())
    );
    let syntax = fixed.replace("  x += b", "  x +=");
    let diagnostics = change_published(&mut client, &uri, &syntax, 6);
    diagnostic(&diagnostics, "R-SYN-001");
    client.did_close(&uri);
    assert!(client.published(&uri, None).is_empty());
    client.close();
}

#[test]
fn rpc_errors_and_exit_status_preserve_session_boundaries() {
    let mut client = Client::start();
    let early = client.request("textDocument/hover", object([]));
    assert_eq!(
        field(field(&early, "error"), "code").integer::<i32>(),
        Some(-32002)
    );
    client.initialize();
    client.notify("initialized", object([]));
    client.send_framed(r#"{"jsonrpc":"2.0","id":99,"method":"textDocument/hover","params":{}}"#);
    let framed = client.read_msg();
    assert_eq!(field(&framed, "id").integer::<i32>(), Some(99));
    invalid(&framed);
    client.send_raw("{");
    let malformed = client.read_msg();
    assert_eq!(field(&malformed, "id"), &Json::Null);
    assert_eq!(
        field(field(&malformed, "error"), "code").integer::<i32>(),
        Some(-32700)
    );
    client.send_raw(r#"{"jsonrpc":"2.0","method":42,"id":1}"#);
    let invalid_req = client.read_msg();
    assert_eq!(field(&invalid_req, "id"), &Json::Null);
    assert_eq!(
        field(field(&invalid_req, "error"), "code").integer::<i32>(),
        Some(-32600)
    );
    client.send_raw(r#"{"jsonrpc":"2.0","method":"unknown","id":"\ud83e\uddea"}"#);
    let unknown = client.read_msg();
    assert_eq!(field(&unknown, "id").str(), Some("🧪"));
    assert_eq!(
        field(field(&unknown, "error"), "code").integer::<i32>(),
        Some(-32601)
    );
    let params = client.request("textDocument/hover", object([]));
    invalid(&params);
    client.notify("unknown", object([]));
    client.close();

    let mut early = Client::start();
    early.notify("exit", Json::Null);
    early.wait_exit(1);
    let mut eof = Client::start();
    eof.wait_exit(0);
}

#[test]
fn malformed_params_rejected_across_all_endpoints() {
    let uri = "file:///protocol-validation/main.rc";
    let text = "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn bump(&mut self) { self.x += 1 } }\np: Point\nfn idle() {}\nfn main() {\n  local t: u32 = 1 { t += 1 } delocal t = 2\n}\n";
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    for key in [
        "documentHighlightProvider",
        "inlayHintProvider",
        "codeActionProvider",
        "workspaceSymbolProvider",
        "foldingRangeProvider",
        "selectionRangeProvider",
        "typeDefinitionProvider",
        "callHierarchyProvider",
        "implementationProvider",
        "linkedEditingRangeProvider",
    ] {
        assert_eq!(field(caps, key), &Json::Bool(true), "{key}");
    }
    assert_eq!(
        field(field(caps, "signatureHelpProvider"), "triggerCharacters"),
        &Json::Array(vec![string("("), string(",")])
    );
    assert_eq!(
        field(caps, "codeLensProvider"),
        &object([("resolveProvider", Json::Bool(false))])
    );
    let zero_pos = object([("line", number(0)), ("character", number(0))]);
    let zero_range = object([("start", zero_pos.clone()), ("end", zero_pos.clone())]);

    for method in [
        "textDocument/documentHighlight",
        "textDocument/inlayHint",
        "textDocument/implementation",
        "textDocument/linkedEditingRange",
    ] {
        for params in [
            Json::Null,
            object([]),
            doc(uri),
            object([("position", zero_pos.clone())]),
            object([("textDocument", string(uri))]),
            object([("textDocument", Json::Null), ("position", zero_pos.clone())]),
            object([("textDocument", object([])), ("position", zero_pos.clone())]),
            string("invalid"),
            number(-1),
        ] {
            invalid(&client.request(method, params));
        }
        for bad in [
            Json::Null,
            object([]),
            string("bad"),
            object([("line", number(1))]),
            object([("line", number(-1)), ("character", number(0))]),
            object([("line", number(0)), ("character", number(-1))]),
            object([("line", number(0)), ("character", string("1"))]),
            object([
                ("line", Json::Number("0.5".into())),
                ("character", number(0)),
            ]),
        ] {
            let mut params = doc(uri);
            if method.ends_with("inlayHint") {
                put(
                    &mut params,
                    "range",
                    object([("start", bad.clone()), ("end", position("", 0))]),
                );
                invalid(&client.request(method, params.clone()));
                put(
                    &mut params,
                    "range",
                    object([("start", position("", 0)), ("end", bad)]),
                );
            } else {
                put(&mut params, "position", bad);
            }
            invalid(&client.request(method, params));
        }
    }
    assert_eq!(
        client.result("textDocument/documentHighlight", at(uri, text, 0)),
        Json::Array(vec![])
    );
    let whole = ranged_doc(uri, text, 0, text.len());
    assert_eq!(
        client.result("textDocument/inlayHint", whole),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result(
            "textDocument/semanticTokens/range",
            object([
                ("textDocument", object([("uri", string(uri))])),
                ("range", zero_range.clone()),
            ]),
        ),
        object([("data", Json::Array(vec![]))])
    );
    for method in [
        "workspace/symbol",
        "textDocument/foldingRange",
        "textDocument/signatureHelp",
        "textDocument/selectionRange",
    ] {
        for params in [
            Json::Null,
            object([]),
            Json::Array(vec![]),
            string("bad"),
            number(-1),
        ] {
            let response = client.request(method, params);
            assert!(response.get("result").is_some() || response.get("error").is_some());
        }
    }
    client.open(uri, text);
    for bad in [
        Json::Null,
        object([]),
        object([("line", number(-1)), ("character", number(-1))]),
        object([("line", number(9999)), ("character", number(9999))]),
        string("bad"),
    ] {
        let mut params = doc(uri);
        put(&mut params, "position", bad);
        let response = client.request("textDocument/signatureHelp", params);
        assert!(response.get("error").is_some() || response.get("result") == Some(&Json::Null));
    }
    assert_eq!(
        client.result("textDocument/selectionRange", doc(uri)),
        Json::Array(vec![])
    );
    for method in [
        "textDocument/typeDefinition",
        "textDocument/prepareCallHierarchy",
        "callHierarchy/incomingCalls",
        "callHierarchy/outgoingCalls",
        "textDocument/codeLens",
    ] {
        let expected = if matches!(
            method,
            "textDocument/typeDefinition" | "textDocument/prepareCallHierarchy"
        ) {
            Json::Null
        } else {
            Json::Array(Vec::new())
        };
        for params in [
            Json::Null,
            object([]),
            string("invalid"),
            number(-1),
            Json::Array(vec![]),
            object([("textDocument", Json::Null)]),
            object([("item", Json::Null)]),
            object([("item", object([("data", string("bad"))]))]),
        ] {
            assert_eq!(client.result(method, params), expected, "{method}");
        }
    }
    for method in [
        "textDocument/typeDefinition",
        "textDocument/prepareCallHierarchy",
    ] {
        for pos in [
            Json::Null,
            object([]),
            object([("line", number(-1)), ("character", number(0))]),
            object([("line", number(999999)), ("character", number(0))]),
            object([("line", number(2)), ("character", number(999999))]),
        ] {
            let mut params = doc(uri);
            put(&mut params, "position", pos);
            assert_eq!(client.result(method, params), Json::Null);
        }
    }
    for params in [doc(uri), Json::Null, Json::Array(vec![])] {
        let resp = client.request("textDocument/semanticTokens/range", params);
        assert!(resp.get("result").is_none());
        invalid(&resp);
    }
    for bad_range in [
        Json::Null,
        number(3),
        string("0:0-1:0"),
        Json::Array(vec![zero_pos.clone(), zero_pos.clone()]),
        object([]),
        object([("start", zero_pos.clone())]),
        object([("end", zero_pos.clone())]),
        object([("start", Json::Null), ("end", zero_pos.clone())]),
        object([("start", zero_pos.clone()), ("end", number(1))]),
        object([
            ("start", object([("line", number(0))])),
            ("end", zero_pos.clone()),
        ]),
        object([
            ("start", zero_pos.clone()),
            ("end", object([("character", number(0))])),
        ]),
        object([
            (
                "start",
                object([("line", string("0")), ("character", number(0))]),
            ),
            ("end", zero_pos.clone()),
        ]),
        object([
            ("start", zero_pos),
            (
                "end",
                object([("line", number(1)), ("character", number(-1))]),
            ),
        ]),
    ] {
        let mut params = doc(uri);
        put(&mut params, "range", bad_range);
        let resp = client.request("textDocument/semanticTokens/range", params);
        assert!(resp.get("result").is_none());
        invalid(&resp);
    }
    for document in [None, Some(Json::Null), Some(object([])), Some(string(uri))] {
        let mut params = object([("range", zero_range.clone())]);
        if let Some(document) = document {
            put(&mut params, "textDocument", document);
        }
        invalid(&client.request("textDocument/semanticTokens/range", params));
    }
    invalid(&client.request(
        "textDocument/semanticTokens/range",
        object([("textDocument", object([("uri", number(1))]))]),
    ));
    let reversed = ranged_doc(uri, text, text.len(), 0);
    assert_eq!(
        client.result("textDocument/inlayHint", reversed),
        Json::Array(vec![])
    );
    let mut oob = doc(uri);
    put(
        &mut oob,
        "position",
        object([("line", number(99)), ("character", number(0))]),
    );
    assert_eq!(
        client.result("textDocument/documentHighlight", oob),
        Json::Array(vec![])
    );
    assert_eq!(
        client.result(
            "textDocument/documentHighlight",
            at(uri, text, span(text, "{}"))
        ),
        Json::Array(vec![])
    );
    let main_item = client.result(
        "textDocument/prepareCallHierarchy",
        at(uri, text, span(text, "main()")),
    );
    let item_obj = main_item.array().unwrap()[0].clone();
    for name in ["uri", "start", "name", "owner", "isConstFn"] {
        let mut item = item_obj.clone();
        let mut data = field(&item, "data").clone();
        put(&mut data, name, Json::Array(vec![number(-1)]));
        put(&mut item, "data", data);
        for method in ["callHierarchy/incomingCalls", "callHierarchy/outgoingCalls"] {
            assert!(
                client
                    .result(method, object([("item", item.clone())]))
                    .array()
                    .unwrap()
                    .is_empty()
            );
        }
    }
    assert!(
        !client
            .result(
                "textDocument/implementation",
                at(uri, text, span(text, "struct Point") + 7),
            )
            .array()
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .result(
                "textDocument/linkedEditingRange",
                at(uri, text, span(text, "local t") + 6),
            )
            .get("ranges")
            .is_some()
    );
    let good_range = ranged_doc(uri, text, 0, span(text, "impl Point"));
    let tokens = client.result("textDocument/semanticTokens/range", good_range);
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    client.close();
}
