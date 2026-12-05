#![doc = "Self type and associated item coverage."]
#[path = "../src/json.rs"]
mod json;

use json::Json;
use std::io::Write;
use std::process::{Command, Stdio};

fn requests(src: &str, requests: &[(&str, &str)]) -> Vec<Json> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(
        json::object([
            ("jsonrpc", json::string("2.0")),
            ("id", json::number(1)),
            ("method", json::string("initialize")),
            ("params", json::object([])),
        ])
        .encode(),
    );
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///self-types.rc","languageId":"recant","version":1,"text":{}}}}}}}"#,
        recant_syntax::render::string(src)
    ));
    for (i, (method, marker)) in requests.iter().enumerate() {
        let end = src.rfind(marker).unwrap() + marker.len();
        let prefix = &src[..end];
        let line = prefix.bytes().filter(|b| *b == b'\n').count();
        let character = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":"file:///self-types.rc"}},"position":{{"line":{line},"character":{character}}}}}}}"#,
            i + 2
        ));
    }
    send(r#"{"jsonrpc":"2.0","id":99,"method":"shutdown"}"#.into());
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let output = String::from_utf8(out.stdout).unwrap();
    output
        .split("Content-Length: ")
        .filter_map(|f| f.split_once("\r\n\r\n"))
        .map(|(_, body)| json::parse(body.trim().as_bytes()).unwrap())
        .collect()
}

#[test]
fn self_types_stdio_navigation_and_completion() {
    for (definition, owner, expected, body, variant) in [
        (
            "struct Point { x: u32 }",
            "Point",
            "Point",
            "self.x += Self::SIZE",
            None,
        ),
        (
            "struct Ring<const N: u32> { x: u32 }",
            "<const N: u32> Ring<N>",
            "Ring",
            "self.x += Self::SIZE",
            None,
        ),
        (
            "enum State { Idle, Pair { a: u32, b: u32 } }",
            "State",
            "State",
            "match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }; assert Self::SIZE == 2",
            Some("Pair"),
        ),
        (
            "enum Packet<const N: u32> { Idle, Pair { a: u32, b: u32 } }",
            "<const N: u32> Packet<N>",
            "Packet",
            "match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }; assert Self::SIZE == 2",
            Some("Pair"),
        ),
    ] {
        let src = format!(
            "edition \"2027\"\n{definition}\nimpl {owner} {{\n const SIZE = 2\n fn exchange(&mut self, other: &mut Self) {{ self <=> other }}\n fn run(&mut self, other: &mut Self) {{ cant Self::exchange(&mut self, &mut other); recant Self::exchange(&mut self, &mut other); {body} }}\n}}\nfn main() {{}}\n"
        );
        let mut queries = vec![
            ("hover", "other: &mut Sel"),
            ("definition", "other: &mut Sel"),
            ("hover", "Self::exchang"),
            ("definition", "Self::exchang"),
            ("hover", "Self::SIZ"),
            ("definition", "Self::SIZ"),
            ("completion", "Self::"),
            ("completion", "other: &mut Sel"),
        ];
        if variant.is_some() {
            queries.extend([("hover", "Self::Pai"), ("definition", "Self::Pai")]);
        }
        let messages = requests(&src, &queries);
        for (i, (method, marker)) in queries.iter().enumerate() {
            let result = messages
                .iter()
                .find(|m| m.get("id").and_then(Json::integer::<u64>) == Some(i as u64 + 2))
                .unwrap()
                .get("result")
                .unwrap();
            let encoded = result.encode();
            assert_ne!(encoded, "null", "{owner} {method} {marker}: {encoded}");
            if *method == "completion" {
                let labels = result
                    .array()
                    .unwrap()
                    .iter()
                    .filter_map(|v| v.get("label").and_then(Json::str))
                    .collect::<Vec<_>>();
                if marker.contains("&mut") {
                    assert!(labels.contains(&"Self"), "{labels:?}");
                } else {
                    for name in [Some("exchange"), Some("SIZE"), variant]
                        .into_iter()
                        .flatten()
                    {
                        assert!(labels.contains(&name), "{owner}: {labels:?}");
                    }
                }
            }
            if *method == "definition" {
                let line = result
                    .get("range")
                    .unwrap()
                    .get("start")
                    .unwrap()
                    .get("line")
                    .unwrap()
                    .integer::<usize>()
                    .unwrap();
                let target = src.lines().nth(line).unwrap();
                let needle = if marker.contains("&mut") {
                    expected
                } else if marker.contains("exchang") {
                    "fn exchange"
                } else if marker.contains("SIZ") {
                    "const SIZE"
                } else {
                    "Pair"
                };
                assert!(target.contains(needle), "{owner} {marker}: {target}");
            }
        }
    }
}
