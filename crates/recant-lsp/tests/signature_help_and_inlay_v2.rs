#![doc = "Signature help for aliased imported turbofish, parenthesized comparisons and receiver stripping, and inlay hints on indexed receivers, over stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const LIB: &str = r#"edition "2027"
/// A tagged choice.
enum Choice<const N: u32, const M: u32> { Empty, Full }
/// A ring of `N` words.
struct Ring<const N: u32, const M: u32> { head: u32, buf: [u32; N] }
/// Fold `N` into `a`.
const fn fold<const N: u32, const M: u32>(a: u32) -> u32 { a + N + M }
/// Add `N` then `M`.
fn add_n<const N: u32, const M: u32>(dst: &mut u32) { dst += N + M }
"#;

const SOURCE: &str = r#"edition "2027"
import "lib.rc" as t
struct P { x: u32 }
struct S { pts: [P; 2] }
/// A local choice.
enum Choice<const N: u32, const M: u32> { Empty, Full }
total: u32
out: u32
i: u32
p: P
s: S
pts: [P; 2]
const fn g<const N: u32>(a: u32) -> u32 { a + N }
const Q: P = P { x: 1 }
impl P {
  fn bump(&mut self) { self.x += 1 }
  fn peek(&self, dst: &mut u32) { dst += self.x }
  fn spaced(&mut  self, dst: &mut u32) { dst += self.x }
  fn own(self, dst: &mut u32) { dst += 1 }
  fn free(dst: &mut u32, k: &u32) { dst += k }
  const fn k(a: u32) -> u32 { a }
  const fn me(self, a: u32) -> u32 { a + self.x }
  const fn ms(mut self, a: u32) -> u32 { a + self.x }
}
/// Add both and `k`.
fn f<const N: u32, const M: u32>(x: &mut u32, k: &u32) { x += N + M + k }
fn main() {
  cant pts[i].peek(&mut out)
  cant s.pts[i].peek(&mut out)
  cant p.peek(&mut out)
  cant t::add_n::<1, 2>(&mut total)
}
"#;

const TAIL: &str = "  cant t::add_n::<1, 2>(&mut total)\n";
const GENERICS: [&str; 2] = ["const N: u32", "const M: u32"];

struct Session {
    client: Client,
    uri: String,
    dir: std::path::PathBuf,
}

impl Session {
    fn start(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-1754/{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rc"), LIB).unwrap();
        let uri = format!("file://{}", dir.join("main.rc").display());
        let mut client = Client::start();
        client.initialize();
        client.open(&uri, SOURCE);
        Self { client, uri, dir }
    }

    fn help(&mut self, typed: &str) -> Json {
        let probe = format!("  {typed}");
        let text = SOURCE.replacen(TAIL, &format!("{probe}\n{TAIL}"), 1);
        let offset = text.find(&probe).unwrap() + probe.len();
        self.client.open(&self.uri, &text);
        self.client
            .result("textDocument/signatureHelp", at(&self.uri, &text, offset))
    }

    fn hints(&mut self, text: &str) -> Vec<(usize, String)> {
        self.client.open(&self.uri, text);
        let mut params = doc(&self.uri);
        put(
            &mut params,
            "range",
            object([
                ("start", position(text, 0)),
                ("end", position(text, text.len())),
            ]),
        );
        self.client
            .result("textDocument/inlayHint", params)
            .array()
            .unwrap()
            .iter()
            .map(|hint| {
                (
                    byte(text, field(hint, "position")),
                    field(hint, "label").str().unwrap().to_owned(),
                )
            })
            .filter(|(_, label)| label.ends_with(':'))
            .collect()
    }

    fn diagnostics(&mut self) -> usize {
        self.client
            .result("textDocument/documentSymbol", doc(&self.uri));
        self.client.diagnostics[&self.uri].array().unwrap().len()
    }

    fn finish(mut self) {
        self.client.close();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

fn documentation(help: &Json) -> Option<String> {
    let signature = &field(help, "signatures").array().unwrap()[0];
    let documentation = signature.get("documentation")?;
    assert_eq!(field(documentation, "kind").str(), Some("markdown"));
    Some(field(documentation, "value").str().unwrap().to_owned())
}

fn labels(help: &Json) -> (String, Vec<String>, usize) {
    assert_ne!(help, &Json::Null);
    let signature = &field(help, "signatures").array().unwrap()[0];
    (
        field(signature, "label").str().unwrap().to_owned(),
        field(signature, "parameters")
            .array()
            .unwrap()
            .iter()
            .map(|p| field(p, "label").str().unwrap().to_owned())
            .collect(),
        field(help, "activeParameter").integer().unwrap(),
    )
}

#[test]
fn the_fixture_is_clean() {
    let mut s = Session::start("clean");
    assert_eq!(s.diagnostics(), 0);
    s.finish();
}

#[test]
fn aliased_imported_turbofish_resolves_every_declaration_kind() {
    let mut s = Session::start("alias");
    for (typed, label, comment) in [
        (
            "let c = t::Choice::<",
            "enum Choice<const N: u32, const M: u32>",
            "A tagged choice.",
        ),
        (
            "let r = t::Ring::<",
            "struct Ring<const N: u32, const M: u32>",
            "A ring of `N` words.",
        ),
        (
            "cant t::add_n::<",
            "fn add_n<const N: u32, const M: u32>(dst: &mut u32)",
            "Add `N` then `M`.",
        ),
        (
            "let v = t::fold::<",
            "const fn fold<const N: u32, const M: u32>(a: u32) -> u32",
            "Fold `N` into `a`.",
        ),
    ] {
        for (suffix, active) in [("", 0), ("1, ", 1), ("1, 2, ", 1)] {
            let help = s.help(&format!("{typed}{suffix}"));
            let (shown, params, at) = labels(&help);
            assert_eq!(shown, label, "{typed}{suffix}");
            assert_eq!(params, GENERICS, "{typed}{suffix}");
            assert_eq!(at, active, "{typed}{suffix}");
            assert_eq!(documentation(&help).as_deref(), Some(comment), "{typed}");
        }
    }
    s.finish();
}

#[test]
fn aliased_turbofish_prefers_the_module_over_a_same_named_local() {
    let mut s = Session::start("shadow");
    let local = s.help("let c = Choice::<");
    assert_eq!(documentation(&local).as_deref(), Some("A local choice."));
    let imported = s.help("let c = t::Choice::<");
    assert_eq!(
        documentation(&imported).as_deref(),
        Some("A tagged choice.")
    );
    s.finish();
}

#[test]
fn dotted_long_and_unknown_paths_have_no_turbofish_help() {
    let mut s = Session::start("reject");
    for typed in [
        "let c = p.Choice::<",
        "let c = a::b::Choice::<",
        "let c = t::t::Choice::<",
        "let c = unknown::Choice::<",
        "let c = unknown::Ring::<1, ",
        "let c = t::Missing::<",
    ] {
        assert_eq!(s.help(typed), Json::Null, "{typed}");
    }
    s.finish();
}

#[test]
fn parenthesized_comparisons_and_shifts_stay_inside_the_turbofish() {
    let mut s = Session::start("parens");
    for (typed, active) in [
        ("cant f::<(2 > 1)", 0),
        ("cant f::<(2 > 1), ", 1),
        ("cant f::<(1 >> 1), ", 1),
        ("cant f::<(1 >> 1) + (4 > 3), ", 1),
        ("cant f::<[2 > 1][0], ", 1),
        ("cant f::<g::<1>, ", 1),
        ("cant f::<g::<(2 > 1)>, ", 1),
        ("cant f::<1, g::<", 0),
        ("cant f::<1, (3 > 2", 1),
    ] {
        let (label, params, at) = labels(&s.help(typed));
        let nested = typed.ends_with("g::<");
        assert_eq!(label.starts_with("const fn g<"), nested, "{typed}");
        assert_eq!(params.len(), if nested { 1 } else { 2 }, "{typed}");
        assert_eq!(at, active, "{typed}");
    }
    for (typed, active) in [
        ("let c = Choice::<(2 > 1)", 0),
        ("let c = Choice::<(2 > 1), ", 1),
        ("let c = t::Choice::<(2 >> 1), ", 1),
    ] {
        let (label, params, at) = labels(&s.help(typed));
        assert_eq!(label, "enum Choice<const N: u32, const M: u32>", "{typed}");
        assert_eq!(params, GENERICS, "{typed}");
        assert_eq!(at, active, "{typed}");
    }
    s.finish();
}

#[test]
fn a_closed_turbofish_hands_over_to_the_value_parameters() {
    let mut s = Session::start("handover");
    for (typed, active) in [
        ("cant f::<(2 > 1), 3>(", 0),
        ("cant f::<(2 > 1), 3>(&mut total, ", 1),
        ("cant f::<(1 >> 1), (4 > 3)>(&mut total, ", 1),
        ("cant f:: <1, 2>(&mut total, ", 1),
    ] {
        let help = s.help(typed);
        let (label, params, at) = labels(&help);
        assert_eq!(
            label,
            "fn f<const N: u32, const M: u32>(x: &mut u32, k: &u32)"
        );
        assert_eq!(params, ["x: &mut u32", "k: &u32"], "{typed}");
        assert_eq!(at, active, "{typed}");
        assert_eq!(documentation(&help).as_deref(), Some("Add both and `k`."));
    }
    let (label, params, at) = labels(&s.help("cant t::add_n::<(2 > 1), 3>("));
    assert!(label.starts_with("fn add_n<"), "{label}");
    assert_eq!(params, ["dst: &mut u32"]);
    assert_eq!(at, 0);
    s.finish();
}

#[test]
fn whitespace_before_the_angle_keeps_turbofish_help() {
    let mut s = Session::start("space");
    for (typed, active) in [
        ("cant f:: <", 0),
        ("cant f:: <1, ", 1),
        ("cant f::\t<(2 > 1), ", 1),
        ("cant t::add_n:: <1, ", 1),
    ] {
        let (_, params, at) = labels(&s.help(typed));
        assert_eq!(params, GENERICS, "{typed}");
        assert_eq!(at, active, "{typed}");
    }
    s.finish();
}

#[test]
fn plain_comparisons_never_open_turbofish_help() {
    let mut s = Session::start("compare");
    for typed in [
        "if total < ",
        "if total < out, ",
        "if total <",
        "if f < ",
        "if total << ",
        "if t::add_n < ",
    ] {
        assert_eq!(s.help(typed), Json::Null, "{typed}");
    }
    let remark = format!("cant p.peek(&mut out) {} f::<1, ", "/".repeat(2));
    assert_eq!(s.help(&remark), Json::Null);
    let (label, params, _) = labels(&s.help("cant p.peek(\"f::<\", "));
    assert_eq!(label, "fn peek(dst: &mut u32)");
    assert_eq!(params, ["dst: &mut u32"]);
    s.finish();
}

#[test]
fn dotted_calls_strip_only_a_real_receiver() {
    let mut s = Session::start("receiver");
    for (typed, label, params) in [
        ("cant p.bump(", "fn bump()", vec![]),
        (
            "cant p.peek(",
            "fn peek(dst: &mut u32)",
            vec!["dst: &mut u32"],
        ),
        (
            "cant p.spaced(",
            "fn spaced(dst: &mut u32)",
            vec!["dst: &mut u32"],
        ),
        (
            "cant p.own(",
            "fn own(dst: &mut u32)",
            vec!["dst: &mut u32"],
        ),
        (
            "cant pts[i].peek(",
            "fn peek(dst: &mut u32)",
            vec!["dst: &mut u32"],
        ),
        (
            "cant s.pts[i].peek(",
            "fn peek(dst: &mut u32)",
            vec!["dst: &mut u32"],
        ),
        (
            "let v = Q.me(",
            "const fn me(a: u32) -> u32",
            vec!["a: u32"],
        ),
        (
            "let v = Q.ms(",
            "const fn ms(a: u32) -> u32",
            vec!["a: u32"],
        ),
    ] {
        let (shown, listed, at) = labels(&s.help(typed));
        assert_eq!(shown, label, "{typed}");
        assert_eq!(listed, params, "{typed}");
        assert_eq!(at, 0, "{typed}");
    }
    for (typed, label, params, active) in [
        (
            "cant P::free(",
            "fn free(dst: &mut u32, k: &u32)",
            ["dst: &mut u32", "k: &u32"].as_slice(),
            0,
        ),
        (
            "cant P::free(&mut out, ",
            "fn free(dst: &mut u32, k: &u32)",
            ["dst: &mut u32", "k: &u32"].as_slice(),
            1,
        ),
        (
            "let v = P::k(",
            "const fn k(a: u32) -> u32",
            ["a: u32"].as_slice(),
            0,
        ),
        (
            "cant P::peek(",
            "fn peek(&self, dst: &mut u32)",
            ["&self", "dst: &mut u32"].as_slice(),
            0,
        ),
    ] {
        let (shown, listed, at) = labels(&s.help(typed));
        assert_eq!(shown, label, "{typed}");
        assert_eq!(listed, params, "{typed}");
        assert_eq!(at, active, "{typed}");
    }
    for typed in ["cant p.free(", "cant p.free(&mut out, ", "let v = Q.k("] {
        assert_eq!(s.help(typed), Json::Null, "{typed}");
    }
    s.finish();
}

#[test]
fn indexed_receivers_show_parameter_hints() {
    let mut s = Session::start("hints");
    let shown = s.hints(SOURCE);
    for call in [
        "cant pts[i].peek(",
        "cant s.pts[i].peek(",
        "cant p.peek(",
        "cant t::add_n::<1, 2>(",
    ] {
        let offset = SOURCE.find(call).unwrap() + call.len();
        assert!(
            shown.contains(&(offset, "dst:".to_owned())),
            "{call}: {shown:?}"
        );
    }
    assert_eq!(shown.len(), 4, "{shown:?}");
    assert_eq!(s.diagnostics(), 0);
    let matching = SOURCE.replace(
        "fn peek(&self, dst: &mut u32) { dst +=",
        "fn peek(&self, out: &mut u32) { out +=",
    );
    let shown = s.hints(&matching);
    assert_eq!(shown.len(), 1, "{shown:?}");
    s.finish();
}

#[test]
fn multi_dimensional_receivers_are_rejected_without_hints_or_panics() {
    let mut s = Session::start("grid");
    let globals = "pts: [P; 2]\n";
    let fields = "struct S { pts: [P; 2] }\n";
    for call in [
        "cant grid[0][1].peek(&mut out)",
        "cant s.grid[0][1].peek(&mut out)",
        "cant grid[i][i].bump()",
        "cant grid[0][1][0].peek::<4>(&mut out)",
    ] {
        let text = SOURCE
            .replacen(globals, &format!("{globals}grid: [[P; 2]; 2]\n"), 1)
            .replacen(fields, "struct S { pts: [P; 2], grid: [[P; 2]; 2] }\n", 1)
            .replacen(TAIL, &format!("  {call}\n{TAIL}"), 1);
        assert_ne!(text, SOURCE);
        let shown = s.hints(&text);
        assert!(shown.iter().all(|(_, label)| label == "dst:"), "{shown:?}");
        assert_ne!(s.diagnostics(), 0, "{call}");
    }
    for typed in ["cant grid[0][1].peek(", "cant s.grid[0][1].peek("] {
        s.help(typed);
    }
    s.finish();
}

#[test]
fn malformed_input_answers_without_panicking() {
    let mut s = Session::start("malformed");
    for (typed, active) in [
        ("let c = t::Choice::<", Some(0)),
        ("cant f::<((1 > 0", Some(0)),
        ("cant f::<(1 > 0))), ", None),
        ("cant f::<1, ]}>", None),
        ("]]].foo(", None),
        ("cant ]]].peek(&mut out", None),
        ("let c = a::b::c::<", None),
        ("::<", None),
        ("t::<", None),
        ("cant f::<\"1 > 0", None),
        (">>>> f::<", Some(0)),
    ] {
        let help = s.help(typed);
        match active {
            Some(active) => assert_eq!(labels(&help).2, active, "{typed}"),
            None => assert_eq!(help, Json::Null, "{typed}"),
        }
    }
    for body in [
        "]]].foo(&mut out)",
        "cant ]]].foo(&mut out)",
        "cant ].peek(&mut out)",
        "cant pts[i]].peek(&mut out)",
        "cant t::Choice::<",
    ] {
        let text = SOURCE.replacen(TAIL, &format!("  {body}\n{TAIL}"), 1);
        s.hints(&text);
        let leading = format!("{body}\n{SOURCE}");
        s.hints(&leading);
    }
    s.finish();
}
