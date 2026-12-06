#![doc = "Loop control through the live language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use support::*;

const URI: &str = "file:///const-fn-loops/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst fn count() -> u32 {\n  let mut n: u32 = 0\n  while n < 4 {\n    let step = 1\n    n += step\n    if n == 2 { continue }\n    if n == 3 { break }\n  }\n  n\n}\nout: u32\nfn main() { out += count() }\n";

#[test]
fn while_fold_symbols_and_diagnostics_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    assert!(diagnostics(SOURCE).array().unwrap().is_empty());
    let folds = client.result("textDocument/foldingRange", doc(URI));
    assert!(
        folds
            .array()
            .unwrap()
            .iter()
            .any(|f| field(f, "startLine").integer() == Some(3)
                && field(f, "endLine").integer() == Some(8)),
        "{folds:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"count\""),
        "{symbols:?}"
    );
    let local = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("step\n").unwrap()),
    );
    assert!(local.encode().contains("\"line\":4"), "{local:?}");
    let hover = client.result(
        "textDocument/hover",
        at(URI, SOURCE, SOURCE.rfind("count()").unwrap()),
    );
    assert!(
        hover.encode().contains("const fn count() -> u32"),
        "{hover:?}"
    );
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    let data = field(&tokens, "data").array().unwrap();
    let (mut line, mut col) = (0, 0);
    let mut keywords = Vec::new();
    let (tokens, remainder) = data.as_chunks::<5>();
    assert!(remainder.is_empty());
    for token in tokens {
        let delta: i32 = token[0].integer().unwrap();
        line += delta;
        col = if delta == 0 { col } else { 0 } + token[1].integer::<i32>().unwrap();
        if token[3].integer() == Some(0) {
            keywords.push((line, col, token[2].integer::<i32>().unwrap()));
        }
    }
    assert!(keywords.contains(&(3, 2, 5)), "{keywords:?}");
    assert!(keywords.contains(&(6, 16, 8)), "{keywords:?}");
    assert!(keywords.contains(&(7, 16, 5)), "{keywords:?}");
    let offset = SOURCE.rfind("count()").unwrap();
    let changed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "measure"),
    );
    let source = apply(SOURCE, field(field(&changed, "changes"), URI));
    recant_syntax::parse_checked(&source).unwrap();
    assert_eq!(source.matches("measure").count(), 2);
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn invalid_unused_and_untaken_control_diagnostics() {
    for body in [
        "break",
        "if false { continue }",
        "match 0 { 1 => { break }, _ => {} }",
    ] {
        let source =
            format!("edition \"2027\"\nconst fn unused() -> u32 {{ {body}; 0 }}\nfn main() {{}}");
        let diagnostics = diagnostics(&source);
        assert!(
            diagnostics.encode().contains("enclosing loop"),
            "{diagnostics:?}"
        );
    }
}

fn diagnostics(source: &str) -> json::Json {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let messages = [
        json::parse(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap(),
        json::object([
            ("jsonrpc", json::string("2.0")),
            ("method", json::string("textDocument/didOpen")),
            (
                "params",
                json::object([(
                    "textDocument",
                    json::object([
                        ("uri", json::string(URI)),
                        ("version", json::number(1)),
                        ("languageId", json::string("recant")),
                        ("text", json::string(source)),
                    ]),
                )]),
            ),
        ]),
        json::parse(br#"{"jsonrpc":"2.0","id":2,"method":"shutdown","params":null}"#).unwrap(),
        json::parse(br#"{"jsonrpc":"2.0","method":"exit","params":null}"#).unwrap(),
    ];
    for message in messages {
        let body = message.encode();
        write!(input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut bytes = output.stdout.as_slice();
    while !bytes.is_empty() {
        let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let length: usize = std::str::from_utf8(&bytes[..end])
            .unwrap()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        let message = json::parse(&bytes[end + 4..end + 4 + length]).unwrap();
        bytes = &bytes[end + 4 + length..];
        if message.get("method").and_then(json::Json::str)
            == Some("textDocument/publishDiagnostics")
        {
            return field(field(&message, "params"), "diagnostics").clone();
        }
    }
    panic!("no published diagnostics");
}
