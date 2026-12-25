use crate::json::{self, Json, number, object, string};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub(crate) struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    id: usize,
    pub(crate) diagnostics: BTreeMap<String, Json>,
}

impl Client {
    pub(crate) fn start() -> Self {
        Self::start_with_env(&[])
    }

    pub(crate) fn start_with_env(vars: &[(&str, &Path)]) -> Self {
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
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
            diagnostics: BTreeMap::new(),
        }
    }

    pub(crate) fn send_raw(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        input.flush().unwrap();
    }

    pub(crate) fn send_framed(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        let len = text.len();
        let ctype = "Content-Type: application/vscode-jsonrpc; charset=utf-8";
        write!(input, "cOnTeNt-LeNgTh: {len}\r\n{ctype}\r\n\r\n{text}").unwrap();
        input.flush().unwrap();
    }

    pub(crate) fn send(&mut self, value: Json) {
        self.send_raw(&value.encode());
    }

    pub(crate) fn notify(&mut self, method: &str, params: Json) {
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string(method)),
            ("params", params),
        ]));
    }

    fn read_msg_opt(&mut self) -> Option<Json> {
        let mut header = String::new();
        if self.output.read_line(&mut header).unwrap() == 0 {
            return None;
        }
        let length: usize = header
            .trim()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        header.clear();
        self.output.read_line(&mut header).unwrap();
        assert_eq!(header, "\r\n");
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).unwrap();
        Some(json::parse(&body).unwrap())
    }

    pub(crate) fn read_msg(&mut self) -> Json {
        self.read_msg_opt().unwrap()
    }

    pub(crate) fn drain_until_response(&mut self, method: &str, params: Json) -> (Vec<Json>, Json) {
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

    pub(crate) fn request(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("id", number(self.id)),
            ("method", string(method)),
            ("params", params),
        ]));
        loop {
            let value = self.read_msg();
            if value.get("id").and_then(Json::integer) == Some(self.id) {
                return value;
            }
            assert_eq!(
                field(&value, "method").str(),
                Some("textDocument/publishDiagnostics")
            );
            let params = field(&value, "params");
            self.diagnostics.insert(
                field(params, "uri").str().unwrap().into(),
                field(params, "diagnostics").clone(),
            );
        }
    }

    pub(crate) fn result(&mut self, method: &str, params: Json) -> Json {
        field(&self.request(method, params), "result").clone()
    }

    pub(crate) fn initialize(&mut self) -> Json {
        self.result("initialize", object([]))
    }

    pub(crate) fn open_version(&mut self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didOpen",
            object([(
                "textDocument",
                object([
                    ("uri", string(uri)),
                    ("version", number(version)),
                    ("languageId", string("recant")),
                    ("text", string(text)),
                ]),
            )]),
        );
    }

    pub(crate) fn open(&mut self, uri: &str, text: &str) {
        self.open_version(uri, 1, text);
    }

    pub(crate) fn did_change(&mut self, uri: &str, version: i32, text: &str) {
        self.notify(
            "textDocument/didChange",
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
        );
    }

    pub(crate) fn did_close(&mut self, uri: &str) {
        self.notify("textDocument/didClose", doc(uri));
    }

    pub(crate) fn published(&mut self, uri: &str, version: Option<i32>) -> Vec<Json> {
        let notice = self.read_msg();
        assert_eq!(
            field(&notice, "method").str(),
            Some("textDocument/publishDiagnostics")
        );
        let params = field(&notice, "params");
        assert_eq!(field(params, "uri").str(), Some(uri));
        assert_eq!(params.get("version").and_then(Json::integer), version);
        field(params, "diagnostics").array().unwrap().to_vec()
    }

    pub(crate) fn close(&mut self) {
        self.result("shutdown", Json::Null);
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("exit")),
        ]));
        assert!(self.child.wait().unwrap().success());
    }

    pub(crate) fn wait_exit(&mut self, code: i32) {
        self.input.take();
        assert!(self.read_msg_opt().is_none());
        assert_eq!(self.child.wait().unwrap().code(), Some(code));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(crate) fn spawn_cli(args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str, tag: &str) -> Self {
        let name = format!("recant-lsp-{prefix}-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn write(&self, rel: &str, text: &str) -> (PathBuf, String) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let uri = file_uri(&path);
        (path, uri)
    }

    pub(crate) fn uri(&self, rel: &str) -> String {
        file_uri(&self.0.join(rel))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn file_uri(path: &Path) -> String {
    #[cfg(windows)]
    let owned = path.to_str().unwrap().replace('\\', "/");
    #[cfg(windows)]
    let portable = owned.strip_prefix("//?/").unwrap_or(&owned);
    #[cfg(not(windows))]
    let portable = path.to_str().unwrap();
    let mut uri = String::from("file://");
    if !portable.starts_with('/') {
        uri.push('/');
    }
    for byte in portable.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

pub(crate) fn example_source(example: &str) -> (PathBuf, String, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(example)
        .canonicalize()
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    let uri = file_uri(&path);
    (path, uri, text)
}

pub(crate) fn field<'a>(value: &'a Json, name: &str) -> &'a Json {
    value
        .get(name)
        .unwrap_or_else(|| panic!("Missing {name}: {value:?}"))
}

pub(crate) fn doc(uri: &str) -> Json {
    object([("textDocument", object([("uri", string(uri))]))])
}

pub(crate) fn position(text: &str, offset: usize) -> Json {
    let prefix = &text[..offset];
    object([
        (
            "line",
            number(prefix.bytes().filter(|b| *b == b'\n').count()),
        ),
        (
            "character",
            number(prefix.rsplit('\n').next().unwrap().encode_utf16().count()),
        ),
    ])
}

pub(crate) fn at(uri: &str, text: &str, offset: usize) -> Json {
    let mut params = doc(uri);
    put(&mut params, "position", position(text, offset));
    params
}

pub(crate) fn put(value: &mut Json, name: &str, item: Json) {
    let Json::Object(fields) = value else {
        panic!()
    };
    fields.insert(name.into(), item);
}

pub(crate) fn rename(uri: &str, text: &str, offset: usize, name: &str) -> Json {
    let mut params = at(uri, text, offset);
    put(&mut params, "newName", string(name));
    params
}

pub(crate) fn byte(text: &str, position: &Json) -> usize {
    let line: usize = field(position, "line").integer().unwrap();
    let character: usize = field(position, "character").integer().unwrap();
    let start = if line == 0 {
        0
    } else {
        text.match_indices('\n').nth(line - 1).unwrap().0 + 1
    };
    let mut units = 0;
    for (offset, ch) in text[start..].char_indices() {
        if units == character {
            return start + offset;
        }
        assert!(!matches!(ch, '\r' | '\n'));
        units += ch.len_utf16();
    }
    assert_eq!(units, character);
    text.len()
}

pub(crate) fn apply(text: &str, edits: &Json) -> String {
    let mut output = text.to_owned();
    let mut previous = 0;
    let mut ranges = Vec::new();
    for edit in edits.array().unwrap() {
        let range = field(edit, "range");
        let start = byte(text, field(range, "start"));
        let end = byte(text, field(range, "end"));
        assert!(start >= previous && end >= start);
        previous = end;
        ranges.push((start, end, field(edit, "newText").str().unwrap()));
    }
    for (start, end, replacement) in ranges.into_iter().rev() {
        output.replace_range(start..end, replacement);
    }
    output
}

pub(crate) fn invalid(response: &Json) {
    assert_eq!(
        field(field(response, "error"), "code").integer::<i32>(),
        Some(-32602)
    );
}
