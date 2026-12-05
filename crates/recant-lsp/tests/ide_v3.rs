#![doc = "Core IDE capabilities exercised through real JSON-RPC stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;

use json::{Json, number, object, string};
use std::collections::BTreeSet;
use support::*;

const URI: &str = "file:///ide-v3/main.rc";
const HEAD: &str = "edition \"2027\"\nstruct Point { x: u32 }\nstruct Packet<const N: u32> { data: [u32; N] }\nconst fn sum(a: u32, b: u32) -> u32 { a + b }\nx: u32\np: Point\nimpl Point { const ZERO = 0; fn shift(&mut self, dst: &mut u32, k: u32) { dst += k } }\nfn step<const N: u32>(dst: &mut u32, k: u32) { dst += k }\nfn add(dst: &mut u32, k: u32) { dst += k }\nfn rich(secret pair: &(u32, u32), data: &mut [u32; 4], pkt: &Packet<4>) {}\n";

#[test]
fn capabilities_and_malformed_requests() {
    let mut client = Client::start();
    let init = client.initialize();
    let caps = field(&init, "capabilities");
    for key in [
        "workspaceSymbolProvider",
        "foldingRangeProvider",
        "selectionRangeProvider",
    ] {
        assert_eq!(field(caps, key), &Json::Bool(true));
    }
    assert_eq!(
        field(field(caps, "signatureHelpProvider"), "triggerCharacters"),
        &Json::Array(vec![string("("), string(",")])
    );
    for method in [
        "workspace/symbol",
        "textDocument/foldingRange",
        "textDocument/signatureHelp",
        "textDocument/selectionRange",
    ] {
        for params in [
            Json::Null,
            object([]),
            Json::Array(vec![]),
            string("bad"),
            number(-1),
        ] {
            let response = client.request(method, params);
            assert!(response.get("result").is_some() || response.get("error").is_some());
        }
    }
    client.open(URI, HEAD);
    for bad in [
        Json::Null,
        object([]),
        object([("line", number(-1)), ("character", number(-1))]),
        object([("line", number(9999)), ("character", number(9999))]),
        string("bad"),
    ] {
        let mut params = doc(URI);
        put(&mut params, "position", bad);
        let response = client.request("textDocument/signatureHelp", params);
        assert!(response.get("error").is_some() || response.get("result") == Some(&Json::Null));
    }
    assert_eq!(
        client.result("textDocument/selectionRange", doc(URI)),
        Json::Array(vec![])
    );
    client.close();
}

#[test]
fn workspace_open_transitive_imports_and_deduplication() {
    let dir = std::env::temp_dir().join(format!("recant-1288/workspace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let leaf = "edition \"2027\"\nconst fn leaf(n: u32) -> u32 { n }\nfn helper() {}\n";
    std::fs::write(dir.join("leaf.rc"), leaf).unwrap();
    std::fs::write(
        dir.join("lib.rc"),
        "edition \"2027\"\nimport \"leaf.rc\"\nfn library() {}\n",
    )
    .unwrap();
    let uri = format!("file://{}", dir.join("main.rc").display());
    let leaf_uri = format!("file://{}", dir.join("leaf.rc").display());
    let text = "edition \"2027\"\nimport \"lib.rc\" as lib\nimport \"missing.rc\"\nstruct Point { x: u32 }\nenum Mode { Idle }\ntype Count = u32\nconst ORIGIN = Point { x: 0 }\nglobal: u32\nimpl Point { const ZERO = 0; fn shift(&mut self, dst: &mut u32) { dst += self.x } }\nfn main() {}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(&uri, text);
    let imported = client.result("workspace/symbol", object([("query", string("leaf"))]));
    assert_eq!(imported.array().unwrap().len(), 1);
    assert_eq!(
        field(field(&imported.array().unwrap()[0], "location"), "uri").str(),
        Some(leaf_uri.as_str())
    );
    client.open(&leaf_uri, leaf);
    client.open(URI, "edition \"2027\"\nfn unrelated() {}\n");
    for query in [Json::Null, string("")] {
        let symbols = client.result("workspace/symbol", object([("query", query)]));
        let symbols = symbols.array().unwrap();
        let names: BTreeSet<_> = symbols
            .iter()
            .map(|s| field(s, "name").str().unwrap())
            .collect();
        for expected in [
            "leaf",
            "helper",
            "library",
            "Point",
            "Mode",
            "Count",
            "ORIGIN",
            "global",
            "ZERO",
            "shift",
            "unrelated",
        ] {
            assert!(names.contains(expected), "{expected}: {symbols:?}");
        }
        let keys: BTreeSet<_> = symbols
            .iter()
            .map(|s| (field(s, "name").encode(), field(s, "location").encode()))
            .collect();
        assert_eq!(keys.len(), symbols.len());
        for name in ["shift", "ZERO"] {
            let item = symbols
                .iter()
                .find(|s| field(s, "name").str() == Some(name))
                .unwrap();
            assert_eq!(field(item, "containerName").str(), Some("Point"));
        }
        let item = symbols
            .iter()
            .find(|s| field(s, "name").str() == Some("leaf"))
            .unwrap();
        assert_eq!(
            field(field(item, "location"), "uri").str(),
            Some(leaf_uri.as_str())
        );
    }
    assert_eq!(
        client.result("workspace/symbol", object([])),
        client.result("workspace/symbol", object([("query", string(""))]))
    );
    let matches = client.result("workspace/symbol", object([("query", string("sHiF"))]));
    assert_eq!(matches.array().unwrap().len(), 1);
    assert_eq!(
        field(&matches.array().unwrap()[0], "name").str(),
        Some("shift")
    );
    client.close();
    std::fs::remove_dir_all(dir).unwrap();
}

fn folds(client: &mut Client, text: &str) -> Vec<(usize, usize, String)> {
    client.open(URI, text);
    let result = client.result("textDocument/foldingRange", doc(URI));
    let values: Vec<_> = result
        .array()
        .unwrap()
        .iter()
        .map(|r| {
            let start = field(r, "startLine").integer::<usize>().unwrap();
            let end = field(r, "endLine").integer::<usize>().unwrap();
            assert!(start < end);
            assert!(
                end < text
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .split('\n')
                    .count()
            );
            (
                start,
                end,
                r.get("kind").and_then(Json::str).unwrap_or("").to_owned(),
            )
        })
        .collect();
    assert!(values.windows(2).all(|p| p[0] < p[1]));
    values
}

fn folded(values: &[(usize, usize, String)], text: &str, start: &str, end: &str) {
    let start_at = text.find(start).unwrap();
    let end_at = start_at + text[start_at..].find(end).unwrap();
    let line = |at: usize| text[..at].bytes().filter(|b| *b == b'\n').count();
    assert!(
        values
            .iter()
            .any(|(a, b, _)| *a == line(start_at) && *b == line(end_at)),
        "{start} -> {end}: {values:?}"
    );
}

#[test]
fn folding_modern_blocks_literals_and_incomplete_edits() {
    let text = "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\"\n// first\n// second\nconst fn sum(n: u32) -> u32 {\n n + 1\n}\nstruct Point {\n x: u32\n}\nenum State {\n Idle, Busy\n}\nconst ORIGIN = Point {\n x: 0\n}\nconst TABLE = [\n 1, 2, 3\n]\nconst PAIR = (\n 1, 2\n)\nconst COMP = [\n sum(i) for i in 0..4\n]\nx: u32\nimpl Point {\n fn shift(&mut self) {\n  self.x += 1\n }\n}\nfn main() {\n if x == 0 {\n  x += 1\n } else {\n  x -= 1\n } fi x == 1\n for i in 0..4 {\n  x += i\n }\n match x {\n  0 => {\n   skip\n  },\n  _ => { skip }\n }\n with {\n  let y = x\n } do {\n  x += 1\n }\n}\n";
    let mut client = Client::start();
    client.initialize();
    let values = folds(&mut client, text);
    assert!(values.contains(&(1, 2, "imports".into())));
    assert!(values.contains(&(3, 4, "comment".into())));
    for (start, end) in [
        ("const fn sum", "}\nstruct"),
        ("struct Point", "}\nenum"),
        ("enum State", "}\nconst ORIGIN"),
        ("const ORIGIN", "}\nconst TABLE"),
        ("const TABLE", "]\nconst PAIR"),
        ("const PAIR", ")\nconst COMP"),
        ("const COMP", "]\nx:"),
        ("impl Point", "}\nfn main"),
        ("if x", "} fi"),
        ("for i in 0..4 {", "}\n match"),
        ("match x", "}\n with"),
        ("with {", " }\n}\n"),
    ] {
        folded(&values, text, start, end);
    }
    assert!(values.iter().any(|(a, b, _)| *a == 32 && *b == 52));
    let windows = text.replace('\n', "\r\n");
    assert_eq!(folds(&mut client, &windows), values);
    assert_eq!(folds(&mut client, &text.replace('\n', "\r")), values);
    let broken = "edition \"2027\"\nfn main() {\n if x {\n  cant unknown(\n";
    let values = folds(&mut client, broken);
    assert!(values.iter().any(|(a, b, _)| *a == 1 && *b >= 3));
    assert!(values.iter().any(|(a, b, _)| *a == 2 && *b >= 3));
    client.close();
}

#[test]
fn folding_legacy_scopes_and_recovery() {
    let text = "u32 x\nprocedure main\nfrom x == 0 do\n local u32 y = 0 do\n  if x == 0 then\n   x += 1\n  else\n   skip\n  fi x == 1\n delocal y = 0\nuntil x == 1\nfor i = 0 to 2 do\n x += i\nrof\nwith\n let y = x\ndo\n skip\nend\n";
    let mut client = Client::start();
    client.initialize();
    let values = folds(&mut client, text);
    for (start, end) in [
        ("from x", "until x"),
        ("local u32", "delocal y"),
        ("if x", "fi x"),
        ("for i", "rof"),
        ("with", "end"),
    ] {
        folded(&values, text, start, end);
    }
    assert!(values.iter().any(|(a, b, _)| *a == 1 && *b >= 18));
    let broken = "procedure main\nlocal x = 0 do\ncall missing(\n";
    let values = folds(&mut client, broken);
    assert!(values.iter().any(|(a, b, _)| *a == 0 && *b >= 2));
    assert!(values.iter().any(|(a, b, _)| *a == 1 && *b >= 2));
    client.close();
}

fn signature(
    client: &mut Client,
    text: &str,
    marker: &str,
    active: usize,
    label: &str,
    param: &str,
) {
    client.open(URI, text);
    let offset = text.rfind(marker).unwrap() + marker.len();
    let result = client.result("textDocument/signatureHelp", at(URI, text, offset));
    assert_ne!(result, Json::Null, "{marker}: {text}");
    assert_eq!(
        field(&result, "activeSignature").integer::<usize>(),
        Some(0)
    );
    assert_eq!(
        field(&result, "activeParameter").integer::<usize>(),
        Some(active),
        "{marker}: {result:?}"
    );
    let sig = &field(&result, "signatures").array().unwrap()[0];
    assert_eq!(field(sig, "label").str(), Some(label));
    let parameters = field(sig, "parameters").array().unwrap();
    assert_eq!(field(&parameters[active], "label").str(), Some(param));
}

#[test]
fn signatures_live_calls_nested_arguments_and_parameter_syntax() {
    let mut client = Client::start();
    client.initialize();
    for (name, label) in [
        ("step::<4>", "fn step<const N: u32>(dst: &mut u32, k: u32)"),
        ("add", "fn add(dst: &mut u32, k: u32)"),
    ] {
        for verb in ["cant", "recant", "call", "uncall"] {
            for suffix in ["(&mut x, 1) }", "(&mut x, "] {
                let text = format!("{HEAD}fn main() {{ {verb} {name}{suffix}");
                signature(&mut client, &text, "(&mut x, ", 1, label, "k: u32");
            }
        }
    }
    for first in [
        "sum(1, 2)",
        "step::<1, 2>(1, 2)",
        "(1, 2)",
        "[1, 2]",
        "Point { x: 1, y: 2 }",
        "b\"a,b\"",
        "'x'",
        "','",
        "\"a,\\\"b\"",
    ] {
        let text = format!("{HEAD}fn main() {{ x += sum({first}, ");
        signature(
            &mut client,
            &text,
            &format!("sum({first}, "),
            1,
            "const fn sum(a: u32, b: u32) -> u32",
            "b: u32",
        );
    }
    let text = format!("{HEAD}fn main() {{ x += sum(1, 2) }}");
    signature(
        &mut client,
        &text,
        "sum(1",
        0,
        "const fn sum(a: u32, b: u32) -> u32",
        "a: u32",
    );
    let text = format!("{HEAD}fn main() {{ cant rich(&p, &mut x, ");
    signature(
        &mut client,
        &text,
        "rich(&p, &mut x, ",
        2,
        "fn rich(secret pair: &(u32, u32), data: &mut [u32; 4], pkt: &Packet<4>)",
        "pkt: &Packet<4>",
    );
    signature(
        &mut client,
        &text,
        "rich(",
        0,
        "fn rich(secret pair: &(u32, u32), data: &mut [u32; 4], pkt: &Packet<4>)",
        "secret pair: &(u32, u32)",
    );
    let legacy = "u32 x\nprocedure step(u32 a, u32 b) skip\nprocedure main call step(x, ";
    signature(
        &mut client,
        legacy,
        "step(x, ",
        1,
        "procedure step(u32 a, u32 b)",
        "u32 b",
    );
    client.close();
}

#[test]
fn signatures_methods_associated_qualified_and_local_receivers() {
    let mut client = Client::start();
    client.initialize();
    for (call, active, label, param) in [
        (
            "cant p.shift(",
            0,
            "fn shift(dst: &mut u32, k: u32)",
            "dst: &mut u32",
        ),
        (
            "recant p.shift(&mut x, ",
            1,
            "fn shift(dst: &mut u32, k: u32)",
            "k: u32",
        ),
        (
            "cant Point::shift(",
            0,
            "fn shift(&mut self, dst: &mut u32, k: u32)",
            "&mut self",
        ),
        (
            "cant Point::shift(&mut p, &mut x, ",
            2,
            "fn shift(&mut self, dst: &mut u32, k: u32)",
            "k: u32",
        ),
    ] {
        signature(
            &mut client,
            &format!("{HEAD}fn main() {{ {call}"),
            call,
            active,
            label,
            param,
        );
    }
    for body in [
        "fn use_param(q: &mut Point) { cant q.shift(&mut x, ",
        "fn main() { local q: Point { cant q.shift(&mut x, ",
    ] {
        signature(
            &mut client,
            &format!("{HEAD}{body}"),
            "q.shift(&mut x, ",
            1,
            "fn shift(dst: &mut u32, k: u32)",
            "k: u32",
        );
    }
    client.open("file:///ide-v3/lib.rc", HEAD);
    for (call, label, param, active) in [
        (
            "cant lib::add(&mut x, ",
            "fn add(dst: &mut u32, k: u32)",
            "k: u32",
            1,
        ),
        (
            "cant lib::step::<4>(&mut x, ",
            "fn step<const N: u32>(dst: &mut u32, k: u32)",
            "k: u32",
            1,
        ),
        (
            "cant lib::Point::shift(",
            "fn shift(&mut self, dst: &mut u32, k: u32)",
            "&mut self",
            0,
        ),
        (
            "x += lib::sum(1, ",
            "const fn sum(a: u32, b: u32) -> u32",
            "b: u32",
            1,
        ),
    ] {
        let text =
            format!("edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {{ {call}");
        signature(&mut client, &text, call, active, label, param);
    }
    client.close();
}

#[test]
fn signature_non_calls_comments_and_strings_return_null() {
    let mut client = Client::start();
    client.initialize();
    for tail in [
        "x += 1",
        "cant unknown(",
        "cant step::<4>(&mut x, 1); ",
        "// cant step::<4>(",
        "cant step::<4>(\"unfinished",
        "cant step::<4>(b\"unfinished",
        "cant step::<4>('x",
        "cant step::<4>(1, // comment",
        "(1 + ",
    ] {
        let text = format!("{HEAD}fn main() {{ {tail}");
        client.open(URI, &text);
        assert_eq!(
            client.result("textDocument/signatureHelp", at(URI, &text, text.len())),
            Json::Null,
            "{tail}"
        );
    }
    client.close();
}

fn selections(client: &mut Client, text: &str, positions: Vec<Json>) -> Vec<Json> {
    client.open(URI, text);
    let count = positions.len();
    let eof: Vec<_> = positions
        .iter()
        .map(|p| *p == position(text, text.len()))
        .collect();
    let mut params = doc(URI);
    put(&mut params, "positions", Json::Array(positions));
    let result = client.result("textDocument/selectionRange", params);
    let ranges = result.array().unwrap();
    assert_eq!(ranges.len(), count);
    for (index, range) in ranges.iter().enumerate() {
        let mut node = range;
        loop {
            let r = field(node, "range");
            let a = byte(text, field(r, "start"));
            let b = byte(text, field(r, "end"));
            assert!(a <= b && b <= text.len());
            if eof[index] {
                assert_eq!(b, text.len());
            }
            let Some(parent) = node.get("parent") else {
                break;
            };
            let outer = field(parent, "range");
            let start = byte(text, field(outer, "start"));
            let end = byte(text, field(outer, "end"));
            assert!(start <= a && b <= end && (start < a || b < end));
            node = parent;
        }
        assert_eq!(
            field(node, "range"),
            &object([
                ("start", position(text, 0)),
                ("end", position(text, text.len()))
            ])
        );
    }
    ranges.to_vec()
}

#[test]
fn selection_nested_expressions_batches_and_utf16() {
    let text = "edition \"2027\"\nstruct Point { x: u32 }\np: Point\nx: u32\nvalues: [u32; 4]\nfn main() {\n if x == 0 {\n  x += p.x + (values[1] * 2)\n }\n}\n";
    let mut client = Client::start();
    client.initialize();
    let at = text.find("p.x +").unwrap() + 2;
    let ranges = selections(
        &mut client,
        text,
        vec![
            position(text, at),
            position(text, text.find("values[1]").unwrap() + 7),
        ],
    );
    let mut selected = Vec::new();
    let mut node = &ranges[0];
    loop {
        let r = field(node, "range");
        selected.push(&text[byte(text, field(r, "start"))..byte(text, field(r, "end"))]);
        let Some(parent) = node.get("parent") else {
            break;
        };
        node = parent;
    }
    for expected in [
        "x",
        "p.x",
        "p.x + (values[1] * 2)",
        "x += p.x + (values[1] * 2)",
    ] {
        assert!(selected.contains(&expected), "{selected:?}");
    }
    assert!(selected.len() >= 7, "{selected:?}");
    assert!(selected.iter().any(|s| s.starts_with('{')));
    assert!(selected.iter().any(|s| s.starts_with("fn main")));
    let call_text = format!("{HEAD}fn main() {{ x += sum(1, 2) }}");
    let calls = selections(
        &mut client,
        &call_text,
        vec![position(
            &call_text,
            call_text.rfind("sum(1, 2)").unwrap() + 4,
        )],
    );
    let mut node = &calls[0];
    let mut found = false;
    loop {
        let range = field(node, "range");
        found |= &call_text
            [byte(&call_text, field(range, "start"))..byte(&call_text, field(range, "end"))]
            == "sum(1, 2)";
        let Some(parent) = node.get("parent") else {
            break;
        };
        node = parent;
    }
    assert!(found, "{calls:?}");
    let unicode = "edition \"2027\"\nfn main() { // 🙂é\n skip\n}\n";
    selections(
        &mut client,
        unicode,
        vec![
            position(unicode, unicode.find('é').unwrap()),
            object([("line", number(1)), ("character", number(17))]),
            position(unicode, unicode.len()),
        ],
    );
    client.close();
}

#[test]
fn selection_empty_invalid_positions_and_invalid_source() {
    let mut client = Client::start();
    client.initialize();
    for text in [
        "",
        "edition \"2027\"\nfn main() {\n cant broken(&mut x, ",
        "// 🙂\n",
        "u32 x\r\nprocedure p\r\n x += 1\r\nprocedure main\r\n call p\r\n",
    ] {
        selections(
            &mut client,
            text,
            vec![
                Json::Null,
                string("bad"),
                object([]),
                object([("line", number(-1)), ("character", number(-5))]),
                object([("line", number(999999)), ("character", number(999999))]),
                position(text, text.len()),
            ],
        );
    }
    client.close();
}
