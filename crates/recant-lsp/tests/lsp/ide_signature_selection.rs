#![doc = "Signature help and selection ranges over LSP stdio."]

use crate::ide_folding_workspace::{HEAD, URI};
use crate::json::{Json, number, object, string};
use crate::protocol::*;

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
