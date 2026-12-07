#![doc = "Constant enum values and enum impl const fn through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-fn-enums/main.rc";
const LIB_URI: &str = "file:///const-fn-enums/lib.rc";
const SOURCE: &str = "edition \"2027\"\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 } }\nconst X: Option = Option::Some(42)\nconst E: Option = Option::None\nconst OP: Op = Op::Add { a: 3, b: 4 }\nconst M: Option = Option::some(5).bump(2)\nconst R: u32 = M.unwrap_or(0)\nx: u32\nimpl Option {\n const fn some(v: u32) -> Self { Self::Some(v) }\n const fn bump(mut self, k: u32) -> Self { match self { Self::Some(v) => { self = Self::Some(v + k) }, Self::None => {} }; self }\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n}\nfn main() { x += R }\n";
const LIB: &str = "edition \"2027\"\nenum Option { None, Some(u32) }\nimpl Option {\n const fn some(v: u32) -> Self { Self::Some(v) }\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n}\n";
const IMPORTER: &str = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst A: lib::Option = lib::Option::Some(4)\nconst B: u32 = lib::Option::some(5).unwrap_or(0) + A.unwrap_or(1)\nx: u32\nfn main() { x += B }\n";

fn labels(completion: &Json) -> Vec<String> {
    completion
        .array()
        .unwrap()
        .iter()
        .map(|item| field(item, "label").encode().trim_matches('"').to_owned())
        .collect()
}

fn hover(client: &mut Client, text: &str, needle: &str) -> String {
    let offset = text.find(needle).unwrap();
    client
        .result("textDocument/hover", at(URI, text, offset))
        .encode()
}

fn references(client: &mut Client, needle: &str) -> usize {
    let mut params = at(URI, SOURCE, SOURCE.find(needle).unwrap());
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(true))]),
    );
    client
        .result("textDocument/references", params)
        .array()
        .unwrap()
        .len()
}

#[test]
fn enum_values_display_in_hover_and_hints() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, value) in [
        ("X: Option", "Value: `Option::Some(42)`"),
        ("E: Option", "Value: `Option::None`"),
        ("OP: Op", "Value: `Op::Add { a: 3, b: 4 }`"),
        ("M: Option", "Value: `Option::Some(7)`"),
        ("R: u32", "Value: `7`"),
        ("some(5)", "Value: `Option::Some(5)`"),
        ("bump(2)", "Value: `Option::Some(7)`"),
        ("unwrap_or(0)", "Value: `7`"),
    ] {
        let hover = hover(&mut client, SOURCE, needle);
        assert!(hover.contains(value), "{needle}: {hover}");
    }
    for needle in ["some(5)", "bump(2)", "unwrap_or(0)"] {
        let hover = hover(&mut client, SOURCE, needle);
        assert!(hover.contains("const fn"), "{needle}: {hover}");
    }
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params).encode();
    for hint in [
        "= Option::Some(42)",
        "= Option::None",
        "= Op::Add { a: 3, b: 4 }",
        "= Option::Some(7)",
        "= 7",
    ] {
        assert!(hints.contains(hint), "{hint}: {hints}");
    }
    client.close();
}

#[test]
fn variants_methods_and_payload_bindings_navigate_and_rename() {
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, line) in [
        ("Some(42)", 1),
        ("None\nconst OP", 1),
        ("Add { a: 3", 2),
        ("Some(v) => v", 1),
        ("some(5)", 10),
        ("bump(2)", 11),
        ("unwrap_or(0)", 12),
        ("v, Self::None => d", 12),
        ("v + k", 11),
    ] {
        let offset = SOURCE.find(needle).unwrap();
        let definition = client
            .result("textDocument/definition", at(URI, SOURCE, offset))
            .encode();
        assert!(
            definition.contains(&format!("\"line\":{line}")),
            "{needle}: {definition}"
        );
    }
    for (needle, count) in [
        ("Some(42)", 6),
        ("None\nconst OP", 4),
        ("Add { a: 3", 2),
        ("bump(2)", 2),
        ("unwrap_or(0)", 2),
    ] {
        assert_eq!(references(&mut client, needle), count, "{needle}");
    }
    for (needle, count) in [
        ("Some(42)", 6),
        ("Add { a: 3", 2),
        ("bump(2)", 2),
        ("unwrap_or(0)", 2),
    ] {
        let edit = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, SOURCE.find(needle).unwrap(), "Renamed"),
        );
        let changed = apply(SOURCE, field(field(&edit, "changes"), URI));
        recant_syntax::parse_checked(&changed).unwrap();
        assert_eq!(changed.matches("Renamed").count(), count, "{needle}");
    }
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("Some(42)").unwrap(), "None"),
    );
    invalid(&collision);
    client.close();
}

#[test]
fn variant_and_method_completion_local_and_imported() {
    let mut client = Client::start();
    client.initialize();
    client.open(LIB_URI, LIB);
    for (source, prefix, expected, absent) in [
        (
            SOURCE,
            "Option::",
            vec!["None", "Some", "some", "bump", "unwrap_or"],
            vec!["Add"],
        ),
        (SOURCE, "Op::", vec!["Nop", "Add"], vec!["Some", "some"]),
        (
            SOURCE,
            "M.",
            vec!["bump", "unwrap_or"],
            vec!["some", "Some"],
        ),
        (
            SOURCE,
            "Option::some(1).",
            vec!["bump", "unwrap_or"],
            vec!["some", "None"],
        ),
        (
            IMPORTER,
            "lib::Option::",
            vec!["None", "Some", "some", "unwrap_or"],
            vec![],
        ),
        (IMPORTER, "A.", vec!["unwrap_or"], vec!["some", "Some"]),
    ] {
        let end = source.find("fn main()").unwrap();
        let text = format!("{}fn main() {{ x += {prefix}", &source[..end]);
        client.open(URI, &text);
        let got = client.result("textDocument/completion", at(URI, &text, text.len()));
        let names = labels(&got);
        for name in expected {
            assert!(names.iter().any(|n| n == name), "{prefix}: {names:?}");
        }
        for name in absent {
            assert!(!names.iter().any(|n| n == name), "{prefix}: {names:?}");
        }
    }
    client.open(URI, IMPORTER);
    for (needle, value, target) in [
        ("A: lib", "Value: `lib::Option::Some(4)`", URI),
        ("B: u32", "Value: `9`", URI),
        ("some(5)", "Value: `lib::Option::Some(5)`", LIB_URI),
        ("unwrap_or(0)", "Value: `5`", LIB_URI),
        ("unwrap_or(1)", "Value: `4`", LIB_URI),
        ("Some(4)", "Some(u32)", LIB_URI),
    ] {
        let hover = hover(&mut client, IMPORTER, needle);
        assert!(hover.contains(value), "{needle}: {hover}");
        let offset = IMPORTER.find(needle).unwrap();
        let definition = client
            .result("textDocument/definition", at(URI, IMPORTER, offset))
            .encode();
        assert!(definition.contains(target), "{needle}: {definition}");
    }
    client.close();
}
