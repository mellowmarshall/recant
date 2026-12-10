#![doc = "Enums carried directly as enum variant payloads through the real language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///enum-in-enum-payloads/main.rc";
const LIB_URI: &str = "file:///enum-in-enum-payloads/lib.rc";
const ARMS: &str = "Add missing match arms";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
enum Inner { Zero, Val(u32) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
enum Inner { Zero, Val(u32) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
struct Moded { mode: Mode, n: u32 }
enum Tri { Off, Wrap(Moded) }
o: Outer
os: [Outer; 2]
lo: lib::Outer
tri: Tri
i: u32
out: u32
fn rmode(md: &Mode, acc: &mut u32) { match md { Mode::A => { acc += 1 }, Mode::B => {} } }
";

const VALID: &str = "fn main() {
  match o { Outer::Wrap(md) => { match md { Mode::A => { out += 1 }, Mode::B => {} }; cant rmode(&md, &mut out) }, Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, Inner::Zero => {} } }, Outer::Idle => {} }
  if let Outer::Hold(f) = os[i] { match f { Inner::Val(w) => { w += 1 }, Inner::Zero => {} } }
  match lo { lib::Outer::Wrap(lm) => { match lm { lib::Mode::A => { out += 1 }, lib::Mode::B => {} } }, lib::Outer::Hold(le) => { match le { lib::Inner::Val(lv) => { lv += 1 }, lib::Inner::Zero => {} } }, lib::Outer::Idle => {} }
  match tri { Tri::Wrap(x) => { if x.mode == Mode::B { x.n += 1 } fi x.mode == Mode::B }, Tri::Off => {} }
  match o { Outer::Wrap(nd) => { if nd == Mode::B { out += 1 } fi nd == Mode::B }, _ => {} }
}
";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c
}

fn open(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].clone()
}

fn offered(c: &mut Client, text: &str) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    put(
        &mut params,
        "context",
        object([
            ("diagnostics", Json::Array(vec![])),
            ("only", Json::Array(vec![string("quickfix")])),
        ]),
    );
    c.result("textDocument/codeAction", params)
}

fn arms(c: &mut Client, body: &str, arm: &str) {
    let text = format!("{HEAD}fn main() {{ {body} }}\n");
    let shown = open(c, &text);
    assert_ne!(shown, Json::Array(vec![]), "{body}");
    for diagnostic in shown.array().unwrap() {
        clean(field(diagnostic, "message").str().unwrap(), body);
    }
    let offered = offered(c, &text);
    let action = offered
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(ARMS))
        .unwrap_or_else(|| panic!("{body}\n{offered:?}"));
    let edits = field(field(field(action, "edit"), "changes"), URI);
    let written: Vec<_> = edits
        .array()
        .unwrap()
        .iter()
        .map(|edit| field(edit, "newText").str().unwrap())
        .collect();
    assert_eq!(written, [format!(",\n{arm}\n")], "{body}");
    let next = apply(&text, edits);
    assert_eq!(open(c, &next), Json::Array(vec![]), "{next}");
}

fn clean(shown: &str, context: &str) {
    assert!(
        !shown.contains('$') && !shown.contains("__") && !shown.contains("payload_"),
        "{context}: {shown}"
    );
}

fn line(text: &str, needle: &str) -> usize {
    text[..text.find(needle).unwrap()].matches('\n').count()
}

#[test]
fn enum_in_enum_payloads_lsp_accepts_valid_source() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    assert_eq!(open(&mut c, &text), Json::Array(vec![]));
    c.close();
}

#[test]
fn enum_in_enum_payloads_lsp_offers_missing_arms() {
    let mut c = start();
    for (body, arm) in [
        (
            "match o { Outer::Wrap(md) => { match md { Mode::A => {} } }, _ => {} }",
            "Mode::B => {}",
        ),
        (
            "match o { Outer::Hold(e) => { match e { Inner::Zero => {} } }, _ => {} }",
            "Inner::Val(_0) => {}",
        ),
        (
            "match os[i] { Outer::Wrap(md) => { match md { Mode::B => {} } }, _ => {} }",
            "Mode::A => {}",
        ),
        (
            "if let Outer::Hold(e) = os[i] { match e { Inner::Zero => {} } }",
            "Inner::Val(_0) => {}",
        ),
        (
            "match lo { lib::Outer::Wrap(md) => { match md { lib::Mode::A => {} } }, _ => {} }",
            "lib::Mode::B => {}",
        ),
        (
            "if let lib::Outer::Hold(e) = lo { match e { lib::Inner::Zero => {} } }",
            "lib::Inner::Val(_0) => {}",
        ),
        (
            "match tri { Tri::Wrap(x) => { with { let e = x.mode } do { match e { Mode::A => {} } } }, _ => {} }",
            "Mode::B => {}",
        ),
        (
            "match o { Outer::Wrap(md) => { with { let c = md } do { match c { Mode::A => {} } } }, _ => {} }",
            "Mode::B => {}",
        ),
    ] {
        arms(&mut c, body, arm);
    }
    c.close();
}

#[test]
fn enum_in_enum_payloads_lsp_hover_and_define_bindings() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    assert_eq!(open(&mut c, &text), Json::Array(vec![]));
    let here = |needle: &str| (URI, line(&text, needle));
    for (needle, shift, says) in [
        ("match md {", 6, "variable · Mode"),
        ("cant rmode(&md", 12, "variable · Mode"),
        ("match e {", 6, "variable · Inner"),
        ("match f {", 6, "variable · Inner"),
        ("match lm {", 6, "variable · lib::Mode"),
        ("match le {", 6, "variable · lib::Inner"),
        ("if nd == Mode::B", 3, "variable · Mode"),
    ] {
        let offset = text.find(needle).unwrap() + shift;
        let hover = c
            .result("textDocument/hover", at(URI, &text, offset))
            .encode();
        assert!(hover.contains(says), "{needle}+{shift}: {hover}");
        clean(&hover, needle);
        let definition = c
            .result("textDocument/definition", at(URI, &text, offset))
            .encode();
        let (uri, line) = here(needle);
        assert!(
            definition.contains(&format!("\"line\":{line}}}}},\"uri\":\"{uri}\"")),
            "{needle}+{shift}: {definition}"
        );
    }
    c.close();
}

#[test]
fn enum_in_enum_payloads_lsp_reports_clean_diagnostics() {
    let mut c = start();
    for (proc, code) in [
        (
            "fn f(x: &Outer) { match x { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } }",
            "R-CHG-009",
        ),
        (
            "fn f(x: &Outer) { match x { Outer::Hold(e) => { match e { Inner::Val(v) => { v += 1 }, _ => {} } }, _ => {} } }",
            "R-CHG-009",
        ),
        (
            "fn f() { with { let c: Outer = o } do { match c { Outer::Wrap(md) => { retag md : Mode::A -> Mode::B }, _ => {} } } }",
            "R-WF-028",
        ),
        (
            "fn f() { match o { Outer::Wrap(md) => { if md == Mode::B { retag md : Mode::B -> Mode::A } }, _ => {} } }",
            "R-WF-026",
        ),
        (
            "fn f() { match o { Outer::Hold(e) => { if e == Inner::Zero { out += 1 } fi e == Inner::Zero }, _ => {} } }",
            "R-WF-020",
        ),
        (
            "fn f() { match o { Outer::Wrap(md) => { out += md }, _ => {} } }",
            "R-WF-027",
        ),
    ]
    .into_iter()
    {
        let text = format!("{HEAD}{proc}\n{VALID}");
        let diagnostics = open(&mut c, &text);
        let shown = diagnostics.encode();
        assert!(shown.contains(code), "{proc}: {shown}");
        for diagnostic in diagnostics.array().unwrap() {
            clean(field(diagnostic, "message").str().unwrap(), proc);
        }
    }
    c.close();
}
