#![doc = "Loop control through the live language server protocol."]

use crate::json::Json;
use crate::protocol::*;
use crate::queries::{assert_clean, started};

const URI: &str = "file:///const-fn-loops/main.rc";
const SOURCE: &str = "edition \"2027\"\nconst fn count() -> u32 {\n  let mut n: u32 = 0\n  while n < 4 {\n    let step = 1\n    n += step\n    if n == 2 { continue }\n    if n == 3 { break }\n  }\n  n\n}\nout: u32\nfn main() { out += count() }\n";

#[test]
fn while_fold_symbols_and_diagnostics_protocol() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    assert_clean(&mut client, URI, SOURCE);
    let folds = client.result("textDocument/foldingRange", doc(URI));
    assert!(
        folds
            .array()
            .unwrap()
            .iter()
            .any(|f| field(f, "startLine").integer() == Some(3)
                && field(f, "endLine").integer() == Some(8)),
        "{folds:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"count\""),
        "{symbols:?}"
    );
    let local = client.result(
        "textDocument/definition",
        at(URI, SOURCE, SOURCE.find("step\n").unwrap()),
    );
    assert!(local.encode().contains("\"line\":4"), "{local:?}");
    let hover = client.result(
        "textDocument/hover",
        at(URI, SOURCE, SOURCE.rfind("count()").unwrap()),
    );
    assert!(
        hover.encode().contains("const fn count() -> u32"),
        "{hover:?}"
    );
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    let data = field(&tokens, "data").array().unwrap();
    let (mut line, mut col) = (0, 0);
    let mut keywords = Vec::new();
    let (tokens, remainder) = data.as_chunks::<5>();
    assert!(remainder.is_empty());
    for token in tokens {
        let delta: i32 = token[0].integer().unwrap();
        line += delta;
        col = if delta == 0 { col } else { 0 } + token[1].integer::<i32>().unwrap();
        if token[3].integer() == Some(0) {
            keywords.push((line, col, token[2].integer::<i32>().unwrap()));
        }
    }
    assert!(keywords.contains(&(3, 2, 5)), "{keywords:?}");
    assert!(keywords.contains(&(6, 16, 8)), "{keywords:?}");
    assert!(keywords.contains(&(7, 16, 5)), "{keywords:?}");
    let offset = SOURCE.rfind("count()").unwrap();
    let changed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "measure"),
    );
    let source = apply(SOURCE, field(field(&changed, "changes"), URI));
    recant_syntax::parse_checked(&source).unwrap();
    assert_eq!(source.matches("measure").count(), 2);
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "out"));
    invalid(&collision);
    client.close();
}

#[test]
fn invalid_unused_and_untaken_control_diagnostics() {
    let mut client = started();
    for body in [
        "break",
        "if false { continue }",
        "match 0 { 1 => { break }, _ => {} }",
    ] {
        let source =
            format!("edition \"2027\"\nconst fn unused() -> u32 {{ {body}; 0 }}\nfn main() {{}}");
        let diagnostics = diagnostics(&mut client, &source);
        assert!(
            diagnostics.encode().contains("enclosing loop"),
            "{diagnostics:?}"
        );
    }
    client.close();
}

fn diagnostics(client: &mut Client, source: &str) -> Json {
    client.open(URI, source);
    client.result("textDocument/documentSymbol", doc(URI));
    let diags = client.diagnostics[URI].clone();
    client.did_close(URI);
    diags
}
