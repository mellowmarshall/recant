#![doc = "Workspace symbols and folding ranges over LSP stdio."]

use std::collections::BTreeSet;

use crate::json::{Json, object, string};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///ide-v3/main.rc";

pub(crate) const HEAD: &str = "edition \"2027\"\nstruct Point { x: u32 }\nstruct Packet<const N: u32> { data: [u32; N] }\nconst fn sum(a: u32, b: u32) -> u32 { a + b }\nx: u32\np: Point\nimpl Point { const ZERO = 0; fn shift(&mut self, dst: &mut u32, k: u32) { dst += k } }\nfn step<const N: u32>(dst: &mut u32, k: u32) { dst += k }\nfn add(dst: &mut u32, k: u32) { dst += k }\nfn rich(secret pair: &(u32, u32), data: &mut [u32; 4], pkt: &Packet<4>) {}\n";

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
