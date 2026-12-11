#![doc = "Live stdio tests for LSP 3.17 `workspace/didChangeWatchedFiles` (#1845)."]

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
use support::{Client, field};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-lsp-watched-{tag}-{}", std::process::id()));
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
    format!("file://{}", path.to_str().unwrap())
}

fn watched_event(uri: &str, kind: i64) -> Json {
    object([("uri", string(uri)), ("type", number(kind))])
}

fn send_watched(client: &mut Client, events: Vec<Json>) {
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("workspace/didChangeWatchedFiles")),
        ("params", object([("changes", Json::Array(events))])),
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

fn pull_diag(client: &mut Client, uri: &str) -> Vec<Json> {
    let report = client.result(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(uri))]))]),
    );
    field(&report, "items").array().unwrap().to_vec()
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

struct RawClient {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: usize,
}

impl RawClient {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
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

impl Drop for RawClient {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[test]
fn direct_and_transitive_import_create_modify_and_delete_refresh_open_document() {
    let dir = TempDir::new("imports");
    let main_src =
        "edition \"2027\"\nimport \"a.rc\" as a\nx: u32\nfn main() {\n  x += a::val()\n}\n";
    let a_src = "edition \"2027\"\nimport \"b.rc\" as b\nconst fn val() -> u32 { b::leaf() }\n";
    let b_ok = "edition \"2027\"\nconst fn leaf() -> u32 { 4 }\n";
    let b_bad = "edition \"2027\"\nconst fn other() -> u32 { 4 }\n";

    let (_, main_uri) = dir.write("main.rc", main_src);
    let a_uri = dir.uri("a.rc");

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    assert!(
        !pull_diag(&mut client, &main_uri).is_empty(),
        "missing a.rc should produce a diagnostic"
    );

    let (_, b_uri) = dir.write("b.rc", b_ok);
    let (a_path, _) = dir.write("a.rc", a_src);
    send_watched(&mut client, vec![watched_event(&a_uri, 1)]);
    assert!(
        pull_diag(&mut client, &main_uri).is_empty(),
        "creating a.rc and notifying watched files should clear diagnostics"
    );
    assert!(hover_text(&mut client, &main_uri, 4, 10).contains("const fn val"));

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
    assert!(
        !pull_diag(&mut client, &main_uri).is_empty(),
        "deleting a.rc should immediately restore missing-import diagnostic"
    );
    client.close();
}

#[test]
fn recant_toml_create_modify_and_delete_refreshes_project_documents() {
    let dir = TempDir::new("manifest");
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
    let dir = TempDir::new("dedup");
    let lib_ok = "edition \"2027\"\nconst fn a() -> u32 { 1 }\n";
    let lib_bad = "edition \"2027\"\nconst fn wrong() -> u32 { 1 }\n";
    let extra_ok = "edition \"2027\"\nconst fn b() -> u32 { 2 }\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nimport \"extra.rc\" as ex\nx: u32\nfn main() {\n  x += lib::a() + ex::b()\n}\n";
    let other_src = "edition \"2027\"\ny: u32\nfn main() {\n  y += 1\n}\n";

    let (_, lib_uri) = dir.write("lib.rc", lib_ok);
    let (_, extra_uri) = dir.write("extra.rc", extra_ok);
    let (_, main_uri) = dir.write("main.rc", main_src);
    let (_, other_uri) = dir.write("other.rc", other_src);

    let mut client = RawClient::start();
    let _ = client.drain_until_response("initialize", object([]));
    let open = |c: &mut RawClient, uri: &str, text: &str| {
        c.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("textDocument/didOpen")),
            (
                "params",
                object([(
                    "textDocument",
                    object([
                        ("uri", string(uri)),
                        ("version", number(1)),
                        ("languageId", string("recant")),
                        ("text", string(text)),
                    ]),
                )]),
            ),
        ]));
    };
    open(&mut client, &lib_uri, lib_ok);
    open(&mut client, &main_uri, main_src);
    open(&mut client, &other_uri, other_src);
    let (init_notices, _) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
    assert_eq!(init_notices.len(), 3);

    let _ = dir.write("lib.rc", lib_bad);
    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("workspace/didChangeWatchedFiles")),
        (
            "params",
            object([("changes", Json::Array(vec![watched_event(&lib_uri, 2)]))]),
        ),
    ]));
    let (notices_open, diag_open) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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

    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didClose")),
        (
            "params",
            object([("textDocument", object([("uri", string(&lib_uri))]))]),
        ),
    ]));
    let (_, diag_closed) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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
        client.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("workspace/didChangeWatchedFiles")),
            ("params", bad),
        ]));
    }
    let (bad_notices, diag_after_bad) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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

    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("workspace/didChangeWatchedFiles")),
        (
            "params",
            object([(
                "changes",
                Json::Array(vec![
                    watched_event(&lib_uri, 2),
                    watched_event(&extra_uri, 2),
                    watched_event(&lib_uri, 2),
                ]),
            )]),
        ),
    ]));
    let (batch_notices, diag_clean) = client.drain_until_response(
        "textDocument/diagnostic",
        object([("textDocument", object([("uri", string(&main_uri))]))]),
    );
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

#[cfg(unix)]
#[test]
fn symlinked_directory_create_and_delete_preserve_canonical_keys() {
    let dir = TempDir::new("symlink");
    let real = dir.path().join("real");
    let link = dir.path().join("link");
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let main_src =
        "edition \"2027\"\nimport \"sub/lib.rc\" as lib\nx: u32\nfn main() {\n  x += lib::n()\n}\n";
    fs::write(real.join("main.rc"), main_src).unwrap();
    let main_uri = file_uri(&link.join("main.rc"));
    let lib_link_uri = file_uri(&link.join("sub/lib.rc"));

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    assert!(!pull_diag(&mut client, &main_uri).is_empty());

    let (lib_real_path, _) = dir.write(
        "real/sub/lib.rc",
        "edition \"2027\"\nconst fn n() -> u32 { 7 }\n",
    );
    send_watched(&mut client, vec![watched_event(&lib_link_uri, 1)]);
    assert!(
        pull_diag(&mut client, &main_uri).is_empty(),
        "symlinked missing-then-created import must match canonical key"
    );

    fs::remove_file(&lib_real_path).unwrap();
    send_watched(&mut client, vec![watched_event(&lib_link_uri, 3)]);
    assert!(
        !pull_diag(&mut client, &main_uri).is_empty(),
        "symlinked deleted import must match canonical key"
    );
    did_close(&mut client, &main_uri);
    client.close();
}
