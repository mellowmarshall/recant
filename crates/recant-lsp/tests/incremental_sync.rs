#![doc = "Live stdio tests for LSP 3.17 incremental `textDocument/didChange` synchronization (#1837)."]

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
            std::env::temp_dir().join(format!("recant-lsp-inc-sync-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> (PathBuf, String) {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        let uri = format!("file://{}", path.to_str().unwrap());
        (path, uri)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pos(line: i64, character: i64) -> Json {
    object([("line", number(line)), ("character", number(character))])
}

fn range_edit(sl: i64, sc: i64, el: i64, ec: i64, text: &str) -> Json {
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

fn did_change(client: &mut Client, uri: &str, version: i64, changes: Vec<Json>) {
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
        (
            "params",
            object([("textDocument", object([("uri", string(uri))]))]),
        ),
    ]));
}

fn pull_diag(client: &mut Client, uri: &str) -> Json {
    client.result(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(uri))]))]),
    )
}

fn workspace_diag(client: &mut Client) -> Json {
    client.result(
        "workspace/diagnostic",
        object([("previousResultIds", Json::Array(vec![]))]),
    )
}

fn doc_version(client: &mut Client, uri: &str) -> i32 {
    let report = workspace_diag(client);
    for item in field(&report, "items").array().unwrap() {
        if field(item, "uri").str() == Some(uri) {
            return field(item, "version").integer().unwrap();
        }
    }
    panic!("uri {uri} missing from workspace diagnostic report: {report:?}");
}

fn format_doc(client: &mut Client, uri: &str) -> Json {
    client.result(
        "textDocument/formatting",
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "options",
                object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))]),
            ),
        ]),
    )
}

fn hover_text(client: &mut Client, uri: &str, line: i64, character: i64) -> String {
    let hover = client.result(
        "textDocument/hover",
        object([
            ("textDocument", object([("uri", string(uri))])),
            ("position", pos(line, character)),
        ]),
    );
    field(field(&hover, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
}

#[test]
fn initialize_advertises_incremental_text_document_sync() {
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    assert_eq!(field(caps, "textDocumentSync").integer::<u8>(), Some(2));
    client.close();
}

#[test]
fn sequential_ranged_mixed_empty_and_range_length_edits() {
    let uri = "file:///inc-sync/basic.rc";
    let initial = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, initial);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    did_change(&mut client, uri, 2, vec![range_edit(3, 2, 3, 3, "y")]);
    assert_eq!(doc_version(&mut client, uri), 2);
    assert!(
        !field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "expected error for undeclared `y`"
    );

    did_change(
        &mut client,
        uri,
        3,
        vec![
            range_edit(2, 0, 2, 0, "y: u32\n"),
            range_edit(4, 7, 4, 8, "2"),
        ],
    );
    assert_eq!(doc_version(&mut client, uri), 3);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "sequential multi-edit should declare `y` and keep valid syntax"
    );
    assert!(hover_text(&mut client, uri, 4, 2).contains("y: u32"));
    let formatted = format_doc(&mut client, uri);
    assert_eq!(
        field(&formatted.array().unwrap()[0], "newText").str(),
        Some("edition \"2027\"\n\nx: u32\ny: u32\nfn main() {\n  y += 2\n}\n")
    );

    did_change(
        &mut client,
        uri,
        4,
        vec![object([
            ("range", object([("start", pos(4, 7)), ("end", pos(4, 8))])),
            ("rangeLength", number(1)),
            ("text", string("3")),
        ])],
    );
    assert_eq!(doc_version(&mut client, uri), 4);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    did_change(&mut client, uri, 5, vec![]);
    assert_eq!(doc_version(&mut client, uri), 5);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    did_change(
        &mut client,
        uri,
        6,
        vec![
            range_edit(0, 0, 0, 0, "broken"),
            full_edit("edition \"2027\"\nz: u32\nfn main() {\n  z += 9\n}\n"),
            range_edit(3, 7, 3, 8, "7"),
        ],
    );
    assert_eq!(doc_version(&mut client, uri), 6);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    assert!(hover_text(&mut client, uri, 3, 2).contains("z: u32"));
    let formatted_v6 = format_doc(&mut client, uri);
    assert_eq!(
        field(&formatted_v6.array().unwrap()[0], "newText").str(),
        Some("edition \"2027\"\n\nz: u32\nfn main() {\n  z += 7\n}\n")
    );
    client.close();
}

#[test]
fn utf16_surrogates_line_endings_clamping_and_empty_document() {
    let mut client = Client::start();
    client.initialize();

    let emoji_uri = "file:///inc-sync/emoji.rc";
    let emoji_src = "edition \"2027\"\n// \u{1F600}a\nx: u32\nfn main() {\n  x += 1\n}\n";
    client.open(emoji_uri, emoji_src);
    assert!(
        field(&pull_diag(&mut client, emoji_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    did_change(&mut client, emoji_uri, 2, vec![range_edit(1, 4, 1, 5, "X")]);
    assert_eq!(
        doc_version(&mut client, emoji_uri),
        1,
        "mid-surrogate start must reject change atomically"
    );

    did_change(
        &mut client,
        emoji_uri,
        2,
        vec![range_edit(1, 5, 1, 6, "b"), range_edit(1, 3, 1, 5, "ok")],
    );
    assert_eq!(doc_version(&mut client, emoji_uri), 2);
    assert!(
        field(&pull_diag(&mut client, emoji_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let crlf_uri = "file:///inc-sync/crlf.rc";
    let crlf_src = "edition \"2027\"\r\nx: u32\r\nfn main() {\r\n  x += 1\r\n}\r\n";
    client.open(crlf_uri, crlf_src);
    did_change(
        &mut client,
        crlf_uri,
        2,
        vec![
            range_edit(3, 0, 3, 2_147_483_647, "  x += 4"),
            range_edit(3, 8, 3, 8, "\r\n  x += 5"),
        ],
    );
    assert_eq!(doc_version(&mut client, crlf_uri), 2);
    assert!(
        field(&pull_diag(&mut client, crlf_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    did_change(&mut client, crlf_uri, 3, vec![range_edit(3, 8, 4, 10, "")]);
    assert_eq!(doc_version(&mut client, crlf_uri), 3);
    assert!(
        field(&pull_diag(&mut client, crlf_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let cr_uri = "file:///inc-sync/cr.rc";
    let cr_src = "edition \"2027\"\rx: u32\rfn main() {\r  x += 1\r}\r";
    client.open(cr_uri, cr_src);
    did_change(
        &mut client,
        cr_uri,
        2,
        vec![
            range_edit(3, 8, 4, 0, "\r  x += 2\r"),
            range_edit(5, 0, 5, 0, "\r"),
        ],
    );
    assert_eq!(doc_version(&mut client, cr_uri), 2);
    assert!(
        field(&pull_diag(&mut client, cr_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let empty_uri = "file:///inc-sync/empty.rc";
    client.open(empty_uri, "");
    did_change(
        &mut client,
        empty_uri,
        2,
        vec![range_edit(
            0,
            0,
            0,
            0,
            "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n",
        )],
    );
    assert_eq!(doc_version(&mut client, empty_uri), 2);
    assert!(
        field(&pull_diag(&mut client, empty_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    did_change(
        &mut client,
        empty_uri,
        3,
        vec![range_edit(5, 0, 5, 0, "\n")],
    );
    assert_eq!(doc_version(&mut client, empty_uri), 3);
    did_change(&mut client, empty_uri, 4, vec![range_edit(0, 0, 6, 0, "")]);
    assert_eq!(doc_version(&mut client, empty_uri), 4);
    assert!(
        !field(&pull_diag(&mut client, empty_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    client.close();
}

#[test]
fn invalid_or_stale_changes_fail_atomically_without_mutating_buffer() {
    let uri = "file:///inc-sync/atomic.rc";
    let src = "edition \"2027\"\nx: u32\nfn main() {\n  x += 1\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    did_change(
        &mut client,
        "file:///inc-sync/not-open.rc",
        2,
        vec![range_edit(0, 0, 0, 0, "x")],
    );
    did_change(&mut client, uri, 1, vec![range_edit(3, 2, 3, 3, "y")]);
    did_change(&mut client, uri, 0, vec![range_edit(3, 2, 3, 3, "y")]);
    did_change(&mut client, uri, 2, vec![range_edit(3, 5, 3, 2, "y")]);
    did_change(&mut client, uri, 2, vec![range_edit(4, 0, 2, 0, "y")]);
    did_change(&mut client, uri, 2, vec![range_edit(99, 0, 99, 0, "y")]);
    did_change(&mut client, uri, 2, vec![range_edit(0, 0, 99, 0, "y")]);
    did_change(
        &mut client,
        uri,
        2,
        vec![object([("range", Json::Null), ("text", string("bad"))])],
    );
    did_change(
        &mut client,
        uri,
        2,
        vec![object([
            ("range", object([("start", pos(3, 2)), ("end", pos(3, 3))])),
            ("rangeLength", number(-1)),
            ("text", string("y")),
        ])],
    );
    did_change(
        &mut client,
        uri,
        2,
        vec![object([
            ("rangeLength", number(1)),
            ("text", string("bad")),
        ])],
    );
    did_change(&mut client, uri, 2, vec![object([("text", number(42))])]);
    did_change(
        &mut client,
        uri,
        2,
        vec![
            range_edit(3, 2, 3, 3, "y"),
            range_edit(99, 0, 99, 0, "boom"),
        ],
    );
    did_change(
        &mut client,
        uri,
        2,
        vec![
            range_edit(3, 2, 3, 3, "y"),
            object([
                ("range", object([("start", pos(3, 2)), ("end", pos(3, 3))])),
                ("rangeLength", number(2_147_483_648_u64)),
                ("text", string("x")),
            ]),
        ],
    );
    did_change(
        &mut client,
        uri,
        2,
        vec![
            range_edit(3, 2, 3, 3, "y"),
            range_edit(3, 0, 3, 2_147_483_648, "  x += 1"),
        ],
    );
    did_change(
        &mut client,
        uri,
        2,
        vec![
            range_edit(3, 2, 3, 3, "y"),
            range_edit(2_147_483_648, 0, 2_147_483_648, 0, "x"),
        ],
    );

    assert_eq!(doc_version(&mut client, uri), 1);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "invalid or partially invalid batches must leave the buffer untouched"
    );
    assert!(hover_text(&mut client, uri, 3, 2).contains("x: u32"));

    did_change(
        &mut client,
        uri,
        2,
        vec![range_edit(3, 0, 3, 2_147_483_647, "  x += 9")],
    );
    assert_eq!(doc_version(&mut client, uri), 2);
    assert!(
        field(&pull_diag(&mut client, uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "retry at version 2 after rejected batches must succeed"
    );
    let formatted = format_doc(&mut client, uri);
    assert_eq!(
        field(&formatted.array().unwrap()[0], "newText").str(),
        Some("edition \"2027\"\n\nx: u32\nfn main() {\n  x += 9\n}\n")
    );
    client.close();
}

#[test]
fn cross_file_incremental_edit_refreshes_open_importer_and_close() {
    let dir = TempDir::new("cross-file");
    let lib_src = "edition \"2027\"\nfn step(v: &mut u32) {\n  v += 1\n}\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::step(&mut x)\n}\n";
    let (_, lib_uri) = dir.write("lib.rc", lib_src);
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    client.initialize();
    client.open(&lib_uri, lib_src);
    client.open(&main_uri, main_src);
    assert!(
        field(&pull_diag(&mut client, &main_uri), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    did_change(
        &mut client,
        &lib_uri,
        2,
        vec![range_edit(1, 3, 1, 7, "bump")],
    );
    assert!(
        !field(&pull_diag(&mut client, &main_uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "renaming `step` incrementally in lib.rc should break open main.rc"
    );

    did_change(
        &mut client,
        &main_uri,
        2,
        vec![range_edit(4, 12, 4, 16, "bump")],
    );
    assert!(
        field(&pull_diag(&mut client, &main_uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "updating main.rc incrementally to `bump` should clear diagnostics"
    );

    did_close(&mut client, &lib_uri);
    assert!(
        !field(&pull_diag(&mut client, &main_uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "closing lib.rc should reload on-disk `step` and flag `bump` in main.rc"
    );
    client.close();
}
