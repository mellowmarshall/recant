#![doc = "Live stdio tests for LSP 3.17 `workspace/didRenameFiles` and directory/symlink moves."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, TempDir, doc, field, file_uri};
use crate::queries::published_codes;
use crate::rename_files_will::{did_rename, move_item, rename_params};
use std::fs;

#[test]
fn did_rename_validates_atomically_refreshes_once_and_preserves_open_buffers() {
    let dir = TempDir::new("rename", "did-rename");
    let good_disk = "edition \"2027\"\nfn bump(x: &mut u32) {\n  x += 2\n}\n";
    let bad_open = "edition \"2027\"\nfn other(x: &mut u32) {\n  x += 9\n}\n";
    let (old_path, old_uri) = dir.write("old.rc", good_disk);
    let (disk_path, disk_uri) = dir.write("disk_good.rc", good_disk);
    let new_path = dir.path().join("new.rc");
    let new_uri = file_uri(&new_path);
    let keep_lib_path = dir.path().join("keep_lib.rc");
    let keep_lib_uri = file_uri(&keep_lib_path);
    let wait_src = "edition \"2027\"\nimport \"new.rc\" as n\nx: u32\nfn main() {\n  cant n::bump(&mut x)\n}\n";
    let (_, wait_uri) = dir.write("wait.rc", wait_src);
    let old_imp_src = "edition \"2027\"\nimport \"old.rc\" as o\nx: u32\nfn main() {\n  cant o::bump(&mut x)\n}\n";
    let (_, old_imp_uri) = dir.write("old_imp.rc", old_imp_src);
    let keep_src = "edition \"2027\"\nimport \"keep_lib.rc\" as k\nx: u32\nfn main() {\n  cant k::bump(&mut x)\n}\n";
    let (_, keep_uri) = dir.write("keep.rc", keep_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&wait_uri, 1, wait_src);
    client.open_version(&old_imp_uri, 1, old_imp_src);
    client.open_version(&keep_uri, 1, keep_src);
    client.open_version(&keep_lib_uri, 7, bad_open);
    let (init_notices, init_wait) =
        client.drain_until_response("textDocument/diagnostic", doc(&wait_uri));
    assert_eq!(init_notices.len(), 5);
    assert!(
        published_codes(field(field(&init_wait, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-025")
    );

    did_rename(
        &mut client,
        rename_params(vec![
            move_item(&old_uri, &new_uri),
            object([("oldUri", string("bad-uri")), ("newUri", string(&new_uri))]),
        ]),
    );
    let (bad_notices, _) = client.drain_until_response("textDocument/diagnostic", doc(&wait_uri));
    assert!(bad_notices.is_empty(), "malformed batch must be atomic");

    fs::rename(&old_path, &new_path).unwrap();
    fs::rename(&disk_path, &keep_lib_path).unwrap();
    did_rename(
        &mut client,
        rename_params(vec![
            move_item(&old_uri, &new_uri),
            move_item(&old_uri, &new_uri),
            move_item(&disk_uri, &keep_lib_uri),
        ]),
    );
    let (notices, wait_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&wait_uri));
    let mut expected_uris = vec![
        keep_lib_uri.as_str(),
        keep_uri.as_str(),
        old_imp_uri.as_str(),
        wait_uri.as_str(),
    ];
    expected_uris.sort();
    let seen_uris: Vec<&str> = notices
        .iter()
        .map(|n| field(field(n, "params"), "uri").str().unwrap())
        .collect();
    assert_eq!(seen_uris, expected_uris);
    assert!(
        field(field(&wait_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty(),
        "wait.rc must now resolve new.rc from disk: {wait_diag:?}"
    );
    let (_, old_imp_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&old_imp_uri));
    assert!(
        published_codes(
            field(field(&old_imp_diag, "result"), "items")
                .array()
                .unwrap()
        )
        .iter()
        .any(|c| c == "R-WF-025")
    );
    let (_, keep_diag) = client.drain_until_response("textDocument/diagnostic", doc(&keep_uri));
    assert!(
        published_codes(field(field(&keep_diag, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-006"),
        "keep.rc must still read open buffer keep_lib.rc (missing bump), not disk: {keep_diag:?}"
    );
    client.close();
}

#[test]
fn did_rename_refreshes_directory_and_manifest_moves_once() {
    let dir = TempDir::new("rename", "did-dir-manifest");
    let dep_src = "edition \"2027\"\nfn bump(x: &mut u32) {\n  x += 3\n}\n";
    let _ = dir.write("pkg/a.rc", dep_src);
    let (_, toml_uri) = dir.write(
        "proj/recant.toml",
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n\n[dependencies]\npkg = \"../pkg\"\n",
    );
    let main_src = "edition \"2027\"\nimport \"pkg/a.rc\" as p\nx: u32\nfn main() {\n  cant p::bump(&mut x)\n}\n";
    let (_, main_uri) = dir.write("proj/main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);
    let (_, init_diag) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        field(field(&init_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    fs::rename(dir.path().join("pkg"), dir.path().join("pkg_moved")).unwrap();
    did_rename(
        &mut client,
        rename_params(vec![move_item(&dir.uri("pkg"), &dir.uri("pkg_moved"))]),
    );
    let (dir_notices, dir_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(dir_notices.len(), 1);
    assert!(
        !field(field(&dir_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    fs::rename(dir.path().join("pkg_moved"), dir.path().join("pkg")).unwrap();
    fs::rename(
        dir.path().join("proj/recant.toml"),
        dir.path().join("proj/recant.toml.bak"),
    )
    .unwrap();
    did_rename(
        &mut client,
        rename_params(vec![move_item(&toml_uri, &dir.uri("proj/recant.toml.bak"))]),
    );
    let (toml_notices, toml_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(toml_notices.len(), 1);
    assert!(
        !field(field(&toml_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );
    client.close();
}

#[test]
fn will_rename_keeps_std_import_when_moving_importer_directory() {
    let dir = TempDir::new("rename", "std-move-dir");
    let std_math_src = "edition \"2027\"\nfn inc(x: &mut u32) {\n  x += 1\n}\n";
    let _ = dir.write("spec/lang/examples/scoped/math.rc", std_math_src);
    let main_src = "edition \"2027\"\nimport \"std/math.rc\" as math\nx: u32\nfn main() {\n  cant math::inc(&mut x)\n}\n";
    let (_, main_uri) = dir.write("pkg/main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);

    for dest in ["pkg2", "deep/x/pkg"] {
        let (_, resp) = client.drain_until_response(
            "workspace/willRenameFiles",
            rename_params(vec![move_item(&dir.uri("pkg"), &dir.uri(dest))]),
        );
        assert_eq!(
            field(&resp, "result"),
            &Json::Null,
            "moving pkg -> {dest} must keep std/math.rc unchanged"
        );
    }
    client.close();
}

#[cfg(unix)]
#[test]
fn rename_directory_symlink_rewrites_import_and_refreshes_diagnostics() {
    let dir = TempDir::new("rename", "dir-symlink");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let _ = dir.write("real/mod.rc", lib_src);
    let alias = dir.path().join("alias");
    let alias2 = dir.path().join("alias2");
    std::os::unix::fs::symlink(dir.path().join("real"), &alias).unwrap();
    let alias_uri = file_uri(&alias);
    let alias2_uri = file_uri(&alias2);

    let main_src = "edition \"2027\"\nimport \"alias/mod.rc\" as md\nx: u32\nfn main() {\n  cant md::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);
    let (_, init_diag) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        field(field(&init_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let (_, noop_resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&alias_uri, &alias_uri)]),
    );
    assert_eq!(field(&noop_resp, "result"), &Json::Null);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&alias_uri, &alias2_uri)]),
    );
    assert_eq!(
        crate::rename_files_will::edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"alias2/mod.rc\""]
    );

    fs::rename(&alias, &alias2).unwrap();
    did_rename(
        &mut client,
        rename_params(vec![move_item(&alias_uri, &alias2_uri)]),
    );
    let (notices, diag) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(notices.len(), 1);
    assert!(
        published_codes(field(field(&diag, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-025"),
        "renaming alias -> alias2 must refresh main.rc with R-WF-025: {diag:?}"
    );
    client.close();
}

#[test]
fn renaming_existing_file_to_root_is_not_treated_as_directory_move() {
    let dir = TempDir::new("rename", "file-to-root");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, a_uri) = dir.write("a.rc", lib_src);
    let main_src = "edition \"2027\"\nimport \"a.rc/child.rc\" as c\nx: u32\nfn main() {\n  cant c::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);
    let _ = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&a_uri, "file:///")]),
    );
    assert_eq!(field(&resp, "result"), &Json::Null);

    did_rename(
        &mut client,
        rename_params(vec![move_item(&a_uri, "file:///")]),
    );
    let (notices, _) = client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(notices.is_empty());
    client.close();
}
