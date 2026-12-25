#![doc = "Self types, qualified module members, and type-alias navigation over LSP stdio."]

use crate::json::Json;
use crate::protocol::{TempDir, at, doc, field, file_uri};
use crate::queries::started;
use std::path::Path;

#[test]
fn self_types_stdio_navigation_and_completion() {
    let uri = "file:///self-types.rc";
    let mut client = started();
    for (definition, owner, expected, body, variant) in [
        (
            "struct Point { x: u32 }",
            "Point",
            "Point",
            "self.x += Self::SIZE",
            None,
        ),
        (
            "struct Ring<const N: u32> { x: u32 }",
            "<const N: u32> Ring<N>",
            "Ring",
            "self.x += Self::SIZE",
            None,
        ),
        (
            "enum State { Idle, Pair { a: u32, b: u32 } }",
            "State",
            "State",
            "match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }; assert Self::SIZE == 2",
            Some("Pair"),
        ),
        (
            "enum Packet<const N: u32> { Idle, Pair { a: u32, b: u32 } }",
            "<const N: u32> Packet<N>",
            "Packet",
            "match self { Self::Idle => {}, Self::Pair { a, b } => { a <=> b } }; assert Self::SIZE == 2",
            Some("Pair"),
        ),
    ] {
        let src = format!(
            "edition \"2027\"\n{definition}\nimpl {owner} {{\n const SIZE = 2\n fn exchange(&mut self, other: &mut Self) {{ self <=> other }}\n fn run(&mut self, other: &mut Self) {{ cant Self::exchange(&mut self, &mut other); recant Self::exchange(&mut self, &mut other); {body} }}\n}}\nfn main() {{}}\n"
        );
        client.open(uri, &src);
        let mut queries = vec![
            ("hover", "other: &mut Sel"),
            ("definition", "other: &mut Sel"),
            ("hover", "Self::exchang"),
            ("definition", "Self::exchang"),
            ("hover", "Self::SIZ"),
            ("definition", "Self::SIZ"),
            ("completion", "Self::"),
            ("completion", "other: &mut Sel"),
        ];
        if variant.is_some() {
            queries.extend([("hover", "Self::Pai"), ("definition", "Self::Pai")]);
        }
        for (method, marker) in queries {
            let end = src.rfind(marker).unwrap() + marker.len();
            let result = client.result(&format!("textDocument/{method}"), at(uri, &src, end));
            let encoded = result.encode();
            assert_ne!(encoded, "null", "{owner} {method} {marker}: {encoded}");
            if method == "completion" {
                let labels: Vec<_> = result
                    .array()
                    .unwrap()
                    .iter()
                    .filter_map(|v| v.get("label").and_then(Json::str))
                    .collect();
                if marker.contains("&mut") {
                    assert!(labels.contains(&"Self"), "{labels:?}");
                } else {
                    for name in [Some("exchange"), Some("SIZE"), variant]
                        .into_iter()
                        .flatten()
                    {
                        assert!(labels.contains(&name), "{owner}: {labels:?}");
                    }
                }
            }
            if method == "definition" {
                let line: usize = field(field(field(&result, "range"), "start"), "line")
                    .integer()
                    .unwrap();
                let target = src.lines().nth(line).unwrap();
                let needle = if marker.contains("&mut") {
                    expected
                } else if marker.contains("exchang") {
                    "fn exchange"
                } else if marker.contains("SIZ") {
                    "const SIZE"
                } else {
                    "Pair"
                };
                assert!(target.contains(needle), "{owner} {marker}: {target}");
            }
        }
    }
    client.close();
}

#[test]
fn aliases_and_module_members_resolve_over_stdio() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/qualified_aliases.rc")
        .canonicalize()
        .unwrap();
    let source = std::fs::read_to_string(&path).unwrap();
    let uri = file_uri(&path);
    let mut client = started();
    client.open(&uri, &source);
    let mut combined = String::new();
    for (method, marker) in [
        ("definition", "type Word = a::Word"),
        ("hover", "x: Word"),
        ("completion", "cant a::"),
        ("signatureHelp", "cant a::step("),
        ("definition", "b::Mode::Idle"),
        ("completion", "b::Mode::"),
        ("hover", "cant b::step"),
    ] {
        let end = source.find(marker).unwrap() + marker.len();
        let offset = end - usize::from(matches!(method, "hover" | "definition"));
        let req = format!("textDocument/{method}");
        let res = client.result(&req, at(&uri, &source, offset));
        let encoded = res.encode();
        assert_ne!(encoded, "null", "{method} {marker}");
        combined.push_str(&encoded);
    }
    let syms = client.result("textDocument/documentSymbol", doc(&uri));
    assert_ne!(syms.encode(), "null");
    combined.push_str(&syms.encode());
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
    for want in [
        "alias_a.rc",
        "alias_b.rc",
        "type alias",
        "type Word = u32",
        "fn step(x: &mut Word)",
        r#""label":"Idle""#,
        r#""label":"step""#,
        r#""name":"AliasEnum""#,
    ] {
        assert!(combined.contains(want), "missing {want}: {combined}");
    }
    client.close();
}

#[test]
fn lsp_resolves_qualified_and_aliased_struct_fields_and_blocks_private_leaks() {
    let dir = TempDir::new("aliases", "fields");
    dir.write(
        "leaf.rc",
        "edition \"2027\"\nconst N = 3\nstruct Leaf { lv: u32 }\nfn bump(x: &mut u32) { x += N }\n",
    );
    dir.write(
        "a.rc",
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct State { v: u32 }\nfn helper(x: &mut u32) { cant leaf::bump(x) }\n",
    );
    let source = concat!(
        "edition \"2027\"\n",
        "import \"a.rc\" as a\n",
        "import \"a.rc\"\n",
        "struct LocalSt { f: u32 }\n",
        "type LocalAlias = LocalSt\n",
        "type QualAlias = a::State\n",
        "sa: a::State\n",
        "sal: LocalAlias\n",
        "sqa: QualAlias\n",
        "fn main() {\n",
        "  sa.v += 1\n",
        "  sal.f += 1\n",
        "  sqa.v += 1\n",
        "  sa.v += a::leaf::N\n",
        "  sa.v += leaf::N\n",
        "}\n",
    );
    let (main_path, _) = dir.write("main.rc", source);
    let canon = main_path.canonicalize().unwrap();
    let uri = file_uri(&canon);
    let mut client = started();
    client.open(&uri, source);
    let reqs = [
        ("definition", "sa.v", true, "a.rc", false),
        ("hover", "sa.v", true, "v: u32", false),
        ("completion", "sa.", false, r#""label":"v""#, false),
        ("definition", "sal.f", true, "main.rc", false),
        ("hover", "sal.f", true, "f: u32", false),
        ("completion", "sal.", false, r#""label":"f""#, false),
        ("definition", "sqa.v", true, "a.rc", false),
        ("hover", "sqa.v", true, "v: u32", false),
        ("completion", "sqa.", false, r#""label":"v""#, false),
        ("definition", "a::leaf::N", true, "null", true),
        ("completion", "a::leaf::", false, "[]", true),
        ("definition", "leaf::N", true, "null", true),
        ("completion", "leaf::", false, "[]", true),
    ];
    for (method, marker, on_last, want, expect_empty) in reqs {
        let end = source.find(marker).unwrap() + marker.len();
        let offset = if on_last { end - 1 } else { end };
        let req = format!("textDocument/{method}");
        let res = client.result(&req, at(&uri, source, offset));
        let encoded = res.encode();
        if expect_empty {
            assert_eq!(encoded, want, "{method} {marker}: {encoded}");
        } else {
            assert!(
                encoded != "null" && encoded != "[]",
                "{method} {marker} empty: {encoded}"
            );
            assert!(
                encoded.contains(want),
                "{method} {marker} missing {want}: {encoded}"
            );
        }
    }
    client.close();
}
