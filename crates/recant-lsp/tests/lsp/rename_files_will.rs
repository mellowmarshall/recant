#![doc = "Live stdio tests for LSP 3.17 `workspace/willRenameFiles`."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, TempDir, field};

pub(crate) fn move_item(old_uri: &str, new_uri: &str) -> Json {
    object([("oldUri", string(old_uri)), ("newUri", string(new_uri))])
}

pub(crate) fn rename_params(items: Vec<Json>) -> Json {
    object([("files", Json::Array(items))])
}

pub(crate) fn edit_new_texts(result: &Json, uri: &str) -> Vec<String> {
    let changes = field(result, "changes");
    field(changes, uri)
        .array()
        .unwrap()
        .iter()
        .map(|edit| field(edit, "newText").str().unwrap().to_owned())
        .collect()
}

pub(crate) fn did_rename(client: &mut Client, params: Json) {
    client.notify("workspace/didRenameFiles", params);
}

#[test]
fn initialize_advertises_rc_file_operations_capabilities() {
    let mut client = Client::start();
    let (_, resp) = client.drain_until_response("initialize", object([]));
    let caps = field(field(&resp, "result"), "capabilities");
    let ops = field(field(caps, "workspace"), "fileOperations");
    for key in ["willRename", "didRename"] {
        let filters = field(field(ops, key), "filters").array().unwrap();
        assert_eq!(filters.len(), 3);
        let got: Vec<(Option<&str>, Option<&str>)> = filters
            .iter()
            .map(|f| {
                let pattern = field(f, "pattern");
                (
                    pattern.get("glob").and_then(Json::str),
                    pattern.get("matches").and_then(Json::str),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (Some("**/*.rc"), Some("file")),
                (Some("**/recant.toml"), Some("file")),
                (Some("**"), Some("folder")),
            ]
        );
    }
    client.close();
}

#[test]
fn will_rename_rejects_malformed_params_and_ignores_non_file_uris() {
    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    let bad_cases = vec![
        Json::Null,
        Json::Array(vec![]),
        object([]),
        object([("files", Json::Null)]),
        object([("files", Json::Array(vec![string("bad")]))]),
        object([(
            "files",
            Json::Array(vec![object([("oldUri", string("file:///a.rc"))])]),
        )]),
        object([(
            "files",
            Json::Array(vec![object([("newUri", string("file:///b.rc"))])]),
        )]),
        object([(
            "files",
            Json::Array(vec![move_item("not-a-uri", "file:///b.rc")]),
        )]),
        object([(
            "files",
            Json::Array(vec![move_item("file:///a%ZZ.rc", "file:///b.rc")]),
        )]),
        object([(
            "files",
            Json::Array(vec![move_item("file://remote/a.rc", "file:///b.rc")]),
        )]),
        object([(
            "files",
            Json::Array(vec![move_item("file:///a.rc", "file:///b.rc?x=1")]),
        )]),
    ];
    for params in bad_cases {
        let (_, resp) = client.drain_until_response("workspace/willRenameFiles", params.clone());
        assert_eq!(
            field(field(&resp, "error"), "code").integer::<i32>(),
            Some(-32602),
            "expected -32602 for {params:?}: {resp:?}"
        );
    }
    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item("untitled:a.rc", "untitled:b.rc")]),
    );
    assert_eq!(field(&resp, "result"), &Json::Null);
    client.close();
}

#[test]
fn will_rename_rewrites_importers_moved_files_and_suppresses_comove_noops() {
    let dir = TempDir::new("rename", "basic");
    let lib_src = "edition \"2027\"\nfn bump(x: &mut u32) {\n  x += 1\n}\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    let (_, lib_uri) = dir.write("lib.rc", lib_src);
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&lib_uri, 1, lib_src);
    client.open_version(&main_uri, 1, main_src);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&lib_uri, &dir.uri("sub/helper.rc"))]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"sub/helper.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&main_uri, &dir.uri("deep/entry.rc"))]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"../lib.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![
            move_item(&main_uri, &dir.uri("pkg/main.rc")),
            move_item(&lib_uri, &dir.uri("pkg/lib.rc")),
        ]),
    );
    assert_eq!(field(&resp, "result"), &Json::Null);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(
            &dir.uri("unrelated.rc"),
            &dir.uri("other.rc"),
        )]),
    );
    assert_eq!(field(&resp, "result"), &Json::Null);
    client.close();
}

#[test]
fn will_rename_handles_recant_toml_deps_shadowing_std_and_collision_guards() {
    let dir = TempDir::new("rename", "deps-std");
    let std_dir = dir.path().join("custom_std");
    let std_math_src = "edition \"2027\"\nfn inc(x: &mut u32) {\n  x += 1\n}\n";
    let (_, std_math_uri) = dir.write("custom_std/math.rc", std_math_src);
    let dep_src = "edition \"2027\"\nfn add2(x: &mut u32) {\n  x += 2\n}\n";
    let _ = dir.write(
        "proj/recant.toml",
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n\n[dependencies]\nutil = \"deps/util\"\n",
    );
    let (_, dep_uri) = dir.write("proj/deps/util/src/a.rc", dep_src);
    let (_, _shadow_uri) = dir.write("proj/deps/util/taken.rc", dep_src);
    let (_, local_uri) = dir.write("proj/helper.rc", dep_src);
    let main_src = "edition \"2027\"\nimport \"std/math.rc\" as math\nimport \"util/a.rc\" as u\nimport \"helper.rc\" as h\nx: u32\nfn main() {\n  cant math::inc(&mut x);\n  cant u::add2(&mut x);\n  cant h::add2(&mut x)\n}\n";
    let (_, main_uri) = dir.write("proj/main.rc", main_src);

    let mut client = Client::start_with_env(&[("RECANT_STDLIB", &std_dir)]);
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(
            &std_math_uri,
            &dir.uri("custom_std/num/math.rc"),
        )]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"std/num/math.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&std_math_uri, &dir.uri("proj/math.rc"))]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"math.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(
            &dep_uri,
            &dir.uri("proj/deps/util/src/b.rc"),
        )]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"util/b.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(
            &dep_uri,
            &dir.uri("proj/deps/util/src/taken.rc"),
        )]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"util/src/taken.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&local_uri, &dir.uri("proj/std/helper.rc"))]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"./std/helper.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&local_uri, &dir.uri("proj/util/helper.rc"))]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"./util/helper.rc\""]
    );
    client.close();
}

#[test]
fn will_rename_handles_directory_rename_with_nested_override() {
    let dir = TempDir::new("rename", "dir-override");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, _a_uri) = dir.write("old/a.rc", lib_src);
    let (_, b_uri) = dir.write("old/b.rc", lib_src);
    let main_src = "edition \"2027\"\nimport \"old/a.rc\" as a\nimport \"old/b.rc\" as b\nx: u32\nfn main() {\n  cant a::one(&mut x);\n  cant b::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![
            move_item(&dir.uri("old"), &dir.uri("new")),
            move_item(&b_uri, &dir.uri("special/b.rc")),
        ]),
    );
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"new/a.rc\"", "\"special/b.rc\""]
    );
    client.close();
}

#[cfg(unix)]
#[test]
fn will_rename_preserves_distinct_symlink_leaves_and_resolves_symlink_parents() {
    let dir = TempDir::new("rename", "symlink");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (real_path, real_uri) = dir.write("real/mod.rc", lib_src);
    let sym_dir = dir.path().join("alias_dir");
    std::os::unix::fs::symlink(dir.path().join("real"), &sym_dir).unwrap();
    let sym_leaf = dir.path().join("link.rc");
    std::os::unix::fs::symlink(&real_path, &sym_leaf).unwrap();
    let link_uri = crate::protocol::file_uri(&sym_leaf);

    let via_leaf_src = "edition \"2027\"\nimport \"link.rc\" as l\nx: u32\nfn main() {\n  cant l::one(&mut x)\n}\n";
    let via_parent_src = "edition \"2027\"\nimport \"alias_dir/mod.rc\" as md\nx: u32\nfn main() {\n  cant md::one(&mut x)\n}\n";
    let (_, via_leaf_uri) = dir.write("via_leaf.rc", via_leaf_src);
    let (_, via_parent_uri) = dir.write("via_parent.rc", via_parent_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&via_leaf_uri, 1, via_leaf_src);
    client.open_version(&via_parent_uri, 1, via_parent_src);

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&real_uri, &dir.uri("real/renamed.rc"))]),
    );
    let changes = field(field(&resp, "result"), "changes");
    assert!(changes.get(&via_leaf_uri).is_none());
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &via_parent_uri),
        vec!["\"real/renamed.rc\""]
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&link_uri, &dir.uri("moved_link.rc"))]),
    );
    let changes = field(field(&resp, "result"), "changes");
    assert!(changes.get(&via_parent_uri).is_none());
    assert_eq!(
        edit_new_texts(field(&resp, "result"), &via_leaf_uri),
        vec!["\"moved_link.rc\""]
    );
    client.close();
}

#[cfg(unix)]
#[test]
fn will_rename_skips_invalid_string_literal_characters() {
    let dir = TempDir::new("rename", "bad-chars");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, lib_uri) = dir.write("lib.rc", lib_src);
    let main_src =
        "edition \"2027\"\nimport \"lib.rc\" as l\nx: u32\nfn main() {\n  cant l::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open_version(&main_uri, 1, main_src);
    for bad_name in ["a\"b.rc", "a\\b.rc", "a\nb.rc"] {
        let (_, resp) = client.drain_until_response(
            "workspace/willRenameFiles",
            rename_params(vec![move_item(&lib_uri, &dir.uri(bad_name))]),
        );
        assert_eq!(field(&resp, "result"), &Json::Null, "name={bad_name:?}");
    }
    client.close();
}
