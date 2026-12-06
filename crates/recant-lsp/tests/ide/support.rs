use crate::json::{self, Json, number, object, string};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: usize,
    pub diagnostics: std::collections::BTreeMap<String, Json>,
}

impl Client {
    pub fn start() -> Self {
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
            diagnostics: std::collections::BTreeMap::new(),
        }
    }

    pub fn send(&mut self, value: Json) {
        let body = value.encode();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    pub fn request(&mut self, method: &str, params: Json) -> Json {
        self.id += 1;
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("id", number(self.id)),
            ("method", string(method)),
            ("params", params),
        ]));
        loop {
            let mut header = String::new();
            self.output.read_line(&mut header).unwrap();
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
            let value = json::parse(&body).unwrap();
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

    pub fn result(&mut self, method: &str, params: Json) -> Json {
        field(&self.request(method, params), "result").clone()
    }

    pub fn initialize(&mut self) -> Json {
        self.result("initialize", object([]))
    }

    pub fn open(&mut self, uri: &str, text: &str) {
        self.send(object([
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
    }

    pub fn close(&mut self) {
        self.result("shutdown", Json::Null);
        self.send(object([
            ("jsonrpc", string("2.0")),
            ("method", string("exit")),
        ]));
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            self.child.kill().unwrap();
            self.child.wait().unwrap();
        }
    }
}

pub fn field<'a>(value: &'a Json, name: &str) -> &'a Json {
    value
        .get(name)
        .unwrap_or_else(|| panic!("Missing {name}: {value:?}"))
}

pub fn doc(uri: &str) -> Json {
    object([("textDocument", object([("uri", string(uri))]))])
}

pub fn position(text: &str, offset: usize) -> Json {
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

pub fn at(uri: &str, text: &str, offset: usize) -> Json {
    let mut params = doc(uri);
    put(&mut params, "position", position(text, offset));
    params
}

pub fn put(value: &mut Json, name: &str, item: Json) {
    let Json::Object(fields) = value else {
        panic!()
    };
    fields.insert(name.into(), item);
}

pub fn rename(uri: &str, text: &str, offset: usize, name: &str) -> Json {
    let mut params = at(uri, text, offset);
    put(&mut params, "newName", string(name));
    params
}

pub fn byte(text: &str, position: &Json) -> usize {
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

pub fn apply(text: &str, edits: &Json) -> String {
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

pub fn invalid(response: &Json) {
    assert_eq!(
        field(field(response, "error"), "code").integer::<i32>(),
        Some(-32602)
    );
}
