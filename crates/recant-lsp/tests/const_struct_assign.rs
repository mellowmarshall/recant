#![doc = "Constant construction references through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object};
use support::*;

const URI: &str = "file:///const-struct-assign/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst fn point(x: u32, y: u32) -> Point {\nlet base = Point { x, y }\nlet next = Point { x: 9, ..base }\nPoint { y, ..next }\n}\nconst P: Point = point(1, 2)\nfn main() {}\n";

#[test]
fn shorthand_navigation_rename_and_update_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (offset, ty, count) in [
        (SOURCE.find("{ x, y }").unwrap() + 2, "u32", 2),
        (SOURCE.find("{ y, ..next }").unwrap() + 2, "u32", 3),
        (SOURCE.find("..base").unwrap() + 2, "Point", 2),
    ] {
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(ty), "{hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert!(definition.encode().contains("range"), "{definition:?}");
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(refs.array().unwrap().len(), count, "{refs:?}");
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        if ty == "u32" {
            let name = &SOURCE[offset..offset + 1];
            assert!(changed.contains(&format!("{name}: renamed")), "{changed}");
        } else {
            assert!(changed.contains("..renamed"), "{changed}");
        }
        recant_syntax::parse_checked(&changed).unwrap_or_else(|e| panic!("{changed}\n{e:?}"));
    }
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("x: u32").unwrap(), "horizontal"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert!(changed.contains("Point { horizontal: x, y }"), "{changed}");
    assert!(
        changed.contains("Point { horizontal: 9, ..base }"),
        "{changed}"
    );
    recant_syntax::parse_checked(&changed).unwrap();
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    let mut classified = std::collections::BTreeMap::new();
    let (mut line, mut character) = (0, 0);
    let (rows, remainder) = field(&tokens, "data").array().unwrap().as_chunks::<5>();
    assert!(remainder.is_empty());
    for row in rows {
        let values: Vec<usize> = row.iter().map(|v| v.integer().unwrap()).collect();
        line += values[0];
        character = if values[0] == 0 {
            character + values[1]
        } else {
            values[1]
        };
        let offset = byte(
            SOURCE,
            &object([("line", number(line)), ("character", number(character))]),
        );
        classified.insert(offset, values[3]);
    }
    for offset in [
        SOURCE.find("{ x, y }").unwrap() + 2,
        SOURCE.find("..base").unwrap() + 2,
    ] {
        assert_eq!(classified.get(&offset), Some(&7));
    }
    assert_eq!(classified.get(&SOURCE.find("x: 9").unwrap()), Some(&8));
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    assert!(hints.encode().contains("Point"), "{hints:?}");
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("{ x, y }").unwrap() + 2, "y"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn imported_fields_and_self_shorthand_rename() {
    let library_uri = "file:///const-struct-assign/points.rc";
    let library = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst BASE: Point = Point { x: 1, y: 2 }\nimpl Point { const fn make(x: u32, y: u32) -> Self { Self { x, y } } const fn copy(self) -> Self { Self { ..self } } }";
    let source = "edition \"2027\"\nimport \"points.rc\" as lib\nconst x: u32 = 3\nconst y: u32 = 4\nconst P: lib::Point = lib::Point { x, y }\nconst Q: lib::Point = lib::Point { x: 9, ..lib::BASE }\nconst assert P.x == 3 && Q.y == 2\nfn main() {}";
    let mut client = Client::start();
    client.initialize();
    client.open(library_uri, library);
    client.open(URI, source);
    let definition = client.result(
        "textDocument/definition",
        at(URI, source, source.find("x: 9").unwrap()),
    );
    assert!(definition.encode().contains(library_uri), "{definition:?}");
    let definition = client.result(
        "textDocument/definition",
        at(URI, source, source.find("lib::BASE").unwrap() + 5),
    );
    assert!(definition.encode().contains(library_uri), "{definition:?}");
    let renamed = client.result(
        "textDocument/rename",
        rename(
            library_uri,
            library,
            library.find("x: u32").unwrap(),
            "horizontal",
        ),
    );
    let changes = field(&renamed, "changes");
    let changed_library = apply(library, field(changes, library_uri));
    let changed_source = apply(source, field(changes, URI));
    assert!(
        changed_library.contains("Self { horizontal: x, y }"),
        "{changed_library}"
    );
    assert!(
        changed_source.contains("lib::Point { horizontal: x, y }"),
        "{changed_source}"
    );
    recant_syntax::contracts::parse_file_with(
        std::path::Path::new("main.rc"),
        &changed_source,
        &|_| Ok(changed_library.clone()),
    )
    .unwrap();
    client.close();
}
