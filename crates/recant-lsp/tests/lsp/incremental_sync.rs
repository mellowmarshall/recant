#![doc = "Incremental `textDocument/didChange` synchronization core edit and encoding tests."]

use crate::json::{Json, number, object, string};
use crate::protocol::{Client, doc, field};

pub(crate) fn pos(line: i64, character: i64) -> Json {
    object([("line", number(line)), ("character", number(character))])
}

pub(crate) fn range_edit(sl: i64, sc: i64, el: i64, ec: i64, text: &str) -> Json {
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

pub(crate) fn did_change(client: &mut Client, uri: &str, version: i64, changes: Vec<Json>) {
    client.notify(
        "textDocument/didChange",
        object([
            (
                "textDocument",
                object([("uri", string(uri)), ("version", number(version))]),
            ),
            ("contentChanges", Json::Array(changes)),
        ]),
    );
}

pub(crate) fn pull_diag(client: &mut Client, uri: &str) -> Json {
    client.result("textDocument/diagnostic", doc(uri))
}

pub(crate) fn doc_version(client: &mut Client, uri: &str) -> i32 {
    let report = client.result(
        "workspace/diagnostic",
        object([("previousResultIds", Json::Array(vec![]))]),
    );
    for item in field(&report, "items").array().unwrap() {
        if field(item, "uri").str() == Some(uri) {
            return field(item, "version").integer().unwrap();
        }
    }
    panic!("uri {uri} missing from workspace diagnostic report: {report:?}");
}

pub(crate) fn format_doc(client: &mut Client, uri: &str) -> Json {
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

pub(crate) fn hover_text(client: &mut Client, uri: &str, line: i64, character: i64) -> String {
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
