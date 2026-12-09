#![doc = "LSP over stdio for typed array constants initialized from a byte-string constant, an array constant, or a row of a matrix constant: hover, value inlay hints and completion."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::object;
use support::*;

const URI: &str = "file:///const-typed-array-refs/main.rc";

const TEXT: &str = "edition \"2027\"\nconst S = b\"abc\"\nconst A: [u8; 3] = [1, 2, 3]\nconst M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst KEY: [u8; 3] = S\nconst COPY: [u8; 3] = A\nconst ROW: [u32; 2] = M[0]\nconst GRID: [[u32; 2]; 2] = [ROW; 2]\nout: u32\nfn main() {\n  out += KEY[0] as u32 + COPY[1] as u32 + ROW[1] + GRID[1][0]\n}\n";

fn hover(c: &mut Client, offset: usize) -> String {
    let result = c.result("textDocument/hover", at(URI, TEXT, offset));
    field(field(&result, "contents"), "value")
        .str()
        .unwrap()
        .to_owned()
}

#[test]
fn typed_array_constant_references_hover_hint_and_complete() {
    assert!(recant_syntax::parse_checked(TEXT).is_ok());
    let mut c = Client::start();
    c.initialize();
    c.open(URI, TEXT);
    for (name, shape, value) in [
        ("KEY", "[u8; 3]", "[97, 98, 99]"),
        ("COPY", "[u8; 3]", "[1, 2, 3]"),
        ("ROW", "[u32; 2]", "[1, 2]"),
        ("GRID", "[[u32; 2]; 2]", "[[1, 2], [1, 2]]"),
    ] {
        for offset in [
            TEXT.find(&format!("const {name}")).unwrap() + 6,
            TEXT.rfind(name).unwrap(),
        ] {
            let note = hover(&mut c, offset);
            let head = note.lines().next().unwrap().replace(' ', "");
            assert_eq!(
                head,
                format!("**constant·{}**", shape.replace(' ', "")),
                "{name}: {note}"
            );
            assert!(note.contains(value), "{name}: {note}");
        }
    }
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(TEXT, 0)),
            ("end", position(TEXT, TEXT.len())),
        ]),
    );
    let hints = c.result("textDocument/inlayHint", params).encode();
    for value in ["[97, 98, 99]", "[1, 2, 3]", "[1, 2]", "[[1, 2], [1, 2]]"] {
        assert!(hints.contains(&format!("= {value}")), "{value}: {hints}");
    }
    let items = c
        .result(
            "textDocument/completion",
            at(URI, TEXT, TEXT.find("KEY[0]").unwrap()),
        )
        .encode();
    for name in ["KEY", "COPY", "ROW", "GRID"] {
        assert!(items.contains(&format!("\"label\":\"{name}\"")), "{name}");
    }
}
