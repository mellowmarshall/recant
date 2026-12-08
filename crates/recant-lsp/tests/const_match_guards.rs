#![doc = "Constant match arm guard payload bindings through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-match-guards/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Option { None, Some(u32) }\nenum Shape { Nil, Dot(Point), Wide { at: Point, w: u64 } }\nconst LIMIT: u32 = 10\nconst fn clamp(o: Option) -> u32 {\n  match o {\n    Option::Some(v) if v > LIMIT => LIMIT,\n    Option::Some(big) if big > 5 => big - 5,\n    Option::Some(_) => 0,\n    Option::None => 1,\n  }\n}\nconst fn area(s: Shape, n: u32) -> u64 {\n  match s {\n    Shape::Dot(p) if p.x == p.y => {\n      return p.x as u64\n    },\n    Shape::Wide { at, w } if w > at.y as u64 => {\n      return w\n    },\n    _ if n % 2 == 0 => {\n      return 2\n    },\n    _ => {\n      return 0\n    },\n  }\n}\nconst K: u32 = match Option::Some(12) {\n  Option::Some(top) if top > LIMIT => top + 1,\n  _ => 0,\n}\nx: u32\nfn main() {\n  x += K + clamp(Option::Some(7))\n}\n";

fn labels(client: &mut Client, needle: &str) -> Vec<String> {
    let offset = SOURCE.find(needle).unwrap();
    client
        .result("textDocument/completion", at(URI, SOURCE, offset))
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").encode().trim_matches('"').to_owned())
        .collect()
}

#[test]
fn guard_bindings_hover_with_types_and_publish_no_diagnostics() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, ty) in [
        ("v) if v > LIMIT", "variable · u32"),
        ("v > LIMIT", "variable · u32"),
        ("big > 5", "variable · u32"),
        ("big - 5", "variable · u32"),
        ("p.x == p.y", "variable · Point"),
        ("p.y =>", "variable · Point"),
        ("p.x as u64", "variable · Point"),
        ("w > at.y", "variable · u64"),
        ("at.y as u64 =>", "variable · Point"),
        ("top > LIMIT", "variable · u32"),
        ("top + 1", "variable · u32"),
        ("n % 2", "u32"),
    ] {
        let offset = SOURCE.find(needle).unwrap();
        let hover = client
            .result("textDocument/hover", at(URI, SOURCE, offset))
            .encode();
        assert!(hover.contains(ty), "{needle}: {hover}");
    }
    let hover = client
        .result(
            "textDocument/hover",
            at(URI, SOURCE, SOURCE.find("K: u32").unwrap()),
        )
        .encode();
    assert!(hover.contains("Value: `13`"), "{hover}");
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    client.close();
}

#[test]
fn guard_bindings_navigate_reference_and_rename() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, line, count) in [
        ("v > LIMIT", 7, 2),
        ("big > 5", 8, 3),
        ("p.x == p.y", 15, 4),
        ("w > at.y", 18, 3),
        ("at.y as u64 =>", 18, 2),
        ("top > LIMIT", 30, 3),
    ] {
        let offset = SOURCE.find(needle).unwrap();
        let definition = client
            .result("textDocument/definition", at(URI, SOURCE, offset))
            .encode();
        assert!(
            definition.contains(&format!("\"line\":{line}")),
            "{needle}: {definition}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), count, "{needle}: {refs:?}");
        if needle.starts_with(['a', 'w']) {
            continue;
        }
        let edit = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&edit, "changes"), URI));
        recant_syntax::parse_checked(&changed).unwrap();
        assert_eq!(changed.matches("renamed").count(), count, "{needle}");
    }
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("big > 5").unwrap(), "o"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn guard_binding_completion_stays_in_the_guarded_arm() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, present, absent) in [
        ("v > LIMIT", vec!["v", "o", "LIMIT"], vec!["big", "p"]),
        ("big > 5", vec!["big", "o"], vec!["v", "top"]),
        ("0,\n    Option::None", vec!["o"], vec!["v", "big"]),
        ("p.x == p.y", vec!["p", "s", "n"], vec!["at", "w"]),
        ("w > at.y", vec!["at", "w", "s"], vec!["p"]),
        ("n % 2", vec!["n", "s"], vec!["p", "at", "w"]),
        ("top > LIMIT", vec!["top", "LIMIT"], vec!["v", "big"]),
        ("x += K", vec!["K"], vec!["v", "big", "top", "p"]),
    ] {
        let names = labels(&mut client, needle);
        for name in present {
            assert!(names.iter().any(|n| n == name), "{needle}: {names:?}");
        }
        for name in absent {
            assert!(!names.iter().any(|n| n == name), "{needle}: {names:?}");
        }
    }
    client.close();
}
