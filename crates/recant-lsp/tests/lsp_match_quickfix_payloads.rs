#![doc = "Match quickfixes and navigation on imported enum fields, inferred locals and payload bindings through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///match-quickfix-payloads/main.rc";
const LIB_URI: &str = "file:///match-quickfix-payloads/lib.rc";
const MID_URI: &str = "file:///match-quickfix-payloads/mid.rc";
const ARMS: &str = "Add missing match arms";
const WILDCARD: &str = "Add wildcard match arm";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
enum Tagged { Off, On(u32) }
enum Shape { Dot, Wide { w: u32, h: u32 } }
struct Inner { a: u32, mode: Mode }
struct LCfg { mode: Mode, inner: Inner, tagged: Tagged, shape: Shape }
struct Outer { inner: Inner, mode: Mode }
enum Deep { None, Wrap(Outer) }
";

const MID: &str = "edition \"2027\"
import \"lib.rc\"
struct MCfg { cfg: LCfg, mode: Mode }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
enum Tagged { Off, On(u32) }
enum Shape { Dot, Wide { w: u32, h: u32 } }
struct Inner { a: u32, mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged }
struct Outer { inner: Inner, mode: Mode }
enum Deep { None, Wrap(Outer) }
enum Boxed { None, Box { inner: Inner } }
enum Pair { None, Two(u32, Inner) }
enum Session { Closed, Open { key: secret u32, nonce: u32 } }
type M = lib::Mode
struct AC { md: M }
ls: lib::LCfg
lib_cfgs: [lib::LCfg; 4]
lib_pairs: [(u32, lib::Mode); 4]
lp: (u32, lib::Mode)
cfgs: [Cfg; 4]
modes: [Mode; 4]
d: Deep
ds: [Deep; 4]
ld: lib::Deep
bx: Boxed
pr: Pair
se: Session
sh: Shape
t: Tagged
am: M
ac: AC
i: u32
out: u32
";

const VALID: &str = "fn main() {
  match d { Deep::Wrap(o) if o.inner.a == 1 => { out += o.inner.a }, Deep::Wrap(g) => { out += g.inner.a }, Deep::None => {} }
  match ds[i] { Deep::Wrap(p) => { p.inner.a += 1; match p.mode { Mode::A => {}, Mode::B => {} } }, Deep::None => {} }
  if let Deep::Wrap(q) = d { q.inner.a += 1 }
  if let Deep::Wrap(r) = ds[i] { r.inner.a += 1; match r.mode { Mode::A => {}, Mode::B => {} } }
  match bx { Boxed::Box { inner } => { inner.a += 1 }, Boxed::None => {} }
  match ld { lib::Deep::Wrap(s) => { s.inner.a += 1; match s.mode { lib::Mode::A => {}, lib::Mode::B => {} } }, lib::Deep::None => {} }
  match t { Tagged::On(v) => { out += v }, Tagged::Off => {} }
  if let Tagged::On(vv) = t { out += vv }
  match sh { Shape::Wide { w, h } => { out += w; out += h }, Shape::Dot => {} }
  match pr { Pair::Two(n, k) => { k.a += n }, Pair::None => {} }
  match se { Session::Open { key, nonce } => { nonce += 1 }, Session::Closed => {} }
}
";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c.open(MID_URI, MID);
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

fn fixed(c: &mut Client, text: &str, title: &str, inserted: &str) {
    assert_ne!(open(c, text), Json::Array(vec![]), "{text}");
    let offered = offered(c, text);
    let action = offered
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(title))
        .unwrap_or_else(|| panic!("{text}\n{offered:?}"));
    let edits = field(field(field(action, "edit"), "changes"), URI);
    let written: Vec<_> = edits
        .array()
        .unwrap()
        .iter()
        .map(|edit| field(edit, "newText").str().unwrap())
        .collect();
    assert_eq!(written, [inserted], "{text}");
    let next = apply(text, edits);
    assert_eq!(open(c, &next), Json::Array(vec![]), "{next}");
}

fn arms(c: &mut Client, head: &str, body: &str, arm: &str) {
    let text = format!("{head}fn main() {{ {body} }}\n");
    fixed(c, &text, ARMS, &format!(",\n{arm}\n"));
}

fn silent(c: &mut Client, head: &str, body: &str, title: &str) {
    let text = format!("{head}fn main() {{ {body} }}\n");
    open(c, &text);
    let offered = offered(c, &text).encode();
    assert!(!offered.contains(title), "{body}: {offered}");
}

fn line(text: &str, needle: &str) -> usize {
    text[..text.find(needle).unwrap()].matches('\n').count()
}

#[test]
fn imported_enum_fields_offer_qualified_arms() {
    let mut c = start();
    for (body, arm) in [
        ("match ls.mode { lib::Mode::A => {} }", "lib::Mode::B => {}"),
        (
            "match lib_cfgs[i].mode { lib::Mode::A => {} }",
            "lib::Mode::B => {}",
        ),
        (
            "match lib_cfgs[i].inner.mode { lib::Mode::A => {} }",
            "lib::Mode::B => {}",
        ),
        (
            "match ls.inner.mode { lib::Mode::B => {} }",
            "lib::Mode::A => {}",
        ),
        (
            "match lib_cfgs[i].tagged { lib::Tagged::Off => {} }",
            "lib::Tagged::On(_0) => {}",
        ),
        (
            "match ls.tagged { lib::Tagged::On(v) => { out += v } }",
            "lib::Tagged::Off => {}",
        ),
        (
            "match lib_cfgs[i].shape { lib::Shape::Dot => {} }",
            "lib::Shape::Wide { w, h } => {}",
        ),
        (
            "match lib_pairs[i].1 { lib::Mode::A => {} }",
            "lib::Mode::B => {}",
        ),
        ("match lp.1 { lib::Mode::A => {} }", "lib::Mode::B => {}"),
        ("match am { M::A => {} }", "M::B => {}"),
        ("match am { lib::Mode::A => {} }", "M::B => {}"),
        ("match ac.md { M::A => {} }", "M::B => {}"),
        ("match cfgs[i].mode { Mode::A => {} }", "Mode::B => {}"),
        ("match t { Tagged::Off => {} }", "Tagged::On(_0) => {}"),
    ] {
        arms(&mut c, HEAD, body, arm);
    }
    c.close();
}

#[test]
fn import_forms_spell_the_arm_prefix() {
    let mut c = start();
    let aliased =
        "edition \"2027\"\nimport \"lib.rc\" as lm\nls: lm::LCfg\nxs: [lm::LCfg; 4]\ni: u32\n";
    let plain = "edition \"2027\"\nimport \"lib.rc\"\nls: LCfg\nxs: [LCfg; 4]\ni: u32\n";
    let through =
        "edition \"2027\"\nimport \"mid.rc\" as mid\nmc: mid::MCfg\nxs: [mid::MCfg; 4]\ni: u32\n";
    let reexported = "edition \"2027\"\nimport \"mid.rc\"\nmc: MCfg\nxs: [MCfg; 4]\ni: u32\n";
    for (head, body, arm) in [
        (
            aliased,
            "match ls.mode { lm::Mode::A => {} }",
            "lm::Mode::B => {}",
        ),
        (
            aliased,
            "match xs[i].tagged { lm::Tagged::Off => {} }",
            "lm::Tagged::On(_0) => {}",
        ),
        (
            aliased,
            "with { let e = xs[i].mode } do { match e { lm::Mode::A => {} } }",
            "lm::Mode::B => {}",
        ),
        (plain, "match ls.mode { Mode::A => {} }", "Mode::B => {}"),
        (
            plain,
            "match xs[i].shape { Shape::Dot => {} }",
            "Shape::Wide { w, h } => {}",
        ),
        (
            plain,
            "with { let e = xs[i].mode } do { match e { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            through,
            "match mc.mode { mid::Mode::A => {} }",
            "mid::Mode::B => {}",
        ),
        (
            through,
            "match mc.cfg.mode { mid::Mode::A => {} }",
            "mid::Mode::B => {}",
        ),
        (
            through,
            "match xs[i].cfg.tagged { mid::Tagged::Off => {} }",
            "mid::Tagged::On(_0) => {}",
        ),
        (
            reexported,
            "match mc.cfg.mode { Mode::A => {} }",
            "Mode::B => {}",
        ),
        (
            reexported,
            "match xs[i].cfg.tagged { Tagged::Off => {} }",
            "Tagged::On(_0) => {}",
        ),
    ] {
        arms(&mut c, head, body, arm);
    }
    c.close();
}

#[test]
fn inferred_with_locals_offer_missing_arms() {
    let mut c = start();
    for (body, arm) in [
        (
            "with { let e = modes[i] } do { match e { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "with { let e = cfgs[i].mode } do { match e { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "with { let e = cfgs[i].inner.mode } do { match e { Mode::B => {} } }",
            "Mode::A => {}",
        ),
        (
            "with { let e = lib_cfgs[i].mode } do { match e { lib::Mode::A => {} } }",
            "lib::Mode::B => {}",
        ),
        (
            "with { let e = ls.inner.mode } do { match e { lib::Mode::A => {} } }",
            "lib::Mode::B => {}",
        ),
        (
            "with { let e = lib_pairs[i].1 } do { match e { lib::Mode::A => {} } }",
            "lib::Mode::B => {}",
        ),
    ] {
        arms(&mut c, HEAD, body, arm);
    }
    c.close();
}

#[test]
fn payload_bindings_hover_and_define() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    assert_eq!(open(&mut c, &text), Json::Array(vec![]));
    let inner = (URI, line(HEAD, "struct Outer"));
    let a = (URI, line(HEAD, "struct Inner"));
    let lib_inner = (LIB_URI, line(LIB, "struct Outer"));
    let lib_a = (LIB_URI, line(LIB, "struct Inner"));
    let here = |needle: &str| (URI, line(&text, needle));
    for (needle, shift, says, target) in [
        (
            "Deep::Wrap(o) if",
            11,
            "variable · Outer",
            here("Deep::Wrap(o)"),
        ),
        (
            "if o.inner.a == 1",
            3,
            "variable · Outer",
            here("Deep::Wrap(o)"),
        ),
        ("if o.inner.a == 1", 5, "field · Inner", inner),
        ("if o.inner.a == 1", 11, "field · u32", a),
        ("out += o.inner.a", 9, "field · Inner", inner),
        ("out += o.inner.a", 15, "field · u32", a),
        (
            "out += g.inner.a",
            7,
            "variable · Outer",
            here("Deep::Wrap(g)"),
        ),
        (
            "p.inner.a += 1",
            0,
            "variable · Outer",
            here("Deep::Wrap(p)"),
        ),
        ("p.inner.a += 1", 2, "field · Inner", inner),
        ("p.inner.a += 1", 8, "field · u32", a),
        ("match p.mode", 8, "field · Mode", inner),
        (
            "Deep::Wrap(q)",
            11,
            "variable · Outer",
            here("Deep::Wrap(q)"),
        ),
        ("q.inner.a += 1", 2, "field · Inner", inner),
        ("q.inner.a += 1", 8, "field · u32", a),
        (
            "r.inner.a += 1",
            0,
            "variable · Outer",
            here("Deep::Wrap(r)"),
        ),
        ("r.inner.a += 1", 8, "field · u32", a),
        ("match r.mode", 8, "field · Mode", inner),
        (
            "Box { inner }",
            6,
            "variable · Inner",
            here("Box { inner }"),
        ),
        ("inner.a += 1 }, Boxed", 6, "field · u32", a),
        (
            "lib::Deep::Wrap(s)",
            16,
            "variable · lib::Outer",
            here("lib::Deep::Wrap(s)"),
        ),
        ("s.inner.a += 1", 2, "field · lib::Inner", lib_inner),
        ("s.inner.a += 1", 8, "field · u32", lib_a),
        ("match s.mode", 8, "field · lib::Mode", lib_inner),
        ("Tagged::On(v)", 11, "variable · u32", here("Tagged::On(v)")),
        ("out += v }", 7, "variable · u32", here("Tagged::On(v)")),
        ("out += vv", 7, "variable · u32", here("Tagged::On(vv)")),
        ("out += w;", 7, "variable · u32", here("Wide { w, h }")),
        ("out += h", 7, "variable · u32", here("Wide { w, h }")),
        ("k.a += n", 0, "variable · Inner", here("Pair::Two(n, k)")),
        ("k.a += n", 2, "field · u32", a),
        ("k.a += n", 7, "variable · u32", here("Pair::Two(n, k)")),
        (
            "nonce += 1",
            0,
            "variable · u32",
            here("Open { key, nonce }"),
        ),
        (
            "Open { key, nonce }",
            7,
            "variable · u32",
            here("Open { key, nonce }"),
        ),
    ] {
        let offset = text.find(needle).unwrap() + shift;
        let hover = c
            .result("textDocument/hover", at(URI, &text, offset))
            .encode();
        assert!(hover.contains(says), "{needle}+{shift}: {hover}");
        let definition = c
            .result("textDocument/definition", at(URI, &text, offset))
            .encode();
        let (uri, line) = target;
        assert!(
            definition.contains(&format!("\"line\":{line}}}}},\"uri\":\"{uri}\"")),
            "{needle}+{shift}: {definition}"
        );
    }
    c.close();
}

#[test]
fn payload_bindings_complete_fields_while_typing() {
    let text = format!("{HEAD}{VALID}");
    let mut c = start();
    for (written, typed, labels) in [
        ("out += o.inner.a", "out += o. ", ["inner", "mode"]),
        ("out += o.inner.a", "out += o.inner. ", ["a", "mode"]),
        ("if o.inner.a == 1", "if o. == 1", ["inner", "mode"]),
        ("out += g.inner.a", "out += g.inner. ", ["a", "mode"]),
        ("p.inner.a += 1", "p. ", ["inner", "mode"]),
        ("q.inner.a += 1", "q. ", ["inner", "mode"]),
        ("r.inner.a += 1", "r.inner. ", ["a", "mode"]),
        ("inner.a += 1 }, Boxed", "inner. }, Boxed", ["a", "mode"]),
        ("s.inner.a += 1", "s. ", ["inner", "mode"]),
        ("s.inner.a += 1", "s.inner. ", ["a", "mode"]),
        ("k.a += n", "k. ", ["a", "mode"]),
    ] {
        let broken = text.replacen(written, typed, 1);
        assert_ne!(open(&mut c, &broken), Json::Array(vec![]), "{typed}");
        let offset = broken.find(typed).unwrap() + typed.find(". ").unwrap() + 1;
        let items = c
            .result("textDocument/completion", at(URI, &broken, offset))
            .encode();
        for label in labels {
            assert!(
                items.contains(&format!("\"label\":\"{label}\"")),
                "{typed}: {items}"
            );
        }
        assert!(!items.contains("\"label\":\"out\""), "{typed}: {items}");
    }
    c.close();
}

#[test]
fn payload_bindings_offer_missing_arms() {
    let mut c = start();
    for (body, arm) in [
        (
            "match d { Deep::Wrap(o) => { match o.mode { Mode::A => {} } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match d { Deep::Wrap(o) => { match o.inner.mode { Mode::B => {} } }, Deep::None => {} }",
            "Mode::A => {}",
        ),
        (
            "match ds[i] { Deep::Wrap(o) => { match o.mode { Mode::A => {} } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
        (
            "if let Deep::Wrap(o) = d { match o.mode { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "if let Deep::Wrap(o) = ds[i] { match o.mode { Mode::A => {} } }",
            "Mode::B => {}",
        ),
        (
            "match bx { Boxed::Box { inner } => { match inner.mode { Mode::A => {} } }, Boxed::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match pr { Pair::Two(n, k) => { match k.mode { Mode::A => {} } }, Pair::None => {} }",
            "Mode::B => {}",
        ),
        (
            "match ld { lib::Deep::Wrap(o) => { match o.mode { lib::Mode::A => {} } }, lib::Deep::None => {} }",
            "lib::Mode::B => {}",
        ),
        (
            "if let lib::Deep::Wrap(o) = ld { match o.inner.mode { lib::Mode::A => {} } }",
            "lib::Mode::B => {}",
        ),
        (
            "match d { Deep::Wrap(o) => { with { let e: Mode = o.mode } do { match e { Mode::A => {} } } }, Deep::None => {} }",
            "Mode::B => {}",
        ),
    ] {
        arms(&mut c, HEAD, body, arm);
    }
    c.close();
}

#[test]
fn established_quickfixes_and_silent_cases_hold() {
    let mut c = start();
    let legacy = "enum State { Idle, Val(u32), Pair { u32 a, u32 b } }\nenum State s\nu32 x\n";
    fixed(
        &mut c,
        &format!("{legacy}procedure main match s {{ State::Idle => {{ skip }} }}\n"),
        ARMS,
        ",\nState::Val(_0) => { skip },\nState::Pair { a, b } => { skip }\n",
    );
    let bound = format!(
        "{legacy}procedure main match s {{ State::Val(v) => {{ x += v }}, State::Pair {{ a, b }} => {{ x += a }}, State::Idle => {{ skip }} }}\n"
    );
    assert_eq!(open(&mut c, &bound), Json::Array(vec![]));
    for needle in ["x += v", "x += a"] {
        let hover = c
            .result(
                "textDocument/hover",
                at(URI, &bound, bound.find(needle).unwrap() + 5),
            )
            .encode();
        assert!(hover.contains("variable · u32"), "{needle}: {hover}");
    }
    fixed(
        &mut c,
        &format!("{HEAD}fn main() {{ match i {{ 0 => {{}} }} }}\n"),
        WILDCARD,
        ",\n_ => {}\n",
    );
    fixed(
        &mut c,
        &format!(
            "{HEAD}fn main() {{ match d {{ Deep::Wrap(o) => {{ match o.inner.a {{ 0 => {{}} }} }}, Deep::None => {{}} }} }}\n"
        ),
        WILDCARD,
        ",\n_ => {}\n",
    );
    let constant = format!(
        "{HEAD}const fn code(md: Mode) -> u32 {{ match md {{ Mode::A => 1 }} }}\nfn main() {{ out += code(Mode::A) }}\n"
    );
    assert_ne!(open(&mut c, &constant), Json::Array(vec![]));
    let offered_actions = offered(&mut c, &constant);
    let action = offered_actions
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(ARMS))
        .unwrap_or_else(|| panic!("{offered_actions:?}"));
    let next = apply(
        &constant,
        field(field(field(action, "edit"), "changes"), URI),
    );
    assert!(next.contains("Mode::B => "), "{next}");
    assert_eq!(open(&mut c, &next), Json::Array(vec![]), "{next}");
    for (body, title) in [
        ("match i { 0 => {} }", ARMS),
        ("match t { Tagged::Off => {}, _ => {} }", ARMS),
        ("match t { Tagged::Off => {}, _ => {} }", WILDCARD),
        ("match ls.inner { lib::Mode::A => {} }", ARMS),
        ("match ls.mode { lib::Mode::A => {} }", WILDCARD),
        (
            "match d { Deep::Wrap(o) => { match o.inner { Mode::A => {} } }, Deep::None => {} }",
            ARMS,
        ),
        (
            "match t { Tagged::On(v) => { match v { 0 => {} } }, Tagged::Off => {} }",
            ARMS,
        ),
    ] {
        silent(&mut c, HEAD, body, title);
    }
    let unnameable = "edition \"2027\"\nimport \"mida.rc\" as mid\nmc: mid::MCfg\n";
    c.open(
        "file:///match-quickfix-payloads/mida.rc",
        "edition \"2027\"\nimport \"lib.rc\" as leaf\nstruct MCfg { cfg: leaf::LCfg }\n",
    );
    silent(&mut c, unnameable, "match mc.cfg.mode { }", ARMS);
    c.close();
}
