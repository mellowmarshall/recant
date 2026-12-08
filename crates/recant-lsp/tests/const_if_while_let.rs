#![doc = "Constant if let and while let payload bindings through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-if-while-let/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Step { Done, Next(u32) }\nenum Shape { Nil, Dot(Point), Wide { at: Point, w: u64 } }\nconst fn step(n: u32) -> Step {\n  if n == 0 {\n    Step::Done\n  } else {\n    Step::Next(n - 1)\n  }\n}\nconst fn sum(start: u32) -> u32 {\n  let mut cur = start\n  let mut acc: u32 = 0\n  while let Step::Next(next) = step(cur) {\n    acc += next\n    cur = next\n  }\n  acc\n}\nconst fn area(s: Shape) -> u64 {\n  if let Shape::Dot(p) = s {\n    p.x as u64\n  } else if let Shape::Wide { at, w } = s {\n    w + at.y as u64\n  } else {\n    0\n  }\n}\nconst K: u32 = if let Step::Next(v) = step(5) {\n  v * 10\n} else {\n  0\n}\nx: u32\nfn main() {\n  x += K + sum(3)\n}\n";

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
fn payload_bindings_hover_with_types_and_publish_no_diagnostics() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, ty) in [
        ("next) = step", "variable · u32"),
        ("next\n    cur", "variable · u32"),
        ("next\n  }", "variable · u32"),
        ("p) = s", "variable · Point"),
        ("p.x as u64", "variable · Point"),
        ("at, w } = s", "variable · Point"),
        ("w } = s", "variable · u64"),
        ("w + at.y", "variable · u64"),
        ("at.y as u64", "variable · Point"),
        ("v) = step(5)", "variable · u32"),
        ("v * 10", "variable · u32"),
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
    assert!(hover.contains("Value: `40`"), "{hover}");
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    client.close();
}

#[test]
fn payload_bindings_navigate_reference_and_rename() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, line, count) in [
        ("next\n    cur", 14, 3),
        ("p.x as u64", 21, 2),
        ("at.y as u64", 23, 2),
        ("w + at.y", 23, 2),
        ("v * 10", 29, 2),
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
        rename(URI, SOURCE, SOURCE.find("next) = step").unwrap(), "acc"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn payload_binding_completion_stays_in_the_matching_block() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, present, absent) in [
        ("acc += next", vec!["next", "acc", "cur"], vec!["p", "v"]),
        ("acc\n}", vec!["acc", "cur"], vec!["next"]),
        ("p.x as u64", vec!["p", "s"], vec!["at", "w", "next"]),
        ("w + at.y", vec!["at", "w", "s"], vec!["p"]),
        ("0\n  }\n}", vec!["s"], vec!["p", "at", "w"]),
        ("v * 10", vec!["v"], vec!["next", "p"]),
        ("0\n}\nx: u32", vec!["K"], vec!["v"]),
        ("x += K", vec!["K"], vec!["v", "next", "p", "at", "w"]),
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
