#![doc = "Incremental `textDocument/didChange` atomic rejection and cross-file refresh tests."]

use crate::incremental_sync::{
    did_change, doc_version, format_doc, hover_text, pos, pull_diag, range_edit,
};
use crate::json::{Json, number, object, string};
use crate::protocol::{Client, TempDir, field};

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
    let dir = TempDir::new("inc-sync", "cross-file");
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

    client.did_close(&lib_uri);
    assert!(
        !field(&pull_diag(&mut client, &main_uri), "items")
            .array()
            .unwrap()
            .is_empty(),
        "closing lib.rc should reload on-disk `step` and flag `bump` in main.rc"
    );
    client.close();
}
