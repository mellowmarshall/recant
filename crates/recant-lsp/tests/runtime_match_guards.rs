#![doc = "Runtime match arm guard bindings and code actions through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///runtime-match-guards/main.rc";
const SOURCE: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Rect { w: u32, h: u32 } }\nmode: Mode\nmodes: [Mode; 2]\ntab: [u32; 4]\ni: u32\nx: u32\nflag: bool\nlimit: u32\nout: u32\nfn main() {\n  match mode {\n    Mode::Add(v) if v > limit => {\n      out += v\n    },\n    Mode::Add(small) if small > 0 => {\n      out += 1\n    },\n    Mode::Rect { w, h } if w == h => {\n      out += w\n    },\n    Mode::Idle if flag => {},\n    _ => {},\n  }\n  match modes[i] {\n    Mode::Add(item) if tab[item] > 0 => {\n      out += item\n    },\n    _ => {},\n  }\n  match x + limit {\n    0..=15 if flag => {\n      out += 2\n    },\n    _ => {},\n  }\n}\n";

fn actions(c: &mut Client, text: &str, range: (usize, usize), only: &str) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, range.0)),
            ("end", position(text, range.1)),
        ]),
    );
    put(
        &mut params,
        "context",
        object([
            ("diagnostics", Json::Array(vec![])),
            ("only", Json::Array(vec![string(only)])),
        ]),
    );
    c.result("textDocument/codeAction", params)
}

fn open(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].clone()
}

fn fixed(c: &mut Client, text: &str, title: &str) -> String {
    assert_ne!(open(c, text), Json::Array(vec![]), "{text}");
    let offered = actions(c, text, (0, text.len()), "quickfix");
    let action = offered
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(title))
        .unwrap_or_else(|| panic!("{title}: {text}\n{offered:?}"));
    let next = apply(text, field(field(field(action, "edit"), "changes"), URI));
    assert_eq!(open(c, &next), Json::Array(vec![]), "{next}");
    next
}

#[test]
fn guard_payload_bindings_hover_define_reference_and_rename() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (needle, line, count, ty) in [
        ("v > limit", 12, 3, "**variable · u32**"),
        ("small > 0", 15, 2, "**variable · u32**"),
        ("w == h", 18, 3, "**variable · u32**"),
        ("h =>", 18, 2, "**variable · u32**"),
        ("item] > 0", 25, 3, "**variable · u32**"),
        ("flag => {},", 7, 3, "bool"),
        ("limit => {", 8, 3, "u32"),
    ] {
        let offset = SOURCE.find(needle).unwrap();
        let hover = client
            .result("textDocument/hover", at(URI, SOURCE, offset))
            .encode();
        assert!(hover.contains(ty), "{needle}: {hover}");
        if needle == "v > limit" {
            let body = SOURCE.find("v\n    },").unwrap();
            let inside = client.result("textDocument/hover", at(URI, SOURCE, body));
            assert!(inside.encode().contains("**variable · u32**"), "{inside:?}");
        }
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
        if needle.starts_with(['w', 'h']) {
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
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    client.close();
}

#[test]
fn guarded_arms_do_not_cover_variants_or_the_scalar_domain() {
    let mut c = Client::start();
    c.initialize();
    let head = "edition \"2027\"\nenum Mode { A, B(u32), C { w: u32 } }\nm0: Mode\nx: u32\nflag: bool\nout: u32\n";
    let text = format!("{head}fn main() {{ match m0 {{ Mode::A if flag => {{}} }} }}\n");
    let next = fixed(&mut c, &text, "Add missing match arms");
    for arm in ["Mode::A => {}", "Mode::B(_0) => {}", "Mode::C { w } => {}"] {
        assert!(next.contains(arm), "{next}");
    }
    assert!(next.contains("Mode::A if flag => {}"), "{next}");
    let text = format!(
        "{head}fn main() {{ match m0 {{ Mode::B(v) if v > 3 => {{}}, Mode::A => {{}}, _ if flag => {{}} }} }}\n"
    );
    let next = fixed(&mut c, &text, "Add missing match arms");
    assert!(next.contains("Mode::B(_0) => {}"), "{next}");
    assert!(next.contains("Mode::C { w } => {}"), "{next}");
    assert_eq!(next.matches("Mode::A").count(), 1, "{next}");
    let text = format!("{head}fn main() {{ match x {{ 0..=u32::MAX if flag => {{}} }} }}\n");
    let next = fixed(&mut c, &text, "Add wildcard match arm");
    assert!(next.contains("_ => {}"), "{next}");
    let text = format!("{head}fn main() {{ match x & 3 {{ _ if flag => {{ out += 1 }} }} }}\n");
    let next = fixed(&mut c, &text, "Add wildcard match arm");
    assert!(next.contains("_ if flag => { out += 1 }"), "{next}");
    assert!(next.contains("\n_ => {}"), "{next}");
    c.close();
}

#[test]
fn guarded_matches_are_not_converted_to_if_let() {
    let mut c = Client::start();
    c.initialize();
    let head =
        "edition \"2027\"\nenum Mode { A, B(u32) }\nm0: Mode\nflag: bool\nout: u32\nfn main() { ";
    let guarded =
        format!("{head}match m0 {{ Mode::B(v) if v > 3 => {{ out += 1 }}, _ => {{}} }} }}\n");
    assert_eq!(open(&mut c, &guarded), Json::Array(vec![]));
    let at = guarded.find("match m0").unwrap();
    let offered = actions(&mut c, &guarded, (at, at), "refactor.rewrite").encode();
    assert!(!offered.contains("Convert match to if let"), "{offered}");
    let plain = format!("{head}match m0 {{ Mode::B(v) => {{ out += v }}, _ => {{}} }} }}\n");
    assert_eq!(open(&mut c, &plain), Json::Array(vec![]));
    let offered = actions(&mut c, &plain, (at, at), "refactor.rewrite").encode();
    assert!(offered.contains("Convert match to if let"), "{offered}");
    c.close();
}
