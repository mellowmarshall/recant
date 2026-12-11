#![doc = "LSP 3.17 pull diagnostics (`textDocument/diagnostic` and `workspace/diagnostic`) over stdio."]

#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object, string};
use support::*;

const CLEAN: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
const BROKEN: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += missing\n}\n";
const BROKEN_OTHER: &str = "edition \"2027\"\nx: u32\nfn main() {\n  x += ghost\n}\n";
const LIB_OK: &str = "edition \"2027\"\nconst fn two() -> u32 { 2 }\n";
const LIB_BAD: &str = "edition \"2027\"\nconst fn other() -> u32 { 2 }\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst N: u32 = lib::two()\nx: u32\nfn main() {\n  x += N\n}\n";

fn change(client: &mut Client, uri: &str, version: i32, text: &str) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(uri)), ("version", number(version))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(text))])]),
                ),
            ]),
        ),
    ]));
}

fn close_doc(client: &mut Client, uri: &str) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didClose")),
        (
            "params",
            object([("textDocument", object([("uri", string(uri))]))]),
        ),
    ]));
}

fn pull_doc(client: &mut Client, uri: &str, previous: Option<&str>) -> Json {
    let mut params = doc(uri);
    if let Some(previous) = previous {
        put(&mut params, "previousResultId", string(previous));
    }
    client.result("textDocument/diagnostic", params)
}

fn pull_workspace(client: &mut Client, previous: &[(&str, &str)]) -> Json {
    let ids = previous
        .iter()
        .map(|&(uri, value)| object([("uri", string(uri)), ("value", string(value))]))
        .collect();
    client.result(
        "workspace/diagnostic",
        object([("previousResultIds", Json::Array(ids))]),
    )
}

fn error_code(response: &Json) -> i32 {
    field(field(response, "error"), "code")
        .integer::<i32>()
        .unwrap()
}

#[test]
fn initialize_advertises_pull_diagnostics_capabilities() {
    let mut client = Client::start();
    let init = client.initialize();
    let provider = field(field(&init, "capabilities"), "diagnosticProvider");
    assert_eq!(field(provider, "interFileDependencies"), &Json::Bool(true));
    assert_eq!(field(provider, "workspaceDiagnostics"), &Json::Bool(true));
    client.close();
}

#[test]
fn document_pull_matches_publish_and_supports_previous_result_id() {
    let uri = "file:///pull-diag/doc.rc";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, BROKEN);

    let first = pull_doc(&mut client, uri, None);
    assert_eq!(field(&first, "kind").str(), Some("full"));
    let id1 = field(&first, "resultId").str().unwrap().to_owned();
    assert_eq!(id1.len(), 16);
    assert!(id1.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(field(&first, "items"), &client.diagnostics[uri]);
    assert!(!field(&first, "items").array().unwrap().is_empty());

    let unchanged = pull_doc(&mut client, uri, Some(&id1));
    assert_eq!(field(&unchanged, "kind").str(), Some("unchanged"));
    assert_eq!(field(&unchanged, "resultId").str(), Some(id1.as_str()));
    assert!(unchanged.get("items").is_none());

    let stale = pull_doc(&mut client, uri, Some("0000000000000000"));
    assert_eq!(field(&stale, "kind").str(), Some("full"));
    assert_eq!(field(&stale, "resultId").str(), Some(id1.as_str()));
    assert_eq!(field(&stale, "items"), field(&first, "items"));

    let mut with_meta = doc(uri);
    put(&mut with_meta, "previousResultId", Json::Null);
    put(&mut with_meta, "identifier", string("recant"));
    let meta = client.result("textDocument/diagnostic", with_meta);
    assert_eq!(field(&meta, "kind").str(), Some("full"));
    assert_eq!(field(&meta, "resultId").str(), Some(id1.as_str()));

    change(&mut client, uri, 2, BROKEN_OTHER);
    let updated = pull_doc(&mut client, uri, Some(&id1));
    assert_eq!(field(&updated, "kind").str(), Some("full"));
    let id2 = field(&updated, "resultId").str().unwrap().to_owned();
    assert_ne!(id2, id1);
    assert_eq!(field(&updated, "items"), &client.diagnostics[uri]);

    change(&mut client, uri, 3, CLEAN);
    let clean = pull_doc(&mut client, uri, Some(&id2));
    assert_eq!(field(&clean, "kind").str(), Some("full"));
    let id3 = field(&clean, "resultId").str().unwrap().to_owned();
    assert_ne!(id3, id2);
    assert_eq!(field(&clean, "items"), &Json::Array(vec![]));

    let clean_again = pull_doc(&mut client, uri, Some(&id3));
    assert_eq!(field(&clean_again, "kind").str(), Some("unchanged"));
    assert_eq!(field(&clean_again, "resultId").str(), Some(id3.as_str()));

    close_doc(&mut client, uri);
    let closed = pull_doc(&mut client, uri, Some(&id3));
    assert_eq!(field(&closed, "kind").str(), Some("full"));
    assert_eq!(field(&closed, "items"), &Json::Array(vec![]));
    assert!(closed.get("resultId").is_none());

    let unknown = pull_doc(&mut client, "file:///pull-diag/never-opened.rc", None);
    assert_eq!(field(&unknown, "kind").str(), Some("full"));
    assert_eq!(field(&unknown, "items"), &Json::Array(vec![]));
    assert!(unknown.get("resultId").is_none());
    client.close();
}

#[test]
fn document_pull_reflects_inter_file_dependency_edits() {
    let base = "file:///pull-diag-deps";
    let lib_uri = format!("{base}/lib.rc");
    let main_uri = format!("{base}/main.rc");
    let mut client = Client::start();
    client.initialize();
    client.open(&lib_uri, LIB_OK);
    client.open(&main_uri, IMPORTER);

    let clean = pull_doc(&mut client, &main_uri, None);
    assert_eq!(field(&clean, "kind").str(), Some("full"));
    assert_eq!(field(&clean, "items"), &Json::Array(vec![]));
    let clean_id = field(&clean, "resultId").str().unwrap().to_owned();

    change(&mut client, &lib_uri, 2, LIB_BAD);
    let broken = pull_doc(&mut client, &main_uri, Some(&clean_id));
    assert_eq!(field(&broken, "kind").str(), Some("full"));
    let broken_id = field(&broken, "resultId").str().unwrap().to_owned();
    assert_ne!(broken_id, clean_id);
    assert!(!field(&broken, "items").array().unwrap().is_empty());
    assert_eq!(field(&broken, "items"), &client.diagnostics[&main_uri]);

    change(&mut client, &lib_uri, 3, LIB_OK);
    let fixed = pull_doc(&mut client, &main_uri, Some(&broken_id));
    assert_eq!(field(&fixed, "kind").str(), Some("full"));
    assert_eq!(field(&fixed, "items"), &Json::Array(vec![]));
    assert_eq!(field(&fixed, "resultId").str(), Some(clean_id.as_str()));
    client.close();
}

#[test]
fn workspace_pull_returns_sorted_per_document_reports_and_caching() {
    let uri_a = "file:///pull-diag-ws/a.rc";
    let uri_b = "file:///pull-diag-ws/b.rc";
    let mut client = Client::start();
    client.initialize();
    client.open(uri_b, BROKEN);
    client.open(uri_a, CLEAN);

    let first = pull_workspace(&mut client, &[]);
    let items = field(&first, "items").array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(field(&items[0], "uri").str(), Some(uri_a));
    assert_eq!(field(&items[0], "version").integer(), Some(1));
    assert_eq!(field(&items[0], "kind").str(), Some("full"));
    assert_eq!(field(&items[0], "items"), &Json::Array(vec![]));
    assert_eq!(field(&items[1], "uri").str(), Some(uri_b));
    assert_eq!(field(&items[1], "version").integer(), Some(1));
    assert_eq!(field(&items[1], "kind").str(), Some("full"));
    assert_eq!(field(&items[1], "items"), &client.diagnostics[uri_b]);

    let id_a = field(&items[0], "resultId").str().unwrap().to_owned();
    let id_b = field(&items[1], "resultId").str().unwrap().to_owned();

    let both_unchanged = pull_workspace(&mut client, &[(uri_a, &id_a), (uri_b, &id_b)]);
    let items = field(&both_unchanged, "items").array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(field(&items[0], "kind").str(), Some("unchanged"));
    assert!(items[0].get("items").is_none());
    assert_eq!(field(&items[1], "kind").str(), Some("unchanged"));
    assert!(items[1].get("items").is_none());

    change(&mut client, uri_b, 2, CLEAN);
    let mixed = pull_workspace(&mut client, &[(uri_a, &id_a), (uri_b, &id_b)]);
    let items = field(&mixed, "items").array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(field(&items[0], "uri").str(), Some(uri_a));
    assert_eq!(field(&items[0], "version").integer(), Some(1));
    assert_eq!(field(&items[0], "kind").str(), Some("unchanged"));
    assert_eq!(field(&items[1], "uri").str(), Some(uri_b));
    assert_eq!(field(&items[1], "version").integer(), Some(2));
    assert_eq!(field(&items[1], "kind").str(), Some("full"));
    assert_eq!(field(&items[1], "items"), &Json::Array(vec![]));

    close_doc(&mut client, uri_b);
    let after_close = pull_workspace(&mut client, &[(uri_a, &id_a), (uri_b, &id_b)]);
    let items = field(&after_close, "items").array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(field(&items[0], "uri").str(), Some(uri_a));
    assert_eq!(field(&items[0], "kind").str(), Some("unchanged"));
    client.close();
}

#[test]
fn pull_diagnostics_reject_invalid_params() {
    let uri = "file:///pull-diag/invalid.rc";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, CLEAN);

    for params in [
        object([]),
        object([("textDocument", object([("uri", number(1))]))]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            ("previousResultId", number(42)),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            ("identifier", Json::Bool(true)),
        ]),
    ] {
        let resp = client.request("textDocument/diagnostic", params);
        assert_eq!(error_code(&resp), -32602, "{resp:?}");
    }

    for params in [
        Json::Null,
        Json::Array(vec![]),
        object([]),
        object([("previousResultIds", Json::Null)]),
        object([("previousResultIds", number(1))]),
        object([("previousResultIds", object([]))]),
        object([(
            "previousResultIds",
            Json::Array(vec![object([("uri", string(uri))])]),
        )]),
        object([(
            "previousResultIds",
            Json::Array(vec![object([("value", string("abc"))])]),
        )]),
        object([
            ("previousResultIds", Json::Array(vec![])),
            ("identifier", number(7)),
        ]),
    ] {
        let resp = client.request("workspace/diagnostic", params);
        assert_eq!(error_code(&resp), -32602, "{resp:?}");
    }
    client.close();
}
