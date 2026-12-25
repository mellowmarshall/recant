#![doc = "On-type formatting edge cases, invalid params, comments, and neighbor preservation."]

use crate::json::{Json, number, object, string};
use crate::on_type_formatting::{apply_edits, error_code, on_type, options};
use crate::protocol::Client;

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
