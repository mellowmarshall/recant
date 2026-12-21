#![doc = "Live stdio integration tests for LSP 3.17 `workspace/willRenameFiles` and `workspace/didRenameFiles` (#1847)."]

#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use support::field;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-lsp-rename-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, text: &str) -> (PathBuf, String) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let uri = file_uri(&path);
        (path, uri)
    }

    fn uri(&self, rel: &str) -> String {
        file_uri(&self.0.join(rel))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn file_uri(path: &Path) -> String {
    let bytes = path.as_os_str().as_encoded_bytes();
    let mut uri = String::from("file://");
    if !bytes.starts_with(b"/") {
        uri.push('/');
    }
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

fn move_item(old_uri: &str, new_uri: &str) -> Json {
    object([("oldUri", string(old_uri)), ("newUri", string(new_uri))])
}

fn rename_params(items: Vec<Json>) -> Json {
    object([("files", Json::Array(items))])
}

fn diag_codes(diags: &[Json]) -> Vec<String> {
    diags
        .iter()
        .filter_map(|d| d.get("code").and_then(Json::str).map(str::to_owned))
        .collect()
}

fn edit_new_texts(result: &Json, uri: &str) -> Vec<String> {
    let changes = field(result, "changes");
    field(changes, uri)
        .array()
        .unwrap()
        .iter()
        .map(|edit| field(edit, "newText").str().unwrap().to_owned())
        .collect()
}

struct RawClient {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: usize,
}

impl RawClient {
    fn start() -> Self {
        Self::start_with_env(&[])
    }

    fn start_with_env(vars: &[(&str, &Path)]) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant-lsp"));
        for (key, value) in vars {
            cmd.env(key, value);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
        }
    }

    fn init(&mut self) -> Json {
        let (_, resp) = self.drain_until_response("initialize", object([]));
        resp
    }

    fn open(&mut self, uri: &str, version: i32, text: &str) {
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("textDocument/didOpen")),
            (
                "params",
                object([(
                    "textDocument",
                    object([
                        ("uri", string(uri)),
                        ("version", number(version)),
                        ("languageId", string("recant")),
                        ("text", string(text)),
                    ]),
                )]),
            ),
        ]));
    }

    fn did_rename(&mut self, params: Json) {
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("workspace/didRenameFiles")),
            ("params", params),
        ]));
    }

    fn send(&mut self, value: Json) {
        let body = value.encode();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn read_msg(&mut self) -> Json {
        let mut header = String::new();
        self.output.read_line(&mut header).unwrap();
        let len: usize = header
            .trim()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        header.clear();
        self.output.read_line(&mut header).unwrap();
        assert_eq!(header, "\r\n");
        let mut body = vec![0; len];
        self.output.read_exact(&mut body).unwrap();
        json::parse(&body).unwrap()
    }

    fn drain_until_response(&mut self, method: &str, params: Json) -> (Vec<Json>, Json) {
        self.id += 1;
        let expected = self.id;
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("id", number(expected)),
            ("method", string(method)),
            ("params", params),
        ]));
        let mut notices = Vec::new();
        loop {
            let msg = self.read_msg();
            if msg.get("id").and_then(Json::integer) == Some(expected) {
                return (notices, msg);
            }
            notices.push(msg);
        }
    }

    fn close(&mut self) {
        let _ = self.drain_until_response("shutdown", Json::Null);
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("exit")),
        ]));
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn initialize_advertises_rc_file_operations_capabilities() {
    let mut client = RawClient::start();
    let resp = client.init();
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
    let mut client = RawClient::start();
    let _ = client.init();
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
    let dir = TempDir::new("basic");
    let lib_src = "edition \"2027\"\nfn bump(x: &mut u32) {\n  x += 1\n}\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    let (_, lib_uri) = dir.write("lib.rc", lib_src);
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&lib_uri, 1, lib_src);
    client.open(&main_uri, 1, main_src);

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
    let dir = TempDir::new("deps-std");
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

    let mut client = RawClient::start_with_env(&[("RECANT_STDLIB", &std_dir)]);
    let _ = client.init();
    client.open(&main_uri, 1, main_src);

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
    let dir = TempDir::new("dir-override");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, _a_uri) = dir.write("old/a.rc", lib_src);
    let (_, b_uri) = dir.write("old/b.rc", lib_src);
    let main_src = "edition \"2027\"\nimport \"old/a.rc\" as a\nimport \"old/b.rc\" as b\nx: u32\nfn main() {\n  cant a::one(&mut x);\n  cant b::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);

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
    let dir = TempDir::new("symlink");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (real_path, real_uri) = dir.write("real/mod.rc", lib_src);
    let sym_dir = dir.path().join("alias_dir");
    std::os::unix::fs::symlink(dir.path().join("real"), &sym_dir).unwrap();
    let sym_leaf = dir.path().join("link.rc");
    std::os::unix::fs::symlink(&real_path, &sym_leaf).unwrap();
    let link_uri = file_uri(&sym_leaf);

    let via_leaf_src = "edition \"2027\"\nimport \"link.rc\" as l\nx: u32\nfn main() {\n  cant l::one(&mut x)\n}\n";
    let via_parent_src = "edition \"2027\"\nimport \"alias_dir/mod.rc\" as md\nx: u32\nfn main() {\n  cant md::one(&mut x)\n}\n";
    let (_, via_leaf_uri) = dir.write("via_leaf.rc", via_leaf_src);
    let (_, via_parent_uri) = dir.write("via_parent.rc", via_parent_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&via_leaf_uri, 1, via_leaf_src);
    client.open(&via_parent_uri, 1, via_parent_src);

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
    let dir = TempDir::new("bad-chars");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, lib_uri) = dir.write("lib.rc", lib_src);
    let main_src =
        "edition \"2027\"\nimport \"lib.rc\" as l\nx: u32\nfn main() {\n  cant l::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);
    for bad_name in ["a\"b.rc", "a\\b.rc", "a\nb.rc"] {
        let (_, resp) = client.drain_until_response(
            "workspace/willRenameFiles",
            rename_params(vec![move_item(&lib_uri, &dir.uri(bad_name))]),
        );
        assert_eq!(field(&resp, "result"), &Json::Null, "name={bad_name:?}");
    }
    client.close();
}

#[test]
fn did_rename_validates_atomically_refreshes_once_and_preserves_open_buffers() {
    let dir = TempDir::new("did-rename");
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

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&wait_uri, 1, wait_src);
    client.open(&old_imp_uri, 1, old_imp_src);
    client.open(&keep_uri, 1, keep_src);
    client.open(&keep_lib_uri, 7, bad_open);
    let (init_notices, init_wait) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&wait_uri))]))]),
    );
    assert_eq!(init_notices.len(), 5);
    assert!(
        diag_codes(field(field(&init_wait, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-025")
    );

    client.did_rename(rename_params(vec![
        move_item(&old_uri, &new_uri),
        object([("oldUri", string("bad-uri")), ("newUri", string(&new_uri))]),
    ]));
    let (bad_notices, _) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&wait_uri))]))]),
    );
    assert!(bad_notices.is_empty(), "malformed batch must be atomic");

    fs::rename(&old_path, &new_path).unwrap();
    fs::rename(&disk_path, &keep_lib_path).unwrap();
    client.did_rename(rename_params(vec![
        move_item(&old_uri, &new_uri),
        move_item(&old_uri, &new_uri),
        move_item(&disk_uri, &keep_lib_uri),
    ]));
    let (notices, wait_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&wait_uri))]))]),
    );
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
    let (_, old_imp_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&old_imp_uri))]))]),
    );
    assert!(
        diag_codes(
            field(field(&old_imp_diag, "result"), "items")
                .array()
                .unwrap()
        )
        .iter()
        .any(|c| c == "R-WF-025")
    );
    let (_, keep_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&keep_uri))]))]),
    );
    assert!(
        diag_codes(field(field(&keep_diag, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-006"),
        "keep.rc must still read open buffer keep_lib.rc (missing bump), not disk: {keep_diag:?}"
    );
    client.close();
}

#[test]
fn did_rename_refreshes_directory_and_manifest_moves_once() {
    let dir = TempDir::new("did-dir-manifest");
    let dep_src = "edition \"2027\"\nfn bump(x: &mut u32) {\n  x += 3\n}\n";
    let _ = dir.write("pkg/a.rc", dep_src);
    let (_, toml_uri) = dir.write(
        "proj/recant.toml",
        "[package]\nname = \"proj\"\nversion = \"0.1.0\"\n\n[dependencies]\npkg = \"../pkg\"\n",
    );
    let main_src = "edition \"2027\"\nimport \"pkg/a.rc\" as p\nx: u32\nfn main() {\n  cant p::bump(&mut x)\n}\n";
    let (_, main_uri) = dir.write("proj/main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);
    let (_, init_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
    assert!(
        field(field(&init_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    fs::rename(dir.path().join("pkg"), dir.path().join("pkg_moved")).unwrap();
    client.did_rename(rename_params(vec![move_item(
        &dir.uri("pkg"),
        &dir.uri("pkg_moved"),
    )]));
    let (dir_notices, dir_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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
    client.did_rename(rename_params(vec![move_item(
        &toml_uri,
        &dir.uri("proj/recant.toml.bak"),
    )]));
    let (toml_notices, toml_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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
    let dir = TempDir::new("std-move-dir");
    let std_math_src = "edition \"2027\"\nfn inc(x: &mut u32) {\n  x += 1\n}\n";
    let _ = dir.write("spec/lang/examples/scoped/math.rc", std_math_src);
    let main_src = "edition \"2027\"\nimport \"std/math.rc\" as math\nx: u32\nfn main() {\n  cant math::inc(&mut x)\n}\n";
    let (_, main_uri) = dir.write("pkg/main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);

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
    let dir = TempDir::new("dir-symlink");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let _ = dir.write("real/mod.rc", lib_src);
    let alias = dir.path().join("alias");
    let alias2 = dir.path().join("alias2");
    std::os::unix::fs::symlink(dir.path().join("real"), &alias).unwrap();
    let alias_uri = file_uri(&alias);
    let alias2_uri = file_uri(&alias2);

    let main_src = "edition \"2027\"\nimport \"alias/mod.rc\" as md\nx: u32\nfn main() {\n  cant md::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);
    let (_, init_diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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
        edit_new_texts(field(&resp, "result"), &main_uri),
        vec!["\"alias2/mod.rc\""]
    );

    fs::rename(&alias, &alias2).unwrap();
    client.did_rename(rename_params(vec![move_item(&alias_uri, &alias2_uri)]));
    let (notices, diag) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
    assert_eq!(notices.len(), 1);
    assert!(
        diag_codes(field(field(&diag, "result"), "items").array().unwrap())
            .iter()
            .any(|c| c == "R-WF-025"),
        "renaming alias -> alias2 must refresh main.rc with R-WF-025: {diag:?}"
    );
    client.close();
}

#[test]
fn renaming_existing_file_to_root_is_not_treated_as_directory_move() {
    let dir = TempDir::new("file-to-root");
    let lib_src = "edition \"2027\"\nfn one(x: &mut u32) {\n  x += 1\n}\n";
    let (_, a_uri) = dir.write("a.rc", lib_src);
    let main_src = "edition \"2027\"\nimport \"a.rc/child.rc\" as c\nx: u32\nfn main() {\n  cant c::one(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = RawClient::start();
    let _ = client.init();
    client.open(&main_uri, 1, main_src);
    let _ = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );

    let (_, resp) = client.drain_until_response(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&a_uri, "file:///")]),
    );
    assert_eq!(field(&resp, "result"), &Json::Null);

    client.did_rename(rename_params(vec![move_item(&a_uri, "file:///")]));
    let (notices, _) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
    assert!(notices.is_empty());
    client.close();
}
