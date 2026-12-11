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
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if bytes.get(i + 1) == Some(&b'\n') {
                i += 2;
            } else {
                i += 1;
            }
            line_starts.push(i);
        } else if bytes[i] == b'\n' {
            i += 1;
            line_starts.push(i);
        } else {
            i += 1;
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
    assert_eq!(
        on_type(&mut client, "file://[::1]/on-type/missing.rc", 0, 0, "}"),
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
        object([
            ("textDocument", object([("uri", string(""))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string("relative path"))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string("file:///bad%ZZ"))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
        object([
            (
                "textDocument",
                object([("uri", string("file:///bad|name"))]),
            ),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
        object([
            ("textDocument", object([("uri", string("file://[::1"))])),
            (
                "position",
                object([("line", number(0)), ("character", number(0))]),
            ),
            ("ch", string("}")),
            ("options", options()),
        ]),
    ] {
        let resp = client.request("textDocument/onTypeFormatting", params);
        assert_eq!(error_code(&resp), -32602, "{resp:?}");
    }
    client.close();
}

#[test]
fn newline_never_deletes_comments_and_preserves_line_endings() {
    let uri = "file:///on-type/comment-preserve.rc";
    let src = "edition \"2027\"\n  // ALPHA  \n\n\nx:u32\n";
    let mut client = Client::start();
    client.initialize();
    client.open(uri, src);

    let edits = on_type(&mut client, uri, 1, 0, "\n");
    let updated = apply_edits(src, edits.array().unwrap());
    assert!(
        updated.contains("// ALPHA"),
        "comment deleted by onTypeFormatting:\n{updated}"
    );

    let crlf_uri = "file:///on-type/crlf.rc";
    let crlf_src = "edition \"2027\"\r\nx: u32\r\nfn main() {\r\n    x+=1;\r\n    x+=2;\r\n}\r\n";
    client.open(crlf_uri, crlf_src);
    let crlf_edits = on_type(&mut client, crlf_uri, 3, 9, ";");
    let crlf_updated = apply_edits(crlf_src, crlf_edits.array().unwrap());
    assert!(
        crlf_updated.contains("  x += 1;\r\n    x+=2;\r\n"),
        "CRLF line ending lost:\n{crlf_updated:?}"
    );
    assert!(
        !crlf_updated.replace("\r\n", "").contains('\n'),
        "mixed LF introduced into CRLF file:\n{crlf_updated:?}"
    );

    let cr_uri = "file:///on-type/cr.rc";
    let cr_src =
        "edition \"2027\"\rx: u32\rfn first() {\r    x+=1;\r}\rfn second() {\r    x+=2;\r}\r";
    client.open(cr_uri, cr_src);
    let cr_edits = on_type(&mut client, cr_uri, 4, 1, "}");
    let cr_updated = apply_edits(cr_src, cr_edits.array().unwrap());
    assert!(
        cr_updated.contains("fn second() {\r    x+=2;\r}\r"),
        "CR-only neighbor modified:\n{cr_updated:?}"
    );
    assert!(
        !cr_updated.contains('\n'),
        "LF introduced into CR-only file:\n{cr_updated:?}"
    );
    client.close();
}

#[test]
fn adjacent_braces_siblings_and_compact_neighbor_lines_stay_scoped() {
    let mut client = Client::start();
    client.initialize();

    let adj_uri = "file:///on-type/adjacent-braces.rc";
    let adj_src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1;\n    if x == 1 {\n        x+=2;\n    } fi x == 3}\n";
    client.open(adj_uri, adj_src);
    let adj_edits = on_type(&mut client, adj_uri, 6, 5, "}");
    let adj_updated = apply_edits(adj_src, adj_edits.array().unwrap());
    assert!(
        adj_updated.contains("    x+=1;\n"),
        "outer statement formatted when closing inner brace:\n{adj_updated}"
    );

    let touch_uri = "file:///on-type/touching-braces.rc";
    let touch_src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1;\n    for i in 0..2 {\n        x+=2;\n    }}\n";
    client.open(touch_uri, touch_src);
    let touch_edits = on_type(&mut client, touch_uri, 6, 5, "}");
    let touch_updated = apply_edits(touch_src, touch_edits.array().unwrap());
    assert!(
        touch_updated.contains("    x+=1;\n"),
        "outer statement formatted on adjacent `}}`:\n{touch_updated}"
    );
    assert!(
        touch_updated.contains("  for i in 0..2 {\n    x += 2;\n"),
        "inner `for` block not formatted on adjacent `}}`:\n{touch_updated}"
    );

    let same_line_uri = "file:///on-type/same-line-procs.rc";
    let same_line_src = "edition \"2027\"\nx: u32\nfn first(){x+=1;} fn second(){x+=2;}\n";
    client.open(same_line_uri, same_line_src);
    assert_eq!(
        on_type(&mut client, same_line_uri, 2, 17, "}"),
        Json::Array(vec![])
    );

    let semi_uri = "file:///on-type/adjacent-semi.rc";
    let semi_src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=1;\n    x+=2; x+=3;\n}\n";
    client.open(semi_uri, semi_src);
    let semi_edits = on_type(&mut client, semi_uri, 3, 9, ";");
    let semi_updated = apply_edits(semi_src, semi_edits.array().unwrap());
    assert!(
        semi_updated.contains("  x += 1;\n    x+=2; x+=3;\n"),
        "adjacent multi-statement line suppressed semicolon edit:\n{semi_updated}"
    );

    let auto_uri = "file:///on-type/auto-close.rc";
    let auto_src = "edition \"2027\"\nx: u32\nfn main() {\n    x+=2;}\n";
    client.open(auto_uri, auto_src);
    let auto_edits = on_type(&mut client, auto_uri, 3, 10, ";");
    assert!(
        !auto_edits.array().unwrap().is_empty(),
        "client-inserted closing brace suppressed semicolon edit"
    );

    let compact_uri = "file:///on-type/compact-pair.rc";
    let compact_src = "edition \"2027\"\nx: u32\nfn first(){x+=1;}\nfn second(){x+=2;}\n";
    client.open(compact_uri, compact_src);
    let compact_edits = on_type(&mut client, compact_uri, 2, 17, "}");
    let compact_updated = apply_edits(compact_src, compact_edits.array().unwrap());
    assert!(
        compact_updated.contains("fn first() {\n  x += 1;\n}\n")
            && compact_updated.contains("fn second(){x+=2;}\n"),
        "compact first procedure did not format cleanly without touching second:\n{compact_updated}"
    );

    let arr_uri = "file:///on-type/array-param.rc";
    let arr_src = "edition \"2027\"\nx: u32\nfn f(a: [u32; 2]) {\n    x+=1;\n}\n";
    client.open(arr_uri, arr_src);
    let arr_edits = on_type(&mut client, arr_uri, 4, 1, "}");
    let arr_updated = apply_edits(arr_src, arr_edits.array().unwrap());
    assert!(
        arr_updated.contains("fn f(a: [u32; 2]) {\n  x += 1;\n}\n"),
        "array-parameter function failed to format on `}}`:\n{arr_updated}"
    );

    let trail_uri = "file:///on-type/trailing-stmt.rc";
    let trail_src = "edition \"2027\"\nx: u32\nfn main() {\n    for i in 0..2 {\n        x+=2;\n    }; x+=3;\n}\n";
    client.open(trail_uri, trail_src);
    assert_eq!(
        on_type(&mut client, trail_uri, 5, 5, "}"),
        Json::Array(vec![])
    );

    let trail_nosemi_uri = "file:///on-type/trailing-nosemi.rc";
    let trail_nosemi_src = "edition \"2027\"\nx: u32\nfn main() {\n    for i in 0..2 {\n        x+=2;\n    } x+=3;\n}\n";
    client.open(trail_nosemi_uri, trail_nosemi_src);
    assert_eq!(
        on_type(&mut client, trail_nosemi_uri, 5, 5, "}"),
        Json::Array(vec![])
    );

    let inline_else_uri = "file:///on-type/inline-else.rc";
    let inline_else_src = "edition \"2027\"\nx: u32\nfn main() {\n    if x == 0 {\n        x+=1;\n    } else { x+=3; }\n}\n";
    client.open(inline_else_uri, inline_else_src);
    assert_eq!(
        on_type(&mut client, inline_else_uri, 5, 5, "}"),
        Json::Array(vec![])
    );

    let crlf_eof_uri = "file:///on-type/crlf-eof.rc";
    let crlf_eof_src = "edition \"2027\"\r\nx: u32\r\nfn first(){x+=1;}";
    client.open(crlf_eof_uri, crlf_eof_src);
    let crlf_eof_edits = on_type(&mut client, crlf_eof_uri, 2, 17, "}");
    let crlf_eof_updated = apply_edits(crlf_eof_src, crlf_eof_edits.array().unwrap());
    assert!(
        crlf_eof_updated.contains("fn first() {\r\n  x += 1;\r\n}\r\n")
            && !crlf_eof_updated.replace("\r\n", "").contains('\n'),
        "CRLF expansion at EOF inserted bare LF:\n{crlf_eof_updated:?}"
    );

    let cr_eof_uri = "file:///on-type/cr-eof.rc";
    let cr_eof_src = "edition \"2027\"\rx: u32\rfn first(){x+=1;}";
    client.open(cr_eof_uri, cr_eof_src);
    let cr_eof_edits = on_type(&mut client, cr_eof_uri, 2, 17, "}");
    let cr_eof_updated = apply_edits(cr_eof_src, cr_eof_edits.array().unwrap());
    assert!(
        cr_eof_updated.contains("fn first() {\r  x += 1;\r}\r") && !cr_eof_updated.contains('\n'),
        "CR-only expansion at EOF inserted bare LF:\n{cr_eof_updated:?}"
    );
    client.close();
}
