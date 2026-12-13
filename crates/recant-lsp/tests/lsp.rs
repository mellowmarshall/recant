#![doc = "Integration tests for the compiled Recant language server over stdio."]

#[path = "../src/json.rs"]
mod json;

use json::{Json, number, object, string};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(15);

struct Client {
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<String>,
    next_id: u32,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (send, messages) = channel();
        std::thread::spawn(recant_meter::carry(move || {
            loop {
                let mut line = String::new();
                if output.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let size: usize = line
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .strip_suffix("\r\n")
                    .unwrap()
                    .parse()
                    .unwrap();
                line.clear();
                output.read_line(&mut line).unwrap();
                assert_eq!(line, "\r\n");
                let mut body = vec![0; size];
                output.read_exact(&mut body).unwrap();
                if send.send(String::from_utf8(body).unwrap()).is_err() {
                    break;
                }
            }
        }));
        Self {
            child,
            input,
            messages,
            next_id: 0,
        }
    }

    fn send(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        write!(input, "cOnTeNt-LeNgTh: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{text}", text.len()).unwrap();
        input.flush().unwrap();
    }

    fn receive(&self) -> Json {
        let body = self.messages.recv_timeout(WAIT).unwrap();
        let message =
            json::parse(body.as_bytes()).unwrap_or_else(|| panic!("Invalid response: {body}"));
        assert_eq!(field(&message, "jsonrpc").str(), Some("2.0"));
        message
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let id = number(self.next_id);
        self.send(
            &object([
                ("jsonrpc", string("2.0")),
                ("id", id.clone()),
                ("method", string(method)),
                ("params", params),
            ])
            .encode(),
        );
        let response = self.receive();
        assert_eq!(field(&response, "id"), &id);
        response
    }

    fn result(&mut self, method: &str, params: Json) -> Json {
        field(&self.request(method, params), "result").clone()
    }

    fn notify(&mut self, method: &str, params: Json) {
        self.send(
            &object([
                ("jsonrpc", string("2.0")),
                ("method", string(method)),
                ("params", params),
            ])
            .encode(),
        );
    }

    fn initialize(&mut self) -> Json {
        let result = self.result(
            "initialize",
            object([("capabilities", object([])), ("processId", Json::Null)]),
        );
        self.notify("initialized", object([]));
        result
    }

    fn open(&mut self, uri: &str, text: &str) -> Vec<Json> {
        self.notify(
            "textDocument/didOpen",
            object([(
                "textDocument",
                object([
                    ("uri", string(uri)),
                    ("languageId", string("recant")),
                    ("version", number(1)),
                    ("text", string(text)),
                ]),
            )]),
        );
        self.published(uri, Some(1))
    }

    fn change(&mut self, uri: &str, text: &str, version: i32) -> Vec<Json> {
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
        self.published(uri, Some(version))
    }

    fn close(&mut self, uri: &str) {
        self.notify("textDocument/didClose", doc(uri));
        assert!(self.published(uri, None).is_empty());
    }

    fn published(&self, uri: &str, version: Option<i32>) -> Vec<Json> {
        let notice = self.receive();
        assert_eq!(
            field(&notice, "method").str(),
            Some("textDocument/publishDiagnostics")
        );
        let params = field(&notice, "params");
        assert_eq!(field(params, "uri").str(), Some(uri));
        assert_eq!(params.get("version").and_then(Json::integer), version);
        field(params, "diagnostics").array().unwrap().to_vec()
    }

    fn at(&mut self, method: &str, uri: &str, text: &str, offset: usize) -> Json {
        self.result(
            method,
            object([
                ("textDocument", document(uri)),
                ("position", position(text, offset)),
            ]),
        )
    }

    fn shutdown(&mut self) {
        assert_eq!(self.result("shutdown", Json::Null), Json::Null);
        self.notify("exit", Json::Null);
        self.wait(0);
    }

    fn wait(&mut self, code: i32) {
        self.input.take();
        assert_eq!(
            self.messages.recv_timeout(WAIT),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(self.child.wait().unwrap().code(), Some(code));
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn field<'a>(json: &'a Json, name: &str) -> &'a Json {
    json.get(name)
        .unwrap_or_else(|| panic!("Missing field {name} in {json:?}"))
}

fn source(example: &str) -> (PathBuf, String, String) {
    use std::fmt::Write as _;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(example)
        .canonicalize()
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let portable = path.to_str().unwrap().replace('\\', "/");
    #[cfg(windows)]
    let portable = portable.strip_prefix("//?/").unwrap_or(&portable);
    let mut uri = String::from("file://");
    if !portable.starts_with('/') {
        uri.push('/');
    }
    for byte in portable.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            write!(uri, "%{byte:02X}").unwrap();
        }
    }
    (path, uri, text)
}

fn document(uri: &str) -> Json {
    object([("uri", string(uri))])
}

fn doc(uri: &str) -> Json {
    object([("textDocument", document(uri))])
}

fn position(text: &str, offset: usize) -> Json {
    let text = &text[..offset];
    let line = text.bytes().filter(|&b| b == b'\n').count();
    let character = text.rsplit('\n').next().unwrap().encode_utf16().count();
    object([("line", number(line)), ("character", number(character))])
}

fn range(text: &str, offset: usize, width: usize) -> Json {
    object([
        ("start", position(text, offset)),
        ("end", position(text, offset + width)),
    ])
}

fn span(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("Cannot find {needle:?} in source"))
}

fn labels(completions: &Json) -> Vec<&str> {
    completions
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").str().unwrap())
        .collect()
}

fn hover_text(hover: &Json) -> &str {
    let contents = field(hover, "contents");
    assert_eq!(field(contents, "kind").str(), Some("markdown"));
    field(contents, "value").str().unwrap()
}

fn outline_entry<'a>(outline: &'a Json, name: &str) -> &'a Json {
    outline
        .array()
        .unwrap()
        .iter()
        .find(|symbol| field(symbol, "name").str() == Some(name))
        .unwrap()
}

fn diagnostic<'a>(diagnostics: &'a [Json], code: &str) -> &'a Json {
    diagnostics
        .iter()
        .find(|diagnostic| field(diagnostic, "code").str() == Some(code))
        .unwrap_or_else(|| panic!("Missing diagnostic {code} in {diagnostics:?}"))
}

fn expect_definition(result: &Json, uri: &str, text: &str, start: usize, width: usize) {
    assert_eq!(field(result, "uri").str(), Some(uri));
    assert_eq!(field(result, "range"), &range(text, start, width));
}

#[test]
fn feistel_outline_hover_definition_and_completion() {
    let mut client = Client::start();
    let info = client.initialize();
    let caps = field(&info, "capabilities");
    assert_eq!(field(caps, "textDocumentSync").integer::<u8>(), Some(2));
    assert_eq!(field(caps, "positionEncoding").str(), Some("utf-16"));
    for key in [
        "hoverProvider",
        "definitionProvider",
        "documentSymbolProvider",
        "codeActionProvider",
    ] {
        assert_eq!(field(caps, key), &Json::Bool(true));
    }
    assert!(caps.get("completionProvider").is_some());

    let (_, uri, text) = source("scoped/with_feistel.rc");
    assert!(client.open(&uri, &text).is_empty());
    let outline = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(outline.array().unwrap().len(), 10);
    for (name, declaration, kind) in [
        ("ROT", "const ROT = 5", 14),
        ("Block", "struct Block { u32 l, u32 r }", 23),
        ("keys", "array u32 keys[4]", 18),
        ("b", "struct Block b", 13),
    ] {
        let item = outline_entry(&outline, name);
        let start = span(&text, declaration);
        assert_eq!(field(item, "kind").integer(), Some(kind));
        assert_eq!(
            field(item, "range"),
            &range(&text, start, declaration.len())
        );
        assert_eq!(
            field(item, "selectionRange"),
            &range(&text, start + declaration.rfind(name).unwrap(), name.len())
        );
    }
    let round = outline_entry(&outline, "round");
    let range_start = span(
        &text,
        "#[budget(erased_bits <= 0, data <= 38, control <= 45)]",
    );
    let start = span(&text, "procedure round(");
    let end = span(&text, "s.l <=> s.r") + "s.l <=> s.r".len();
    assert_eq!(
        field(round, "range"),
        &range(&text, range_start, end - range_start)
    );
    assert_eq!(field(round, "selectionRange"), &range(&text, start + 10, 5));

    let call = span(&text, "call round(b, kw)");
    let hover = client.at("textDocument/hover", &uri, &text, call + 5);
    let details = hover_text(&hover);
    assert!(
        details.contains("procedure round(struct Block s, u32 k)"),
        "{details}"
    );
    assert!(
        details.contains("Worst-case energy events: data:"),
        "{details}"
    );
    assert!(details.contains("R-NRG-001"), "{details}");
    let add = client.at(
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "call add_to(k, f)") + 5,
    );
    assert!(hover_text(&add).contains(
        "Worst-case energy events: data: 1, erased_bits: 0, fanouts: 1, parks: 0, memory: 0, control: 1, io: 0"
    ));
    let definition = client.at("textDocument/definition", &uri, &text, call + 5);
    expect_definition(&definition, &uri, &text, start + 10, 5);
    let definition = client.at(
        "textDocument/definition",
        &uri,
        &text,
        start + "procedure round(struct ".len(),
    );
    expect_definition(
        &definition,
        &uri,
        &text,
        span(&text, "struct Block {") + 7,
        5,
    );

    let use_p = span(&text, "f ^= p end") + "f ^= ".len();
    let let_p = span(&text, "let p = t * MUL") + 4;
    let definition = client.at("textDocument/definition", &uri, &text, use_p);
    expect_definition(&definition, &uri, &text, let_p, 1);
    let hover = client.at("textDocument/hover", &uri, &text, use_p);
    assert!(hover_text(&hover).contains("variable · u32"), "{hover:?}");
    let inside = client.at("textDocument/completion", &uri, &text, use_p);
    assert!(labels(&inside).contains(&"p"));
    let outside = client.at("textDocument/completion", &uri, &text, start);
    for expected in [
        "add_to", "round", "encrypt", "with", "let", "bool", "keys", "ROT",
    ] {
        assert!(labels(&outside).contains(&expected), "{outside:?}");
    }
    assert!(!labels(&outside).contains(&"p"));
    let prefix = client.at("textDocument/completion", &uri, &text, call + 7);
    assert_eq!(labels(&prefix), vec!["round"]);
    client.close(&uri);
    client.shutdown();
}

#[test]
fn secret_symbols_and_diagnostics_follow_full_buffer_changes() {
    let mut client = Client::start();
    client.initialize();
    let (_, uri, text) = source("scoped/secret_arx_mac.rc");
    assert!(client.open(&uri, &text).is_empty());
    let outline = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(outline.array().unwrap().len(), 14);
    for name in ["State", "keys", "st", "tag", "round", "release", "main"] {
        outline_entry(&outline, name);
    }
    let secret = client.at(
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "secret array u32 keys[4]") + "secret array u32 ".len(),
    );
    assert!(hover_text(&secret).contains("array · u32 · secret"));
    let variable = client.at(
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "st.a ^= n0") + 3,
    );
    assert!(hover_text(&variable).contains("field · u32 · secret"));
    let procedure = client.at(
        "textDocument/hover",
        &uri,
        &text,
        span(&text, "call release(st, tag)") + 5,
    );
    assert!(hover_text(&procedure).contains("procedure release(secret struct State s, u32 out)"));
    assert!(hover_text(&procedure).contains("Worst-case energy events:"));
    let keyword = client.at(
        "textDocument/hover",
        &uri,
        &text,
        text.rfind("declassify(").unwrap(),
    );
    assert!(hover_text(&keyword).contains("(L8)"));

    let broken = text.replace("out ^= declassify(s.a ^ s.b)", "out ^= s.a ^ s.b");
    let diagnostics = client.change(&uri, &broken, 2);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    let leak = diagnostic(&diagnostics, "R-SEC-004");
    let begin = span(&broken, "s.a ^ s.b\n\nprocedure");
    assert_eq!(field(leak, "range"), &range(&broken, begin, "s.a".len()));
    assert!(field(leak, "message").str().unwrap().contains("L8"));
    assert!(client.change(&uri, &text, 3).is_empty());
    client.close(&uri);
    client.shutdown();
}

#[test]
fn disk_and_live_imports_update_definitions_and_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    let (_, uri, text) = source("scoped/q16_import.rc");
    let (path, imported_uri, imported) = source("scoped/q16_sat.rc");
    assert!(client.open(&uri, &text).is_empty());
    let definition = client.at(
        "textDocument/definition",
        &uri,
        &text,
        span(&text, "\"q16_sat.rc\"") + 2,
    );
    expect_definition(&definition, &imported_uri, &imported, 0, 0);
    let procedure = span(&text, "call q16_mul(") + 5;
    let structure = span(&text, "struct Sat ab") + 7;
    let call = client.at("textDocument/definition", &uri, &text, procedure);
    expect_definition(
        &call,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );
    let declaration = client.at("textDocument/definition", &uri, &text, structure);
    let hover = client.at("textDocument/hover", &uri, &text, procedure);
    assert!(hover_text(&hover).contains("procedure q16_mul(a, b, struct Sat r)"));
    assert!(hover_text(&hover).contains("Worst-case energy events: data:"));
    expect_definition(
        &declaration,
        &imported_uri,
        &imported,
        imported.rfind("struct Sat {").unwrap() + 7,
        3,
    );
    assert!(
        labels(&client.at("textDocument/completion", &uri, &text, procedure + 4))
            .contains(&"q16_add")
    );
    assert!(!labels(&client.at("textDocument/completion", &uri, &text, 0)).contains(&"sum"));

    let live = format!("// Unsaved offset shift 🧪\n{imported}");
    assert!(client.open(&imported_uri, &live).is_empty());
    assert!(client.published(&uri, Some(1)).is_empty());
    let call = client.at("textDocument/definition", &uri, &text, procedure);
    expect_definition(
        &call,
        &imported_uri,
        &live,
        span(&live, "procedure q16_mul(") + 10,
        7,
    );
    let bad = live
        .replace("procedure q16_mul(", "procedure q16_moved(")
        .replace("call q16_mul(", "call q16_moved(");
    assert!(client.change(&imported_uri, &bad, 2).is_empty());
    let diagnostics = client.published(&uri, Some(1));
    let missing = diagnostic(&diagnostics, "R-WF-006");
    assert_eq!(
        field(missing, "range"),
        &range(&text, procedure, "q16_mul".len())
    );
    assert_eq!(
        client.at("textDocument/definition", &uri, &text, procedure),
        Json::Null
    );

    client.close(&imported_uri);
    assert!(client.published(&uri, Some(1)).is_empty());
    let call = client.at("textDocument/definition", &uri, &text, procedure);
    expect_definition(
        &call,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), imported);

    let name = "q16 unsaved 🧪.rc";
    let virtual_uri = imported_uri.replace("q16_sat.rc", "q16%20unsaved%20%F0%9F%A7%AA.rc");
    let virtual_root = text.replace("q16_sat.rc", name);
    assert!(
        client
            .change(&uri, &virtual_root, 2)
            .iter()
            .any(|item| { field(item, "message").str().unwrap().contains(name) })
    );
    assert!(client.open(&virtual_uri, &live).is_empty());
    assert!(client.published(&uri, Some(2)).is_empty());
    let suffix = virtual_root.rfind(name).unwrap() + name.len() - 2;
    let jump = client.at("textDocument/definition", &uri, &virtual_root, suffix);
    expect_definition(&jump, &virtual_uri, &live, 0, 0);
    client.close(&virtual_uri);
    assert!(
        client
            .published(&uri, Some(2))
            .iter()
            .any(|item| { field(item, "message").str().unwrap().contains(name) })
    );
    client.shutdown();
}

#[test]
fn loop_locals_and_parameters_resolve_in_their_scope() {
    let mut client = Client::start();
    client.initialize();
    let (_, uri, text) = source("scoped/loop_inductive.rc");
    assert!(client.open(&uri, &text).is_empty());
    let declaration = span(&text, "local i = 0 do") + 6;
    let reference = span(&text, "delocal i = n") + 8;
    let result = client.at("textDocument/definition", &uri, &text, reference);
    expect_definition(&result, &uri, &text, declaration, 1);
    let parameter = span(&text, "procedure sum_to(n, acc)") + "procedure sum_to(".len();
    let result = client.at("textDocument/definition", &uri, &text, reference + 4);
    expect_definition(&result, &uri, &text, parameter, 1);
    let scoped = client.at("textDocument/completion", &uri, &text, reference);
    assert!(labels(&scoped).contains(&"i"));
    let other = client.at(
        "textDocument/completion",
        &uri,
        &text,
        span(&text, "procedure main"),
    );
    assert!(!labels(&other).contains(&"i"));
    client.shutdown();
}

#[test]
fn park_diagnostics_self_update_actions_and_utf16_ranges() {
    let mut client = Client::start();
    client.initialize();
    let (_, uri, text) = source("memory/park_stops.rc");
    let diagnostics = client.open(&uri, &text);
    assert_eq!(diagnostics.len(), 2);
    let park = diagnostic(&diagnostics, "R-CHG-001");
    assert_eq!(
        field(park, "range"),
        &range(&text, text.rfind("a += b").unwrap(), "a += b".len())
    );
    assert_eq!(field(park, "severity").integer::<i32>(), Some(1));
    assert_eq!(field(park, "source").str(), Some("recant"));
    assert!(field(park, "message").str().unwrap().contains("L2"));
    diagnostic(&diagnostics, "R-CHG-008");

    let broken = text
        .replace("\na b\n", "\nx b\n")
        .replace("  parkz b;\n  a += b", "  skip;\n  x += x")
        .replace('\n', "\r\n");
    let diagnostics = client.change(&uri, &broken, 2);
    assert_eq!(diagnostics.len(), 1);
    let update = diagnostic(&diagnostics, "R-WF-004");
    assert_eq!(
        field(update, "range"),
        &range(&broken, span(&broken, "x += x") + 5, 1)
    );
    assert!(field(update, "message").str().unwrap().contains("L1"));
    let hint = field(field(update, "data"), "hint").str().unwrap();
    assert!(hint.contains("use a"));
    let actions = client.result(
        "textDocument/codeAction",
        object([
            ("textDocument", document(&uri)),
            ("range", field(update, "range").clone()),
            (
                "context",
                object([
                    ("diagnostics", Json::Array(diagnostics.clone())),
                    ("only", Json::Array(vec![string("quickfix")])),
                ]),
            ),
        ]),
    );
    let actions = actions.array().unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(field(&actions[0], "title").str(), Some(hint));
    assert_eq!(field(&actions[0], "kind").str(), Some("quickfix"));
    let cmd = field(&actions[0], "command");
    client.send(
        &object([
            ("jsonrpc", string("2.0")),
            ("id", string("hint")),
            ("method", string("workspace/executeCommand")),
            ("params", cmd.clone()),
        ])
        .encode(),
    );
    let notice = client.receive();
    assert_eq!(field(&notice, "method").str(), Some("window/showMessage"));
    assert_eq!(field(field(&notice, "params"), "message").str(), Some(hint));
    assert_eq!(field(&client.receive(), "id").str(), Some("hint"));

    let fixed = broken.replace("x += x", "x += b");
    assert!(client.change(&uri, &fixed, 3).is_empty());
    let missing_path = "import \"🧪-missing.rc\"";
    let shifted = format!("{missing_path}\r\n{fixed}");
    let diagnostics = client.change(&uri, &shifted, 4);
    let import = diagnostics
        .iter()
        .find(|item| {
            field(item, "message")
                .str()
                .unwrap()
                .contains("🧪-missing.rc")
        })
        .unwrap();
    assert_eq!(
        field(import, "range"),
        &range(&shifted, 0, missing_path.len())
    );
    assert_eq!(
        field(field(field(import, "range"), "end"), "character").integer::<usize>(),
        Some(22)
    );

    let lex = fixed.replace("  x += b", "  🧪🧪");
    let diagnostics = client.change(&uri, &lex, 5);
    let bad = diagnostic(&diagnostics, "R-LEX-001");
    assert_eq!(
        field(bad, "range"),
        &range(&lex, span(&lex, "🧪🧪"), "🧪🧪".len())
    );
    let syntax = fixed.replace("  x += b", "  x +=");
    let diagnostics = client.change(&uri, &syntax, 6);
    diagnostic(&diagnostics, "R-SYN-001");
    client.close(&uri);
    client.shutdown();
}

#[test]
fn rpc_errors_and_exit_status_preserve_session_boundaries() {
    let mut client = Client::start();
    let early = client.request("textDocument/hover", object([]));
    assert_eq!(
        field(field(&early, "error"), "code").integer(),
        Some(-32002)
    );
    client.initialize();
    client.send("{");
    let malformed = client.receive();
    assert_eq!(field(&malformed, "id"), &Json::Null);
    assert_eq!(
        field(field(&malformed, "error"), "code").integer(),
        Some(-32700)
    );
    client.send(r#"{"jsonrpc":"2.0","method":42,"id":1}"#);
    let invalid = client.receive();
    assert_eq!(field(&invalid, "id"), &Json::Null);
    assert_eq!(
        field(field(&invalid, "error"), "code").integer(),
        Some(-32600)
    );
    client.send(r#"{"jsonrpc":"2.0","method":"unknown","id":"\ud83e\uddea"}"#);
    let unknown = client.receive();
    assert_eq!(field(&unknown, "id").str(), Some("🧪"));
    assert_eq!(
        field(field(&unknown, "error"), "code").integer(),
        Some(-32601)
    );
    let params = client.request("textDocument/hover", object([]));
    assert_eq!(
        field(field(&params, "error"), "code").integer(),
        Some(-32602)
    );
    client.notify("unknown", object([]));
    client.shutdown();

    let mut early = Client::start();
    early.notify("exit", Json::Null);
    early.wait(1);
    let mut eof = Client::start();
    eof.wait(0);
}

#[test]
fn oversized_content_length_is_rejected_immediately() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(b"Content-Length: 10000000000\r\n\r\nhello")
        .unwrap();
    stdin.flush().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "recant-lsp stalled on oversized Content-Length"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    drop(stdin);
    assert!(!status.success());
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert!(err.contains("Content-Length exceeds limit"), "{err}");
}

#[test]
fn edition_header_preserves_imports_outline_hover_and_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    let (_, uri, base) = source("scoped/q16_import.rc");
    let (_, imported_uri, imported) = source("scoped/q16_sat.rc");
    let text = format!("edition \"2026\"\n{base}");
    assert!(client.open(&uri, &text).is_empty());

    let hover = client.at("textDocument/hover", &uri, &text, 0);
    assert!(hover_text(&hover).contains("**edition**"));
    assert!(hover_text(&hover).contains("L12"));

    let outline = client.result(
        "textDocument/documentSymbol",
        object([("textDocument", object([("uri", string(&uri))]))]),
    );
    let names: Vec<&str> = outline
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "name").str().unwrap())
        .collect();
    assert!(names.contains(&"ab"), "{names:?}");
    assert!(names.contains(&"main"), "{names:?}");

    let import_jump = client.at(
        "textDocument/definition",
        &uri,
        &text,
        span(&text, "\"q16_sat.rc\"") + 2,
    );
    expect_definition(&import_jump, &imported_uri, &imported, 0, 0);

    let call = span(&text, "call q16_mul(") + 5;
    let jump = client.at("textDocument/definition", &uri, &text, call);
    expect_definition(
        &jump,
        &imported_uri,
        &imported,
        span(&imported, "procedure q16_mul(") + 10,
        7,
    );

    let bad = format!("edition \"2099\"\n{base}");
    let diagnostics = client.change(&uri, &bad, 2);
    let unknown = diagnostic(&diagnostics, "R-EDT-001");
    assert!(field(unknown, "message").str().unwrap().contains("L12"));

    let shadowed = "edition \"2026\"\nedition\nprocedure main\n  edition += 1\n";
    assert!(client.change(&uri, shadowed, 3).is_empty());
    let header_hover = client.at("textDocument/hover", &uri, shadowed, 0);
    assert!(hover_text(&header_hover).contains("**edition**"));
    assert!(hover_text(&header_hover).contains("L12"));
    assert_eq!(
        client.at("textDocument/definition", &uri, shadowed, 0),
        Json::Null
    );
    let var_use = span(shadowed, "edition += 1");
    let var_decl = span(shadowed, "\nedition\n") + 1;
    let var_jump = client.at("textDocument/definition", &uri, shadowed, var_use);
    expect_definition(&var_jump, &uri, shadowed, var_decl, "edition".len());
    client.shutdown();
}
