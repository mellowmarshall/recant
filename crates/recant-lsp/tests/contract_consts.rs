#![doc = "Constants in contract clauses through the real language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///contract-consts/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Config { limit: u32, big: u64, weights: [u32; 3] }\nconst CFG: Config = Config { limit: 100, big: 5000000000, weights: [1, 2, 3] }\nconst BOUNDS: (u32, u32) = (1, 100)\nconst TABLE: [u32; 4] = [10, 20, 30, 40]\nconst fn limit(n: u32) -> u32 { n * 10 }\nacc: u32\nb: u8\nw: u64\nfn step(v: &mut u32)\n  requires v <= CFG.limit && v < TABLE[3] + limit(7)\n  ensures v == old(v) + BOUNDS.0\n{ v += 1 }\nfn narrow(v: &u8) requires v <= u8::MAX.wrapping_sub(1) {}\nfn wide(v: &u64) requires v <= u64::MAX && v <= CFG.big {}\nfn main() {\n  cant step(&mut acc)\n  cant narrow(&b)\n  cant wide(&w)\n  local i: u32 = 0 {\n    from i == 0 invariant i <= CFG.weights[2] decreases TABLE.len() - i { acc += 1 } loop { i += 1 } until i == CFG.weights[2]\n  } delocal i = CFG.weights[2]\n}\n";

fn after(anchor: &str, token: &str) -> usize {
    let start = SOURCE.find(anchor).unwrap();
    start + SOURCE[start..].find(token).unwrap()
}

#[test]
fn contract_consts_lsp_clean_diagnostics_hover_definition_references() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("\"name\":\"CFG\""), "{symbols:?}");
    assert_eq!(
        client.diagnostics.get(URI).map(Json::encode).as_deref(),
        Some("[]")
    );
    for (anchor, token, declared) in [
        ("requires v <= CFG.limit", "CFG", "const CFG"),
        ("requires v <= CFG.limit", "limit", "limit: u32"),
        ("requires v <= CFG.limit", "TABLE", "const TABLE"),
        ("+ limit(7)", "limit", "const fn limit"),
        ("ensures v ==", "BOUNDS", "const BOUNDS"),
        ("<= u64::MAX && v <= CFG.big", "CFG", "const CFG"),
        ("<= u64::MAX && v <= CFG.big", "big", "big: u64"),
        ("invariant i <=", "CFG", "const CFG"),
        ("invariant i <=", "weights", "weights: [u32; 3]"),
        ("decreases TABLE", "TABLE", "const TABLE"),
    ] {
        let offset = after(anchor, token);
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(
            hover.encode().contains("contents"),
            "{anchor} {token}: {hover:?}"
        );
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        let range = field(
            definition
                .array()
                .and_then(|a| a.first())
                .unwrap_or(&definition),
            "range",
        );
        let start = byte(SOURCE, field(range, "start"));
        let name = &SOURCE[offset..offset + token.len()];
        let expected = SOURCE.find(declared).unwrap() + declared.find(name).unwrap();
        assert_eq!(start, expected, "{anchor} {token}: {definition:?}");
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let references = client.result("textDocument/references", params);
        let found = references.array().unwrap();
        assert!(found.len() >= 2, "{anchor} {token}: {references:?}");
        assert!(
            found
                .iter()
                .any(|r| byte(SOURCE, field(field(r, "range"), "start")) == offset),
            "{anchor} {token}: {references:?}"
        );
    }
    for (anchor, token, says) in [
        ("v <= u8::MAX", "MAX", "u8"),
        ("v <= u8::MAX", "wrapping_sub", "wrapping_sub"),
        ("v <= u64::MAX", "MAX", "u64"),
        ("decreases TABLE", "len", "len"),
        ("ensures v ==", "0", "u32"),
    ] {
        let offset = after(anchor, token);
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(says), "{anchor} {token}: {hover:?}");
    }
    let offset = after("requires v <= CFG.limit", "CFG");
    let renamed = client.result(
        "textDocument/rename",
        rename(URI, SOURCE, offset, "SETTINGS"),
    );
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(changed.matches("SETTINGS").count(), 6, "{changed}");
    assert!(!changed.contains("CFG"), "{changed}");
    recant_syntax::parse_checked(&changed).unwrap();
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "TABLE"));
    invalid(&collision);
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    client.close();
}
