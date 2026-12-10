#![doc = "Imported scalar alias payloads, direct enum-in-enum payloads, and tuple-alias payloads with zero diagnostics through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///enum-in-enum-aliases/main.rc";
const LIB_URI: &str = "file:///enum-in-enum-aliases/lib.rc";
const ARMS: &str = "Add missing match arms";

const LIB: &str = "edition \"2027\"
type SW = secret u32
type SW2 = SW
type PlainWord = u32
enum LWS { Off, On(SW), Chain(SW2), Pub(PlainWord) }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
enum Inner { Zero, Val(u32) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
type P = (u32, Mode)
type SP = secret (u32, Mode)
enum U { Off, Pair(P) }
enum SU { Off, Secret(SP) }
enum WLS { Off, On(lib::SW), Chain(lib::SW2), Pub(lib::PlainWord), Rec { k: lib::SW, s: secret lib::PlainWord, p: lib::PlainWord } }
w: WLS
lw: lib::LWS
o: Outer
u: U
su: SU
out: u32
sout: secret u32
fn sfm(md: &mut secret Mode) { skip }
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

fn quiet(c: &mut Client, body: &str) -> String {
    let text = format!("{HEAD}fn main() {{\n{body}\n}}\n");
    assert_eq!(open(c, &text), Json::Array(vec![]), "{text}");
    text
}

fn hovers(c: &mut Client, text: &str, cases: &[(&str, usize, &str)]) {
    for (needle, shift, says) in cases {
        let offset = text.find(needle).unwrap_or_else(|| panic!("{needle}")) + shift;
        let hover = c.result("textDocument/hover", at(URI, text, offset));
        let value = field(field(&hover, "contents"), "value").str().unwrap();
        let title = value.lines().next().unwrap();
        assert_eq!(title, format!("**{says}**"), "{needle}+{shift}: {value}");
        assert!(
            !value.contains('$') && !value.contains("__"),
            "{needle}+{shift}: {value}"
        );
    }
}

fn line(text: &str, needle: &str) -> usize {
    text[..text.find(needle).unwrap()].matches('\n').count()
}

fn lands(c: &mut Client, method: &str, text: &str, from: (&str, usize), target: &str) {
    let offset = text.find(from.0).unwrap() + from.1;
    let found = c.result(method, at(URI, text, offset)).encode();
    let wanted = format!("\"line\":{}}}}},\"uri\":\"{URI}\"", line(text, target));
    assert!(found.contains(&wanted), "{method} {from:?}: {found}");
}

fn arms(c: &mut Client, body: &str, inserted: &str) {
    let text = format!("{HEAD}fn main() {{\n{body}\n}}\n");
    let shown = open(c, &text);
    assert_ne!(shown, Json::Array(vec![]), "{body}");
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(&text, 0)),
            ("end", position(&text, text.len())),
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
    let offered = c.result("textDocument/codeAction", params);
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
    assert_eq!(written, [inserted], "{body}");
    let next = apply(&text, edits);
    assert_eq!(open(c, &next), Json::Array(vec![]), "{next}");
}

#[test]
fn imported_scalar_alias_payloads_hover_written_type_and_secrecy() {
    let mut c = start();
    let text = quiet(
        &mut c,
        "  match w { WLS::On(ols) => { sout += ols }, WLS::Chain(ocs) => { sout += ocs }, WLS::Pub(opw) => { sout += opw }, WLS::Rec { k, s, p } => { sout += k; sout += s; out += p }, WLS::Off => {} }
  if let WLS::On(ils) = w { sout += ils }
  if let WLS::Rec { k, s, p } = w { sout += k + s; out += p }
  match lw { lib::LWS::On(lls) => { sout += lls }, lib::LWS::Chain(lcs) => { sout += lcs }, lib::LWS::Pub(lpw) => { sout += lpw }, lib::LWS::Off => {} }",
    );
    hovers(
        &mut c,
        &text,
        &[
            ("On(ols)", 3, "variable · lib::SW · secret"),
            ("sout += ols", 8, "variable · lib::SW · secret"),
            ("Chain(ocs)", 6, "variable · lib::SW2 · secret"),
            ("sout += ocs", 8, "variable · lib::SW2 · secret"),
            ("Pub(opw)", 4, "variable · lib::PlainWord"),
            ("sout += opw", 8, "variable · lib::PlainWord"),
            ("k, s, p } =>", 0, "variable · lib::SW · secret"),
            ("k, s, p } =>", 3, "variable · lib::PlainWord · secret"),
            ("k, s, p } =>", 6, "variable · lib::PlainWord"),
            ("sout += k;", 8, "variable · lib::SW · secret"),
            ("sout += s;", 8, "variable · lib::PlainWord · secret"),
            ("out += p }, WLS", 7, "variable · lib::PlainWord"),
            ("On(ils)", 3, "variable · lib::SW · secret"),
            ("k, s, p } =", 0, "variable · lib::SW · secret"),
            ("k + s", 4, "variable · lib::PlainWord · secret"),
            ("On(lls)", 3, "variable · SW · secret"),
            ("sout += lls", 8, "variable · SW · secret"),
            ("Chain(lcs)", 6, "variable · SW2 · secret"),
            ("Pub(lpw)", 4, "variable · PlainWord"),
            ("sout += lpw", 8, "variable · PlainWord"),
        ],
    );
    c.close();
}

#[test]
fn direct_enum_in_enum_payloads_hover_define_and_fill_arms() {
    let mut c = start();
    let text = quiet(
        &mut c,
        "  match o { Outer::Hold(e) => { match e { Inner::Zero => {}, Inner::Val(v) => { v += 1 } } }, Outer::Wrap(md) => { match md { Mode::A => { out += 1 }, Mode::B => {} } }, Outer::Idle => {} }
  if let Outer::Hold(ie) = o { if let Inner::Val(iv) = ie { iv += 1 } }
  if let Outer::Wrap(im) = o { if im == Mode::B { out += 1 } fi im == Mode::B }",
    );
    hovers(
        &mut c,
        &text,
        &[
            ("Hold(e)", 5, "variable · Inner"),
            ("match e {", 6, "variable · Inner"),
            ("Wrap(md)", 5, "variable · Mode"),
            ("match md {", 6, "variable · Mode"),
            ("Hold(ie)", 5, "variable · Inner"),
            ("= ie {", 2, "variable · Inner"),
            ("Wrap(im)", 5, "variable · Mode"),
            ("if im ==", 3, "variable · Mode"),
        ],
    );
    for (from, binding, ty) in [
        (("match e {", 6), "Hold(e)", "enum Inner"),
        (("match md {", 6), "Wrap(md)", "enum Mode"),
        (("= ie {", 2), "Hold(ie)", "enum Inner"),
        (("if im ==", 3), "Wrap(im)", "enum Mode"),
    ] {
        lands(&mut c, "textDocument/definition", &text, from, binding);
        lands(&mut c, "textDocument/typeDefinition", &text, from, ty);
    }
    for (body, inserted) in [
        (
            "  match o { Outer::Hold(e) => { match e {} }, _ => {} }",
            "\nInner::Zero => {},\nInner::Val(_0) => {}\n",
        ),
        (
            "  match o { Outer::Wrap(md) => { match md {} }, _ => {} }",
            "\nMode::A => {},\nMode::B => {}\n",
        ),
        (
            "  if let Outer::Hold(e) = o { match e {} }",
            "\nInner::Zero => {},\nInner::Val(_0) => {}\n",
        ),
        (
            "  if let Outer::Wrap(md) = o { match md {} }",
            "\nMode::A => {},\nMode::B => {}\n",
        ),
    ] {
        arms(&mut c, body, inserted);
    }
    c.close();
}

#[test]
fn tuple_alias_payloads_hover_fields_and_fill_arms() {
    let mut c = start();
    let text = quiet(
        &mut c,
        "  match u { U::Pair(p) => { out += p.0; match p.1 { Mode::A => {}, Mode::B => {} } }, U::Off => {} }
  match su { SU::Secret(sp) => { sout += sp.0; cant sfm(&mut sp.1) }, SU::Off => {} }
  if let U::Pair(ip) = u { out += ip.0 }",
    );
    hovers(
        &mut c,
        &text,
        &[
            ("Pair(p)", 5, "variable · (u32, Mode)"),
            ("p.0;", 0, "variable · (u32, Mode)"),
            ("p.0;", 2, "field · u32"),
            ("match p.1", 6, "variable · (u32, Mode)"),
            ("match p.1", 8, "field · Mode"),
            ("Secret(sp)", 7, "variable · (u32, Mode) · secret"),
            ("sp.0", 0, "variable · (u32, Mode) · secret"),
            ("sp.0", 3, "field · u32 · secret"),
            ("sp.1", 0, "variable · (u32, Mode) · secret"),
            ("sp.1", 3, "field · Mode · secret"),
            ("Pair(ip)", 5, "variable · (u32, Mode)"),
            ("ip.0", 3, "field · u32"),
        ],
    );
    lands(
        &mut c,
        "textDocument/definition",
        &text,
        ("match p.1", 6),
        "Pair(p)",
    );
    for body in [
        "  match u { U::Pair(p) => { match p.1 {} }, _ => {} }",
        "  if let U::Pair(p) = u { match p.1 {} }",
    ] {
        arms(&mut c, body, "\nMode::A => {},\nMode::B => {}\n");
    }
    c.close();
}
