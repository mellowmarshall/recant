#![doc = "Record array source examples through the language toolchain."]

use recant_syntax::render::string;
use std::io::Write;
use std::process::{Command, Stdio};

fn requests(file: &str, markers: &[(&str, &str)]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(file)
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let uri = format!("file://{}", path.display());
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut send = |message: String| {
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
    };
    send(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.into());
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"languageId":"recant","version":1,"text":{}}}}}}}"#,
        string(&uri),
        string(&source)
    ));
    let mut checks = Vec::new();
    let mut id = 2;
    for (prefix, field) in markers {
        let end = source.find(prefix).unwrap() + prefix.len();
        for method in ["completion", "definition", "hover"] {
            let pos = if method == "completion" { end } else { end + 1 };
            let before = &source[..pos];
            let line = before.bytes().filter(|b| *b == b'\n').count();
            let character = before.rsplit('\n').next().unwrap().encode_utf16().count();
            send(format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}}}}}}"#,
                string(&uri)
            ));
            checks.push((id, method, *field));
            id += 1;
        }
    }
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"shutdown"}}"#
    ));
    send(r#"{"jsonrpc":"2.0","method":"exit"}"#.into());
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains(r#""diagnostics":[]"#), "{output}");
    for (id, method, field) in checks {
        let response = output
            .split("Content-Length:")
            .find(|r| r.contains(&format!(r#""id":{id},"#)))
            .unwrap();
        assert!(
            !response.contains(r#""result":null"#),
            "{method} {field}: {response}"
        );
        match method {
            "completion" => assert!(
                response.contains(&format!(r#""label":"{field}""#)),
                "{response}"
            ),
            "definition" => assert!(
                response.contains(r#""uri":"file://"#) && response.contains(r#""range":{"#),
                "{response}"
            ),
            "hover" => assert!(
                (field == "tag" || response.contains(field)) && response.contains("field"),
                "{response}"
            ),
            _ => unreachable!(),
        }
    }
}

#[test]
fn record_array_fields_resolve_after_indexing_over_stdio() {
    requests(
        "record_arrays.rc",
        &[
            ("pts[index].", "x"),
            ("segs[index].a.", "y"),
            ("scene.pts[index].", "x"),
            ("modes[index].", "tag"),
            ("points[0].", "x"),
        ],
    );
    requests(
        "qualified_record_arrays.rc",
        &[
            ("pts[0].", "wide"),
            ("other[0].", "x"),
            ("scene.pts[0].", "x"),
            ("modes[0].", "tag"),
            ("values[0].", "tag"),
        ],
    );
}
