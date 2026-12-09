#![doc = "Indexed struct- and tuple-array field `match`, `if let` and `retag` through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///indexed-field-match-retag/main.rc";
const ARMS: &str = "Add missing match arms";

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
struct Inner { x: u32, tagged: Tagged }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged, n: u32 }
struct Pt { x: u32, y: u32 }
cfgs: [Cfg; 4]
pts: [Pt; 4]
pairs: [(u32, Tagged); 4]
modes: [Mode; 4]
mv: Mode
i: u32
out: u32
";

const VALID: &str = "fn shared(cs: &[Cfg; 4], k: &u32, o: &mut u32) {
  match cs[k].tagged { Tagged::On(v) => { o += v }, Tagged::Off => {} }
  if let Mode::B = cs[k].mode { o += 1 }
}
fn exclusive(cs: &mut [Cfg; 4], k: &u32) {
  retag cs[k].mode : Mode::A -> Mode::B
  if let Tagged::On(v) = cs[k].tagged { v += 1 }
}
fn main() {
  match pts[i].x { 0 => { out += 1 }, _ => { out += 2 } }
  match pairs[i].0 { 0 => { out += 1 }, _ => { out += 2 } }
  match cfgs[i].mode { Mode::A => { out += 1 }, Mode::B => { out += 2 } }
  match cfgs[i].tagged { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }
  match cfgs[i].inner.tagged { Tagged::On(w) => { out += w }, Tagged::Off => {} }
  match pairs[i].1 { Tagged::On(p) => { out += p }, Tagged::Off => {} }
  if let Tagged::On(q) = cfgs[i].tagged { q += 1 }
  retag cfgs[i].tagged : Tagged::Off -> Tagged::On
  retag cfgs[i].inner.tagged : Tagged::Off -> Tagged::On
  retag pairs[i].1 : Tagged::Off -> Tagged::On
  with { let cs: [Cfg; 4] = cfgs } do {
    match cs[i].tagged { Tagged::On(r) => { out += r }, Tagged::Off => {} }
  }
  cant shared(&cfgs, &i, &mut out)
  cant exclusive(&mut cfgs, &i)
}
";

fn open(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].clone()
}

fn fixed(c: &mut Client, body: &str) -> String {
    let text = format!("{HEAD}fn main() {{ {body} }}\n");
    assert_ne!(open(c, &text), Json::Array(vec![]), "{text}");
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
    let next = apply(&text, field(field(field(action, "edit"), "changes"), URI));
    assert_eq!(open(c, &next), Json::Array(vec![]), "{next}");
    next
}

#[test]
fn indexed_field_forms_have_no_diagnostics_and_navigate() {
    let text = format!("{HEAD}{VALID}");
    recant_syntax::parse_checked(&text).unwrap();
    let mut c = Client::start();
    c.initialize();
    assert_eq!(open(&mut c, &text), Json::Array(vec![]));
    for (needle, shift, line, says) in [
        ("match cfgs[i].tagged", 6, 6, "cfgs"),
        ("match cfgs[i].tagged", 14, 4, "tagged"),
        ("match cfgs[i].mode", 14, 4, "mode"),
        ("match cfgs[i].inner.tagged", 20, 3, "tagged"),
        ("if let Tagged::On(q) = cfgs[i].tagged", 31, 4, "tagged"),
        ("retag cfgs[i].tagged", 6, 6, "cfgs"),
        ("retag cfgs[i].tagged", 14, 4, "tagged"),
        ("retag cs[k].mode", 12, 4, "mode"),
        ("match pts[i].x", 13, 5, "x"),
        ("retag cfgs[i].tagged : Tagged::Off", 23, 2, "Tagged"),
    ] {
        let offset = text.find(needle).unwrap() + shift;
        let hover = c
            .result("textDocument/hover", at(URI, &text, offset))
            .encode();
        assert!(hover.contains(says), "{needle}: {hover}");
        let definition = c
            .result("textDocument/definition", at(URI, &text, offset))
            .encode();
        assert!(
            definition.contains(&format!("\"line\":{line}}},\"start\"")),
            "{needle}: {definition}"
        );
    }
    c.close();
}

#[test]
fn indexed_field_matches_offer_missing_arms() {
    let mut c = Client::start();
    c.initialize();
    for (body, arms) in [
        (
            "match cfgs[i].tagged { Tagged::Off => {} }",
            &["Tagged::On(_0) => {}"][..],
        ),
        ("match cfgs[i].mode { Mode::A => {} }", &["Mode::B => {}"]),
        (
            "match cfgs[i].inner.tagged { Tagged::On(v) => { out += v } }",
            &["Tagged::Off => {}"],
        ),
        (
            "match pairs[i].1 { Tagged::Off => {} }",
            &["Tagged::On(_0) => {}"],
        ),
        ("match modes[i] { Mode::B => {} }", &["Mode::A => {}"]),
        ("match mv { Mode::A => {} }", &["Mode::B => {}"]),
    ] {
        let next = fixed(&mut c, body);
        for arm in arms {
            assert!(next.contains(arm), "{body}: {next}");
        }
    }
    c.close();
}

#[test]
fn invalid_indexed_field_forms_report_clean_diagnostics() {
    let mut c = Client::start();
    c.initialize();
    let extra = "struct Sec { secret mode: Mode, n: u32 }\nsecs: [Sec; 4]\nfn ro(cs: &[Cfg; 4], k: &u32) { retag cs[k].mode : Mode::A -> Mode::B }\n";
    for (body, code, says) in [
        (
            "match cfgs[i].inner { Mode::A => {}, Mode::B => {} }",
            "R-WF-030",
            "match requires an enum element",
        ),
        (
            "retag pts[i].x : Mode::A -> Mode::B",
            "R-WF-030",
            "retag requires an enum element",
        ),
        (
            "retag cfgs[i].inner : Mode::A -> Mode::B",
            "R-WF-030",
            "retag requires an enum variable",
        ),
        (
            "match secs[i].mode { Mode::A => {}, Mode::B => {} }",
            "R-SEC-001",
            "secret `secs.mode.tag`",
        ),
        (
            "retag secs[i].mode : Mode::A -> Mode::B",
            "R-SEC-001",
            "secret `secs.mode.tag`",
        ),
        (
            "match cfgs[i].tagged { Tagged::On(v) => { i += 1 }, Tagged::Off => {} }",
            "R-WF-004",
            "must not change its array index",
        ),
        (
            "match cfgs[i].tagged { Tagged::On(v) => { cfgs[i].n += v }, Tagged::Off => {} }",
            "R-CHG-010",
            "must not access the matched array",
        ),
        (
            "with { let cs: [Cfg; 4] = cfgs } do { retag cs[i].tagged : Tagged::Off -> Tagged::On }",
            "R-WF-028",
            "writes local `cs.tagged.tag`",
        ),
        ("cant ro(&cfgs, &i)", "R-CHG-009", "shared array borrow"),
    ] {
        let text = format!("{HEAD}{extra}fn main() {{ {body} }}\n");
        let found = open(&mut c, &text).encode();
        assert!(found.contains(code), "{body}: {found}");
        assert!(found.contains(says), "{body}: {found}");
        assert!(
            !found.contains('$') && !found.contains("__"),
            "{body}: {found}"
        );
    }
    c.close();
}
