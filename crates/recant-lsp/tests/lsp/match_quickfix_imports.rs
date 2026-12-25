#![doc = "Match quick-fix arms for imported enums and inferred `with` locals over LSP stdio."]

use crate::json::{Json, object, string};
use crate::protocol::*;

pub(crate) const URI: &str = "file:///match-quickfix-payloads/main.rc";
pub(crate) const LIB_URI: &str = "file:///match-quickfix-payloads/lib.rc";
const MID_URI: &str = "file:///match-quickfix-payloads/mid.rc";
pub(crate) const ARMS: &str = "Add missing match arms";
pub(crate) const WILDCARD: &str = "Add wildcard match arm";

pub(crate) const LIB: &str = "edition \"2027\"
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

pub(crate) const HEAD: &str = "edition \"2027\"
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

pub(crate) const VALID: &str = "fn main() {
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

pub(crate) fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c.open(MID_URI, MID);
    c
}

pub(crate) fn open(c: &mut Client, text: &str) -> Json {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    c.diagnostics[URI].clone()
}

pub(crate) fn offered(c: &mut Client, text: &str) -> Json {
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

pub(crate) fn fixed(c: &mut Client, text: &str, title: &str, inserted: &str) {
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

pub(crate) fn arms(c: &mut Client, head: &str, body: &str, arm: &str) {
    let text = format!("{head}fn main() {{ {body} }}\n");
    fixed(c, &text, ARMS, &format!(",\n{arm}\n"));
}

pub(crate) fn silent(c: &mut Client, head: &str, body: &str, title: &str) {
    let text = format!("{head}fn main() {{ {body} }}\n");
    open(c, &text);
    let offered = offered(c, &text).encode();
    assert!(!offered.contains(title), "{body}: {offered}");
}

pub(crate) fn line(text: &str, needle: &str) -> usize {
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
