#![doc = "Composite `with` locals copied from runtime places through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///with-composite-locals/main.rc";
const SOURCE: &str = "edition \"2027\"\nenum Mode { A, B }\nstruct Point { x: u32, y: u32 }\nout: u32\nsout: secret u32\nmv: Mode\nsmv: secret Mode\npt: Point\nfn main() {\n  with { let e: Mode = mv } do { if e == Mode::B { out += 1 } }\n  with { let s: secret Mode = smv } do { sout ^= s.tag }\n  with { let p: Point = pt } do { out += p.y }\n}\n";

fn hints(client: &mut Client, source: &str) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(source, 0)),
            ("end", position(source, source.len())),
        ]),
    );
    client.result("textDocument/inlayHint", params)
}

#[test]
fn with_composite_locals_lsp_surfaces() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (place, labels) in [("p.y", &["x", "y"][..]), ("s.tag", &["tag"])] {
        let offset = SOURCE.rfind(place).unwrap() + 2;
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        for label in labels {
            assert!(
                completion
                    .encode()
                    .contains(&format!("\"label\":\"{label}\"")),
                "{place}: {completion:?}"
            );
        }
    }
    for (place, declared, note) in [
        (
            "e ==",
            "e: Mode",
            "**variable · Mode**\n\n```recant\nlet e: Mode\n```",
        ),
        (
            "s.tag",
            "s: secret",
            "**variable · Mode · secret**\n\n```recant\nlet s: secret Mode\n```",
        ),
        (
            "p.y",
            "p: Point",
            "**variable · Point**\n\n```recant\nlet p: Point\n```",
        ),
    ] {
        let declaration = SOURCE.find(declared).unwrap();
        for offset in [SOURCE.rfind(place).unwrap(), declaration] {
            let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
            let text = field(field(&hover, "contents"), "value").str().unwrap();
            assert!(text.starts_with(note), "{place}: {text}");
            let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
            assert_eq!(
                field(field(&definition, "range"), "start"),
                &position(SOURCE, declaration),
                "{place}"
            );
        }
    }
    for (place, note) in [
        ("= mv }", "**variable · Mode**\n\n```recant\nmv: Mode\n```"),
        (
            "= smv }",
            "**variable · Mode · secret**\n\n```recant\nsmv: secret Mode\n```",
        ),
        (
            "= pt }",
            "**variable · Point**\n\n```recant\npt: Point\n```",
        ),
    ] {
        let offset = SOURCE.find(place).unwrap() + 2;
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let text = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(text.starts_with(note), "{place}: {text}");
    }
    assert_eq!(hints(&mut client, SOURCE), Json::Array(vec![]));
    assert_eq!(client.diagnostics[URI], Json::Array(vec![]));
    client.close();
}

#[test]
fn with_composite_locals_lsp_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    for (index, (body, code, message)) in [
        (
            "with { let e: Mode = mv; let e: Mode = mv } do { out += 1 }",
            "R-WF-007",
            "local `e` has the name of a local of an enclosing scope",
        ),
        (
            "with { let p: Point = pt; let p = 1 } do { out += 1 }",
            "R-WF-007",
            "`let` temporary `p` has the name of a local of an enclosing scope",
        ),
        (
            "with { let e = mv; let e: Point = pt } do { out += 1 }",
            "R-WF-007",
            "local `e` has the name of a local of an enclosing scope",
        ),
        (
            "with { let e: Mode = smv } do { out += 1 }",
            "R-SEC-004",
            "this composite local writes public `e` from secret `smv.tag`",
        ),
        (
            "with { let e: Point = mv } do { out += 1 }",
            "R-WF-027",
            "composite initializer requires an exact matching type, fields, and shape",
        ),
        (
            "with { let e: Mode = mv } do { e.tag += 1 }",
            "R-WF-028",
            "writes local `e.tag`, which its setup writes",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///with-composite-locals/bad{index}.rc");
        let source = SOURCE.replace("fn main() {\n", &format!("fn main() {{\n  {body}\n"));
        client.open(&uri, &source);
        client.result("textDocument/hover", at(&uri, &source, 0));
        let found = client.diagnostics[&uri].array().unwrap();
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert_eq!(field(&found[0], "code").str(), Some(code), "{body}");
        let text = field(&found[0], "message").str().unwrap();
        assert!(text.contains(message), "{body}: {text}");
        assert!(!text.contains("$local"), "{body}: {text}");
    }
    client.close();
}
