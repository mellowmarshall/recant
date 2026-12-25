#![doc = "Watched-file synchronization for direct imports, manifests, open-buffer precedence, and batches."]

use crate::json::{Json, number, object, string};
use crate::protocol::{Client, TempDir, doc, field};
use crate::queries::published_codes;
use std::fs;

pub(crate) fn watched_event(uri: &str, kind: i64) -> Json {
    object([("uri", string(uri)), ("type", number(kind))])
}

pub(crate) fn send_watched(client: &mut Client, events: Vec<Json>) {
    client.notify(
        "workspace/didChangeWatchedFiles",
        object([("changes", Json::Array(events))]),
    );
}

pub(crate) fn pull_diag(client: &mut Client, uri: &str) -> Vec<Json> {
    let report = client.result("textDocument/diagnostic", doc(uri));
    field(&report, "items").array().unwrap().to_vec()
}

fn definition(client: &mut Client, uri: &str, line: usize, character: usize) -> Json {
    client.result(
        "textDocument/definition",
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(line)), ("character", number(character))]),
            ),
        ]),
    )
}

fn hover_text(client: &mut Client, uri: &str, line: usize, character: usize) -> String {
    let hover = client.result(
        "textDocument/hover",
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(line)), ("character", number(character))]),
            ),
        ]),
    );
    field(field(&hover, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
}

#[test]
fn direct_and_transitive_import_create_modify_and_delete_refresh_open_document() {
    let dir = TempDir::new("watched", "imports");
    let main_src =
        "edition \"2027\"\nimport \"a.rc\" as a\nx: u32\nfn main() {\n  cant a::bump(&mut x)\n}\n";
    let a_src =
        "edition \"2027\"\nimport \"b.rc\" as b\nfn bump(v: &mut u32) {\n  v += b::leaf()\n}\n";
    let b_ok = "edition \"2027\"\nconst fn leaf() -> u32 { 4 }\n";
    let b_bad = "edition \"2027\"\nconst fn other() -> u32 { 4 }\n";

    let (_, main_uri) = dir.write("main.rc", main_src);
    let a_uri = dir.uri("a.rc");

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    let missing_diags = pull_diag(&mut client, &main_uri);
    assert!(
        published_codes(&missing_diags)
            .iter()
            .any(|c| c == "R-WF-025"),
        "missing a.rc should report R-WF-025: {missing_diags:?}"
    );
    assert!(
        definition(&mut client, &main_uri, 4, 11) == Json::Null
            || definition(&mut client, &main_uri, 4, 11)
                .array()
                .is_some_and(|a| a.is_empty()),
        "definition must be absent while a.rc is missing"
    );

    let (_, b_uri) = dir.write("b.rc", b_ok);
    let (a_path, _) = dir.write("a.rc", a_src);
    send_watched(&mut client, vec![watched_event(&a_uri, 1)]);
    assert!(
        pull_diag(&mut client, &main_uri).is_empty(),
        "creating a.rc and notifying watched files should clear diagnostics"
    );
    assert!(hover_text(&mut client, &main_uri, 4, 11).contains("bump"));
    let def_created = definition(&mut client, &main_uri, 4, 11);
    assert_eq!(
        field(&def_created, "uri").str(),
        Some(a_uri.as_str()),
        "definition should point to created a.rc: {def_created:?}"
    );

    let _ = dir.write("b.rc", b_bad);
    send_watched(&mut client, vec![watched_event(&b_uri, 2)]);
    assert!(
        !pull_diag(&mut client, &main_uri).is_empty(),
        "modifying transitive dependency b.rc should surface diagnostics in main.rc"
    );

    let _ = dir.write("b.rc", b_ok);
    send_watched(&mut client, vec![watched_event(&b_uri, 2)]);
    assert!(pull_diag(&mut client, &main_uri).is_empty());

    fs::remove_file(&a_path).unwrap();
    send_watched(&mut client, vec![watched_event(&a_uri, 3)]);
    let deleted_diags = pull_diag(&mut client, &main_uri);
    assert!(
        published_codes(&deleted_diags)
            .iter()
            .any(|c| c == "R-WF-025"),
        "deleting a.rc should immediately restore R-WF-025: {deleted_diags:?}"
    );
    let def_deleted = definition(&mut client, &main_uri, 4, 11);
    assert!(
        def_deleted == Json::Null || def_deleted.array().is_some_and(|a| a.is_empty()),
        "definition must clear after a.rc is deleted: {def_deleted:?}"
    );
    client.close();
}

#[test]
fn manifest_missing_subdir_package_and_shadowing_candidates_refresh() {
    let dir = TempDir::new("watched", "manifest-candidates");
    let _ = dir.write(
        "app/recant.toml",
        "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = '../pkg'\n",
    );
    fs::create_dir_all(dir.path().join("pkg/src")).unwrap();
    let sub_main = "edition \"2027\"\nimport \"sub/lib.rc\" as sub\nx: u32\nfn main() {\n  x += sub::one()\n}\n";
    let pkg_main = "edition \"2027\"\nimport \"pkg/leaf.rc\" as leaf\nx: u32\nfn main() {\n  x += leaf::val()\n}\n";
    let (_, sub_main_uri) = dir.write("app/sub_main.rc", sub_main);
    let (_, pkg_main_uri) = dir.write("app/pkg_main.rc", pkg_main);

    let mut client = Client::start();
    client.initialize();
    client.open(&sub_main_uri, sub_main);
    client.open(&pkg_main_uri, pkg_main);
    assert!(!pull_diag(&mut client, &sub_main_uri).is_empty());
    assert!(!pull_diag(&mut client, &pkg_main_uri).is_empty());

    let (_, sub_lib_uri) = dir.write(
        "app/sub/lib.rc",
        "edition \"2027\"\nconst fn one() -> u32 { 1 }\n",
    );
    send_watched(&mut client, vec![watched_event(&sub_lib_uri, 1)]);
    assert!(
        pull_diag(&mut client, &sub_main_uri).is_empty(),
        "creating missing sub/lib.rc inside a manifest project must refresh"
    );

    let (_, src_leaf_uri) = dir.write(
        "pkg/src/leaf.rc",
        "edition \"2027\"\nconst fn val() -> u32 { 2 }\n",
    );
    send_watched(&mut client, vec![watched_event(&src_leaf_uri, 1)]);
    assert!(
        pull_diag(&mut client, &pkg_main_uri).is_empty(),
        "creating declared package module pkg/src/leaf.rc must refresh"
    );

    let (_, top_leaf_uri) = dir.write(
        "pkg/leaf.rc",
        "edition \"2027\"\nconst fn wrong() -> u32 { 2 }\n",
    );
    send_watched(&mut client, vec![watched_event(&top_leaf_uri, 1)]);
    assert!(
        !pull_diag(&mut client, &pkg_main_uri).is_empty(),
        "creating higher-priority pkg/leaf.rc while pkg/src/leaf.rc is in use must shadow and refresh"
    );
    client.close();
}

#[test]
fn recant_toml_create_modify_and_delete_refreshes_project_documents() {
    let dir = TempDir::new("watched", "manifest");
    let _ = dir.write(
        "pkg/util.rc",
        "edition \"2027\"\nconst fn k() -> u32 { 3 }\n",
    );
    let main_src =
        "edition \"2027\"\nimport \"pkg/util.rc\" as u\nx: u32\nfn main() {\n  x += u::k()\n}\n";
    let (_, main_uri) = dir.write("app/src/main.rc", main_src);
    let manifest_good = "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = '../pkg'\n";
    let manifest_bad =
        "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = '../missing'\n";

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    assert!(!pull_diag(&mut client, &main_uri).is_empty());

    let (manifest_path, manifest_uri) = dir.write("app/recant.toml", manifest_good);
    send_watched(&mut client, vec![watched_event(&manifest_uri, 1)]);
    assert!(
        pull_diag(&mut client, &main_uri).is_empty(),
        "creating recant.toml should resolve package import in open app/src/main.rc"
    );

    let _ = dir.write("app/recant.toml", manifest_bad);
    send_watched(&mut client, vec![watched_event(&manifest_uri, 2)]);
    assert!(!pull_diag(&mut client, &main_uri).is_empty());

    let _ = dir.write("app/recant.toml", manifest_good);
    send_watched(&mut client, vec![watched_event(&manifest_uri, 2)]);
    assert!(pull_diag(&mut client, &main_uri).is_empty());

    fs::remove_file(&manifest_path).unwrap();
    send_watched(&mut client, vec![watched_event(&manifest_uri, 3)]);
    assert!(!pull_diag(&mut client, &main_uri).is_empty());
    client.close();
}

#[test]
fn open_buffer_precedence_batch_deduplication_and_malformed_rejection() {
    let dir = TempDir::new("watched", "dedup");
    let lib_ok = "edition \"2027\"\nconst fn a() -> u32 { 1 }\n";
    let lib_bad = "edition \"2027\"\nconst fn wrong() -> u32 { 1 }\n";
    let extra_ok = "edition \"2027\"\nconst fn b() -> u32 { 2 }\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nimport \"extra.rc\" as ex\nx: u32\nfn main() {\n  x += lib::a() + ex::b()\n}\n";
    let other_src = "edition \"2027\"\ny: u32\nfn main() {\n  y += 1\n}\n";

    let (_, lib_uri) = dir.write("lib.rc", lib_ok);
    let (_, extra_uri) = dir.write("extra.rc", extra_ok);
    let (_, main_uri) = dir.write("main.rc", main_src);
    let (_, other_uri) = dir.write("other.rc", other_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open(&lib_uri, lib_ok);
    client.open(&main_uri, main_src);
    client.open(&other_uri, other_src);
    let (init_notices, _) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(init_notices.len(), 3);

    let _ = dir.write("lib.rc", lib_bad);
    send_watched(&mut client, vec![watched_event(&lib_uri, 2)]);
    let (notices_open, diag_open) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        notices_open.is_empty(),
        "disk change on open buffer must not emit notifications: {notices_open:?}"
    );
    assert!(
        field(field(&diag_open, "result"), "items")
            .array()
            .unwrap()
            .is_empty(),
        "open lib.rc buffer must take precedence over broken disk copy"
    );

    client.did_close(&lib_uri);
    let (_, diag_closed) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        !field(field(&diag_closed, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let _ = dir.write("lib.rc", lib_ok);
    for bad in [
        object([("changes", Json::Null)]),
        object([("changes", Json::Array(vec![watched_event(&lib_uri, 0)]))]),
        object([("changes", Json::Array(vec![watched_event(&lib_uri, 4)]))]),
        object([(
            "changes",
            Json::Array(vec![object([
                ("uri", string(&lib_uri)),
                ("type", string("2")),
            ])]),
        )]),
        object([(
            "changes",
            Json::Array(vec![
                watched_event(&lib_uri, 2),
                watched_event(&extra_uri, 99),
            ]),
        )]),
    ] {
        client.notify("workspace/didChangeWatchedFiles", bad);
    }
    let (bad_notices, diag_after_bad) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        bad_notices.is_empty(),
        "malformed batches must be ignored: {bad_notices:?}"
    );
    assert!(
        !field(field(&diag_after_bad, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    send_watched(
        &mut client,
        vec![
            watched_event(&lib_uri, 2),
            watched_event(&extra_uri, 2),
            watched_event(&lib_uri, 2),
        ],
    );
    let (batch_notices, diag_clean) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(
        batch_notices.len(),
        1,
        "multi-event batch must publish exactly one deduplicated diagnostic for main.rc: {batch_notices:?}"
    );
    assert_eq!(
        field(field(&batch_notices[0], "params"), "uri").str(),
        Some(main_uri.as_str())
    );
    assert!(
        field(field(&diag_clean, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    client.close();
}
