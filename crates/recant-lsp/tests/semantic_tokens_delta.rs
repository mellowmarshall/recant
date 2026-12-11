#![doc = "Live stdio tests for LSP 3.17 `textDocument/semanticTokens/full/delta` (#1841)."]

#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use std::fs;
use std::path::PathBuf;
use support::{Client, field};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-lsp-sem-delta-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        format!("file://{}", path.to_str().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn doc(uri: &str) -> Json {
    object([("textDocument", object([("uri", string(uri))]))])
}

fn delta_params(uri: &str, previous_id: &str) -> Json {
    object([
        ("textDocument", object([("uri", string(uri))])),
        ("previousResultId", string(previous_id)),
    ])
}

fn pos(line: usize, character: usize) -> Json {
    object([("line", number(line)), ("character", number(character))])
}

fn did_change(client: &mut Client, uri: &str, version: i32, changes: Vec<Json>) {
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
                ("contentChanges", Json::Array(changes)),
            ]),
        ),
    ]));
}

fn did_close(client: &mut Client, uri: &str) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didClose")),
        ("params", doc(uri)),
    ]));
}

fn range_edit(sl: usize, sc: usize, el: usize, ec: usize, text: &str) -> Json {
    object([
        (
            "range",
            object([("start", pos(sl, sc)), ("end", pos(el, ec))]),
        ),
        ("text", string(text)),
    ])
}

fn full_edit(text: &str) -> Json {
    object([("text", string(text))])
}

fn decode_u32s(array: &Json) -> Vec<usize> {
    array
        .array()
        .unwrap()
        .iter()
        .map(|v| v.integer::<usize>().unwrap())
        .collect()
}

fn apply_delta(prev: &[usize], edits: &[Json]) -> Vec<usize> {
    let mut out = prev.to_vec();
    for edit in edits {
        let start = field(edit, "start").integer::<usize>().unwrap();
        let delete_count = field(edit, "deleteCount").integer::<usize>().unwrap();
        let inserted = edit.get("data").map(decode_u32s).unwrap_or_default();
        out.splice(start..start + delete_count, inserted);
    }
    out
}

fn error_code(resp: &Json) -> i32 {
    field(field(resp, "error"), "code")
        .integer::<i32>()
        .unwrap()
}

#[test]
fn initialize_advertises_semantic_tokens_full_delta_capability() {
    let mut client = Client::start();
    let init = client.initialize();
    let semantic = field(field(&init, "capabilities"), "semanticTokensProvider");
    assert_eq!(
        field(semantic, "full"),
        &object([("delta", Json::Bool(true))])
    );
    assert_eq!(field(semantic, "range"), &Json::Bool(true));
    assert!(semantic.get("legend").is_some());
    client.close();
}

#[test]
fn delta_tracks_incremental_edits_deletions_insertions_and_history_eviction() {
    let uri = "file:///sem-delta/edits.rc";
    let initial = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, initial);

    let full_v1 = client.result("textDocument/semanticTokens/full", doc(uri));
    let id1 = field(&full_v1, "resultId").str().unwrap().to_owned();
    let mut current = decode_u32s(field(&full_v1, "data"));
    assert!(!current.is_empty());

    let unchanged = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id1),
    );
    assert_eq!(field(&unchanged, "resultId").str(), Some(id1.as_str()));
    assert_eq!(field(&unchanged, "edits"), &Json::Array(vec![]));
    assert!(unchanged.get("data").is_none());

    did_change(&mut client, uri, 2, vec![range_edit(2, 0, 2, 0, "\n")]);
    let d2 = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id1),
    );
    assert!(d2.get("data").is_none(), "expected delta response: {d2:?}");
    let id2 = field(&d2, "resultId").str().unwrap().to_owned();
    assert_ne!(id2, id1);
    let edits2 = field(&d2, "edits").array().unwrap();
    assert_eq!(edits2.len(), 1);
    current = apply_delta(&current, edits2);
    let check2 = client.result("textDocument/semanticTokens/full", doc(uri));
    let id2_full = field(&check2, "resultId").str().unwrap().to_owned();
    assert_eq!(current, decode_u32s(field(&check2, "data")));

    did_change(
        &mut client,
        uri,
        3,
        vec![range_edit(1, 0, 1, 1, "xy"), range_edit(4, 2, 4, 3, "xy")],
    );
    let d3 = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id2_full),
    );
    let id3 = field(&d3, "resultId").str().unwrap().to_owned();
    current = apply_delta(&current, field(&d3, "edits").array().unwrap());
    let check3 = client.result("textDocument/semanticTokens/full", doc(uri));
    assert_eq!(current, decode_u32s(field(&check3, "data")));

    did_change(&mut client, uri, 4, vec![full_edit("")]);
    let d4 = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id3),
    );
    let id4 = field(&d4, "resultId").str().unwrap().to_owned();
    let edits4 = field(&d4, "edits").array().unwrap();
    assert_eq!(edits4.len(), 1);
    assert!(
        edits4[0].get("data").is_none(),
        "pure deletion should omit empty data: {edits4:?}"
    );
    current = apply_delta(&current, edits4);
    assert!(current.is_empty());

    did_change(&mut client, uri, 5, vec![range_edit(0, 0, 0, 0, initial)]);
    let d5 = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id4),
    );
    let edits5 = field(&d5, "edits").array().unwrap();
    assert_eq!(edits5.len(), 1);
    assert_eq!(field(&edits5[0], "start").integer::<usize>(), Some(0));
    assert_eq!(field(&edits5[0], "deleteCount").integer::<usize>(), Some(0));
    current = apply_delta(&current, edits5);
    assert_eq!(current, decode_u32s(field(&full_v1, "data")));

    let evicted = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(uri, &id1),
    );
    assert!(
        evicted.get("data").is_some() && evicted.get("edits").is_none(),
        "evicted resultId must fall back to full SemanticTokens: {evicted:?}"
    );
    assert_eq!(decode_u32s(field(&evicted, "data")), current);
    client.close();
}

#[test]
fn delta_isolates_uris_evicts_on_close_and_reflects_imported_edits() {
    let dir = TempDir::new("cross");
    let lib_src = "edition \"2027\"\nconst fn val() -> u32 { 1 }\n";
    let main_src =
        "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  x += lib::val()\n}\n";
    let lib_uri = dir.write("lib.rc", lib_src);
    let main_uri = dir.write("main.rc", main_src);

    let mut client = Client::start();
    client.initialize();
    client.open(&lib_uri, lib_src);
    client.open(&main_uri, main_src);

    let lib_full = client.result("textDocument/semanticTokens/full", doc(&lib_uri));
    let main_full = client.result("textDocument/semanticTokens/full", doc(&main_uri));
    let lib_id = field(&lib_full, "resultId").str().unwrap().to_owned();
    let main_id = field(&main_full, "resultId").str().unwrap().to_owned();
    let main_data = decode_u32s(field(&main_full, "data"));

    let cross_uri = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(&main_uri, &lib_id),
    );
    assert!(
        cross_uri.get("data").is_some() && cross_uri.get("edits").is_none(),
        "another URI's resultId must fall back to full response: {cross_uri:?}"
    );
    assert_eq!(decode_u32s(field(&cross_uri, "data")), main_data);

    let unknown = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(&main_uri, "unknown-id"),
    );
    assert!(unknown.get("data").is_some() && unknown.get("edits").is_none());

    did_change(
        &mut client,
        &lib_uri,
        2,
        vec![range_edit(1, 9, 1, 12, "other")],
    );
    let after_import_edit = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(&main_uri, &main_id),
    );
    assert!(
        after_import_edit.get("edits").is_some(),
        "delta on main.rc should reflect imported lib.rc edit: {after_import_edit:?}"
    );
    let patched = apply_delta(
        &main_data,
        field(&after_import_edit, "edits").array().unwrap(),
    );
    let fresh_main = client.result("textDocument/semanticTokens/full", doc(&main_uri));
    let fresh_id = field(&fresh_main, "resultId").str().unwrap().to_owned();
    assert_eq!(patched, decode_u32s(field(&fresh_main, "data")));
    assert_ne!(patched, main_data);

    let live_before_close = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(&main_uri, &fresh_id),
    );
    assert_eq!(
        field(&live_before_close, "resultId").str(),
        Some(fresh_id.as_str())
    );
    assert_eq!(field(&live_before_close, "edits"), &Json::Array(vec![]));
    assert!(live_before_close.get("data").is_none());

    did_close(&mut client, &main_uri);
    client.open(&main_uri, main_src);
    let after_close = client.result(
        "textDocument/semanticTokens/full/delta",
        delta_params(&main_uri, &fresh_id),
    );
    assert!(
        after_close.get("data").is_some() && after_close.get("edits").is_none(),
        "didClose must evict cached resultIds: {after_close:?}"
    );
    assert_ne!(
        field(&after_close, "resultId").str(),
        Some(fresh_id.as_str())
    );
    client.close();
}

#[test]
fn delta_rejects_invalid_params_and_handles_unopened_documents() {
    let uri = "file:///sem-delta/unopened.rc";
    let mut client = Client::start();
    client.initialize();

    assert_eq!(
        client.result(
            "textDocument/semanticTokens/full/delta",
            delta_params(uri, "1"),
        ),
        object([("data", Json::Array(vec![]))])
    );

    for params in [
        object([]),
        object([("textDocument", object([]))]),
        object([("textDocument", object([("uri", string(uri))]))]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            ("previousResultId", Json::Null),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            ("previousResultId", number(1)),
        ]),
        object([
            ("textDocument", object([("uri", number(1))])),
            ("previousResultId", string("1")),
        ]),
    ] {
        let resp = client.request("textDocument/semanticTokens/full/delta", params);
        assert_eq!(error_code(&resp), -32602, "{resp:?}");
    }
    client.close();
}
