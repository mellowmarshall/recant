#![doc = "Live stdio tests for LSP 3.17 `textDocument/onTypeFormatting` (#1824)."]

#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use support::{Client, field};

fn options() -> Json {
    object([("tabSize", number(2)), ("insertSpaces", Json::Bool(true))])
}

fn on_type(client: &mut Client, uri: &str, line: usize, character: usize, ch: &str) -> Json {
    let resp = client.request(
        "textDocument/onTypeFormatting",
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(line)), ("character", number(character))]),
            ),
            ("ch", string(ch)),
            ("options", options()),
        ]),
    );
    assert!(resp.get("error").is_none(), "unexpected error: {resp:?}");
    field(&resp, "result").clone()
}

fn apply_edits(text: &str, edits: &[Json]) -> String {
    let mut line_starts = vec![0usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    let to_offset = |pos: &Json| -> usize {
        let line = field(pos, "line").integer::<usize>().unwrap();
        let ch = field(pos, "character").integer::<usize>().unwrap();
        let start = line_starts[line];
        let mut units = 0;
        for (rel, c) in text[start..].char_indices() {
            if units == ch {
                return start + rel;
            }
            units += c.len_utf16();
        }
        text.len()
    };
    let mut spans: Vec<(usize, usize, &str)> = edits
        .iter()
        .map(|edit| {
            let range = field(edit, "range");
            let s = to_offset(field(range, "start"));
            let e = to_offset(field(range, "end"));
            (s, e, field(edit, "newText").str().unwrap())
        })
        .collect();
    spans.sort_by_key(|(s, _, _)| *s);
    let mut out = text.to_owned();
    for (s, e, replacement) in spans.into_iter().rev() {
        out.replace_range(s..e, replacement);
    }
    out
}

fn error_code(resp: &Json) -> i32 {
    field(field(resp, "error"), "code")
        .integer::<i32>()
        .unwrap()
}

#[test]
fn initialize_advertises_on_type_formatting_capability() {
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    let provider = field(caps, "documentOnTypeFormattingProvider");
    assert_eq!(field(provider, "firstTriggerCharacter").str(), Some("}"));
    assert_eq!(
        field(provider, "moreTriggerCharacter"),
        &Json::Array(vec![string(";"), string("\n")])
    );
    client.close();
}

#[test]
fn closing_brace_formats_enclosing_block_without_touching_neighbors() {
    let uri = "file:///on-type/brace.rc";
    let src = "edition \"2027\"\nx: u32\nfn untouched() {\n    x+=1;\n}\nfn target() {\n    x+=2;\n    x+=3;\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    let result = on_type(&mut client, uri, 8, 1, "}");
    let edits = result.array().unwrap();
    assert!(!edits.is_empty(), "expected block formatting edits");
    let updated = apply_edits(src, edits);
    assert!(
        updated.contains("fn untouched() {\n    x+=1;\n}\n"),
        "neighbor block changed:\n{updated}"
    );
    assert!(
        updated.contains("fn target() {\n  x += 2;\n  x += 3;\n}\n"),
        "target block not formatted:\n{updated}"
    );

    client.send(object([
        ("jsonrpc", string("2.0")),
        ("method", string("textDocument/didChange")),
        (
            "params",
            object([
                (
                    "textDocument",
                    object([("uri", string(uri)), ("version", number(2))]),
                ),
                (
                    "contentChanges",
                    Json::Array(vec![object([("text", string(&updated))])]),
                ),
            ]),
        ),
    ]));
    let second = on_type(&mut client, uri, 8, 1, "}");
    assert_eq!(second, Json::Array(vec![]));
    client.close();
}

#[test]
fn closing_brace_in_comment_or_string_does_not_trigger_edits() {
    let uri = "file:///on-type/comment-brace.rc";
    let src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1; // note };\n}  \n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    let line3 = "    x+=1; // note };";
    assert_eq!(
        on_type(&mut client, uri, 3, line3.len() - 1, "}"),
        Json::Array(vec![])
    );
    assert_eq!(
        on_type(&mut client, uri, 3, line3.len(), ";"),
        Json::Array(vec![])
    );

    let after_spaces = on_type(&mut client, uri, 4, 3, "}");
    let updated = apply_edits(src, after_spaces.array().unwrap());
    assert!(
        updated.contains("  x += 1; // note };\n}\n"),
        "real block brace after spaces did not format:\n{updated}"
    );
    let on_brace = on_type(&mut client, uri, 4, 0, "}");
    assert_eq!(apply_edits(src, on_brace.array().unwrap()), updated);
    client.close();
}

#[test]
fn nested_block_brace_formats_inner_block_only() {
    let uri = "file:///on-type/nested.rc";
    let src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1;\n    if x == 1 {\n        x+=2;\n    } fi x == 3\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    let edits = on_type(&mut client, uri, 6, 5, "}");
    let updated = apply_edits(src, edits.array().unwrap());
    assert!(
        updated.contains("    x+=1;\n"),
        "outer statement above inner block changed:\n{updated}"
    );
    assert!(
        updated.contains("  if x == 1 {\n    x += 2;\n  } fi x == 3\n"),
        "inner if block was not formatted:\n{updated}"
    );
    client.close();
}

#[test]
fn semicolon_and_newline_format_local_lines_only() {
    let uri = "file:///on-type/semi-newline.rc";
    let src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1;\n    x+=2;\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    let semi = on_type(&mut client, uri, 3, 9, ";");
    let after_semi = apply_edits(src, semi.array().unwrap());
    assert!(
        after_semi.contains("  x += 1;\n    x+=2;\n"),
        "semicolon formatted wrong lines:\n{after_semi}"
    );

    let nl = on_type(&mut client, uri, 5, 0, "\n");
    let after_nl = apply_edits(src, nl.array().unwrap());
    assert!(
        after_nl.contains("    x+=1;\n  x += 2;\n}\n"),
        "newline formatted wrong lines:\n{after_nl}"
    );
    client.close();
}

#[test]
fn unsupported_triggers_broken_syntax_closed_docs_and_invalid_params() {
    let uri = "file:///on-type/edge.rc";
    let broken = "edition \"2027\"\nfn main( {\n    x+=1;\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, broken);

    assert_eq!(on_type(&mut client, uri, 3, 1, "}"), Json::Array(vec![]));
    assert_eq!(on_type(&mut client, uri, 2, 9, ";"), Json::Array(vec![]));
    assert_eq!(on_type(&mut client, uri, 2, 9, ")"), Json::Array(vec![]));
    assert_eq!(on_type(&mut client, uri, 2, 9, ""), Json::Array(vec![]));
    assert_eq!(on_type(&mut client, uri, 2, 9, "}}"), Json::Array(vec![]));
    assert_eq!(
        on_type(&mut client, "file:///on-type/missing.rc", 0, 0, "}"),
        Json::Array(vec![])
    );

    let emoji_uri = "file:///on-type/emoji.rc";
    client.open(
        emoji_uri,
        "edition \"2027\"\n// 😀\nx: u32\nfn main() {\n  x += 1;\n}\n",
    );

    for params in [
        object([]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            (
                "options",
                object([("tabSize", number(0)), ("insertSpaces", Json::Bool(true))]),
            ),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", number(1)),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(99)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string(uri))])),
            (
                "position",
                object([("line", number(0)), ("character", number(99))]),
            ),
            ("ch", string(";")),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string(emoji_uri))])),
            (
                "position",
                object([("line", number(1)), ("character", number(4))]),
            ),
            ("ch", string(";")),
            ("options", options()),
        ]),
    ] {
        let resp = client.request("textDocument/onTypeFormatting", params);
        assert_eq!(error_code(&resp), -32602, "{resp:?}");
    }
    client.close();
}
