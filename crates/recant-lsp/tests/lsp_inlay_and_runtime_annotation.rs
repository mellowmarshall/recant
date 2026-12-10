#![doc = "Inlay type hints on runtime payload bindings and inferred locals, and the runtime `let`/`local` type-annotation action, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///inlay-runtime-annotation/main.rc";
const LIB_URI: &str = "file:///inlay-runtime-annotation/lib.rc";
const ANNOTATE: &str = "Add explicit type annotation";

const LIB: &str = "edition \"2027\"
type SW = secret u32
enum Mode { X, Y }
struct Inner { k: u32 }
struct Point { x: u32, y: u32 }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
type PB = (u32, bool)
struct Inner { k: u32, mode: Mode }
enum Outer { Idle, Wrap(Inner), Sub(Mode) }
enum Tri { Off, Wrap(u32), In(Inner), Pair(PB), Neg(i8), Big(u64), Flag(bool), Imp(lib::Mode), Lp(lib::Inner), Rec { a: u32, b: Inner, c: u8 } }
enum W { Off, On(lib::SW) }
struct Cfg { mode: Mode, tri: Tri }
t: Tri
o: Outer
w: W
cfgs: [Cfg; 4]
i: u32
x: u32
mv: Mode
lm: lib::Mode
sx: secret u32
smv: secret Mode
out: u32
const fn twice(n: u32) -> u32 {
  let d = n * 2
  d
}
";

const PATTERNS: &str = "fn main() {
  match t { Tri::Wrap(v) => { out += v }, Tri::In(q) => { out += q.k }, Tri::Pair(p) => { out += p.0 }, Tri::Neg(n) => {}, Tri::Big(bg) => {}, Tri::Flag(fl) => {}, Tri::Imp(md) => {}, Tri::Lp(li) => {}, Tri::Rec { a, b, .. } => { out += a }, Tri::Off => {}, _ => {} }
  match o { Outer::Wrap(inner) => { match inner.mode { Mode::A => {}, Mode::B => {} } }, Outer::Sub(sm) => {}, Outer::Idle => {} }
  match w { W::On(s) => {}, W::Off => {} }
  if let Tri::In(io) = t { out += io.k }
  if let Tri::In(ic) = cfgs[i].tri { out += ic.k }
  match cfgs[i].tri { Tri::Wrap(cv) => { out += cv }, _ => {} }
  match i { 0 => {}, 1..=3 => {}, _ => {} }
}
";

const LOCALS: &str = "fn main() {
  with { let e = mv; let cm = cfgs[i].mode; let im = lm; let s = x + 1; let bb = x == 0; let xx = x; let ann: u32 = x; let em: Mode = mv; let secret sv = sx; let secret sm = smv } do { out += 1 }
  match o { Outer::Wrap(oi) => { with { let om = oi.mode } do { out += 1 } }, _ => {} }
  local lx = x { out += lx } delocal lx = x
  local secret ls = sx { skip } delocal ls = sx
  local la: u32 = x { out += la } delocal la = x
}
";

const LEGACY: &str =
    "u32 a\nu32 out\nprocedure main\n  local u = a + 1 do out += 1 delocal u = a + 1\n";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c
}

fn quiet(c: &mut Client, text: &str) {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{text}");
}

fn after(text: &str, needle: &str) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle}")) + needle.len()
}

fn types(c: &mut Client, text: &str, from: &str) -> Vec<(usize, String)> {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, 0)),
            ("end", position(text, text.len())),
        ]),
    );
    let hints = c.result("textDocument/inlayHint", params);
    let body = text.find(from).unwrap();
    let mut found: Vec<_> = hints
        .array()
        .unwrap()
        .iter()
        .filter(|h| field(h, "kind").integer::<u8>() == Some(1))
        .map(|h| {
            let label = field(h, "label").str().unwrap().to_owned();
            assert!(!label.contains('$') && !label.contains("__"), "{label}");
            (byte(text, field(h, "position")), label)
        })
        .filter(|(at, _)| *at > body)
        .collect();
    found.sort();
    found
}

fn expect(text: &str, cases: &[(&str, &str)]) -> Vec<(usize, String)> {
    let mut wanted: Vec<_> = cases
        .iter()
        .map(|(needle, ty)| (after(text, needle), format!(": {ty}")))
        .collect();
    wanted.sort();
    wanted
}

fn actions(c: &mut Client, text: &str, offset: usize) -> Vec<String> {
    let mut params = at(URI, text, offset);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, offset)),
            ("end", position(text, offset)),
        ]),
    );
    put(
        &mut params,
        "context",
        object([("diagnostics", Json::Array(vec![]))]),
    );
    let found = c.result("textDocument/codeAction", params);
    found
        .array()
        .unwrap()
        .iter()
        .filter(|a| field(a, "title").str() == Some(ANNOTATE))
        .map(|a| apply(text, field(field(field(a, "edit"), "changes"), URI)))
        .collect()
}

#[test]
fn runtime_payload_bindings_show_their_types() {
    let mut c = start();
    let text = format!("{HEAD}{PATTERNS}");
    quiet(&mut c, &text);
    let wanted = expect(
        &text,
        &[
            ("Tri::Wrap(v", "u32"),
            ("Tri::In(q", "Inner"),
            ("Tri::Pair(p", "(u32, bool)"),
            ("Tri::Neg(n", "i8"),
            ("Tri::Big(bg", "u64"),
            ("Tri::Flag(fl", "bool"),
            ("Tri::Imp(md", "lib::Mode"),
            ("Tri::Lp(li", "lib::Inner"),
            ("Tri::Rec { a", "u32"),
            ("Tri::Rec { a, b", "Inner"),
            ("Outer::Wrap(inner", "Inner"),
            ("Outer::Sub(sm", "Mode"),
            ("W::On(s", "lib::SW"),
            ("if let Tri::In(io", "Inner"),
            ("if let Tri::In(ic", "Inner"),
            ("Tri::Wrap(cv", "u32"),
        ],
    );
    assert_eq!(types(&mut c, &text, "fn main"), wanted);
}

#[test]
fn inferred_runtime_locals_show_their_types() {
    let mut c = start();
    let text = format!("{HEAD}{LOCALS}");
    quiet(&mut c, &text);
    let wanted = expect(
        &text,
        &[
            ("let e", "Mode"),
            ("let cm", "Mode"),
            ("let im", "lib::Mode"),
            ("let s", "u32"),
            ("let bb", "bool"),
            ("let xx", "u32"),
            ("let secret sv", "u32"),
            ("let secret sm", "Mode"),
            ("Outer::Wrap(oi", "Inner"),
            ("let om", "Mode"),
            ("local lx", "u32"),
            ("local secret ls", "u32"),
        ],
    );
    assert_eq!(types(&mut c, &text, "fn main"), wanted);
    c.open(URI, LEGACY);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics[URI], Json::Array(vec![]));
    assert_eq!(types(&mut c, LEGACY, "procedure main"), vec![]);
}

#[test]
fn runtime_let_and_local_offer_a_valid_annotation() {
    let mut c = start();
    let text = format!("{HEAD}{LOCALS}");
    quiet(&mut c, &text);
    for (needle, written) in [
        ("let e", "let e: Mode = mv;"),
        ("let cm", "let cm: Mode = cfgs[i].mode;"),
        ("let im", "let im: lib::Mode = lm;"),
        ("let s", "let s: u32 = x + 1;"),
        ("let bb", "let bb: bool = x == 0;"),
        ("let xx", "let xx: u32 = x;"),
        ("let secret sv", "let secret sv: u32 = sx;"),
        ("let secret sm", "let secret sm: Mode = smv }"),
        ("let om", "let om: Mode = oi.mode }"),
        ("local lx", "local lx: u32 = x {"),
        ("local secret ls", "local secret ls: u32 = sx {"),
    ] {
        let found = actions(&mut c, &text, after(&text, needle) - 1);
        let [edited] = &found[..] else {
            panic!("{needle}: {found:?}");
        };
        assert!(edited.contains(written), "{needle}: {edited}");
        c.open(URI, edited);
        c.result("textDocument/documentSymbol", doc(URI));
        assert_eq!(c.diagnostics[URI], Json::Array(vec![]), "{edited}");
        c.open(URI, &text);
    }
    for (needle, shift) in [
        ("let ann", 5),
        ("let em", 5),
        ("local la", 7),
        ("let e = ", 7),
        ("let xx = x;", 9),
    ] {
        let offset = text.find(needle).unwrap() + shift;
        assert_eq!(
            actions(&mut c, &text, offset),
            Vec::<String>::new(),
            "{needle}"
        );
    }
    let fixed = actions(&mut c, &text, after(&text, "let d"));
    let [edited] = &fixed[..] else {
        panic!("const fn: {fixed:?}");
    };
    assert!(edited.contains("let d: u32 = n * 2"), "{edited}");
    c.open(URI, LEGACY);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(
        actions(&mut c, LEGACY, after(LEGACY, "local u")),
        Vec::<String>::new()
    );
}
