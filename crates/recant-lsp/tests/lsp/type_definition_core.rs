#![doc = "Core type-definition navigation over LSP stdio."]

use crate::json::{Json, number, object};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///ide-v4/main.rc";

fn location(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
    target_uri: &str,
    target_text: &str,
    target: &str,
) {
    let result = client.result("textDocument/typeDefinition", at(uri, text, offset));
    assert_ne!(result, Json::Null, "{}", &text[offset..]);
    assert_eq!(
        field(&result, "uri").str(),
        Some(target_uri),
        "{offset}: {result:?}"
    );
    let start = target_text.find(target).unwrap();
    assert_eq!(
        field(&result, "range"),
        &object([
            ("start", position(target_text, start)),
            (
                "end",
                position(
                    target_text,
                    start
                        + target
                            .split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap()
                            .len()
                )
            ),
        ])
    );
}

#[test]
fn types_at_declarations_and_uses_in_all_binding_scopes() {
    let text = "edition \"2027\"\nstruct Point { x: u32 }\nenum Mode { Idle }\ntype Alias = Point\nstruct Box { inner: Point }\np: Point\npts: [Point; 4]\nmode: Mode\na: Alias\nb: Box\nconst ORIGIN: Point = Point { x: 0 }\nu: u32\nsigned: i64\nflag: bool\nconst fn read(arg: Point) -> u32 { arg.x }\nimpl Point { fn copy(&mut self, other: &Self) { self.x += other.x } }\nfn use_point(param: &Point) { u += param.x }\nfn main() {\n u += p.x + pts[0].x + mode.tag + a.x + b.inner.x + ORIGIN.x;\n with { let bound: Point = Point { x: 0 } } do { u += bound.x }\n local local_p: Point = Point { x: 0 } { u += local_p.x } delocal local_p = Point { x: 0 }\n}\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for (marker, ty) in [
        ("p: Point", "Point {"),
        ("p.x +", "Point {"),
        ("pts:", "Point {"),
        ("pts[0]", "Point {"),
        ("mode: Mode", "Mode {"),
        ("mode.tag", "Mode {"),
        ("a: Alias", "Alias ="),
        ("a.x", "Alias ="),
        ("inner: Point", "Point {"),
        ("inner.x", "Point {"),
        ("ORIGIN:", "Point {"),
        ("ORIGIN.x", "Point {"),
        ("other:", "Point {"),
        ("other.x", "Point {"),
        ("self.x", "Point {"),
        ("Self)", "Point {"),
        ("arg:", "Point {"),
        ("arg.x", "Point {"),
        ("param:", "Point {"),
        ("param.x", "Point {"),
        ("bound:", "Point {"),
        ("bound.x", "Point {"),
        ("local_p:", "Point {"),
        ("local_p.x", "Point {"),
    ] {
        location(
            &mut client,
            URI,
            text,
            text.find(marker).unwrap(),
            URI,
            text,
            ty,
        );
    }
    for marker in [
        "u: u32",
        "signed: i64",
        "flag: bool",
        "u += p",
        "2027",
        " += p",
    ] {
        assert_eq!(
            client.result(
                "textDocument/typeDefinition",
                at(URI, text, text.find(marker).unwrap())
            ),
            Json::Null,
            "{marker}"
        );
    }
    client.open(URI, "word value\nprocedure main\n value += 1\n");
    assert_eq!(
        client.result(
            "textDocument/typeDefinition",
            at(URI, "word value\nprocedure main\n value += 1\n", 5)
        ),
        Json::Null
    );
    client.close();
}

#[test]
fn type_definition_imports_aliases_and_utf16() {
    let types = "edition \"2027\"\nstruct Point { x: u32 }\ntype Alias = Point\n";
    let types_uri = "file:///ide-v4/types.rc";
    let mut client = Client::start();
    client.initialize();
    client.open(types_uri, types);
    for import in ["import \"types.rc\"", "import \"types.rc\" as t"] {
        let prefix = if import.ends_with("as t") { "t::" } else { "" };
        let text = format!(
            "edition \"2027\"\n{import}\np: {prefix}Point\na: {prefix}Alias\npts: [{prefix}Point; 4]\nx: u32\nfn main() {{ /* 🧪 */ x += p.x + a.x + pts[0].x }}\n"
        );
        client.open(URI, &text);
        for (marker, ty) in [
            ("p:", "Point {"),
            ("p.x", "Point {"),
            ("a:", "Alias ="),
            ("a.x", "Alias ="),
            ("pts:", "Point {"),
            ("pts[0]", "Point {"),
        ] {
            location(
                &mut client,
                URI,
                &text,
                text.find(marker).unwrap(),
                types_uri,
                types,
                ty,
            );
        }
        let mut params = doc(URI);
        let mut pos = position(&text, text.find('🧪').unwrap());
        let ch = field(&pos, "character").integer::<usize>().unwrap();
        put(&mut pos, "character", number(ch + 1));
        put(&mut params, "position", pos);
        assert_eq!(
            client.result("textDocument/typeDefinition", params),
            Json::Null
        );
    }
    client.close();
}

#[test]
fn scalar_alias_and_typed_constant_keep_the_alias_target() {
    let text = "edition \"2027\"\ntype Count = u32\nconst LIMIT: Count = 4\nvalue: Count\nfn main() { value += LIMIT }\n";
    let mut client = Client::start();
    client.initialize();
    client.open(URI, text);
    for marker in ["LIMIT:", "LIMIT }", "value:", "value +="] {
        location(
            &mut client,
            URI,
            text,
            text.find(marker).unwrap(),
            URI,
            text,
            "Count =",
        );
    }
    client.close();
}
