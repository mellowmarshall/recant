#![doc = "Secret and inferred hover types on payload bindings and with locals, and match quickfix import spellings, through LSP stdio."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object, string};
use support::*;

const URI: &str = "file:///hover-secret-quickfix/main.rc";
const LIB_URI: &str = "file:///hover-secret-quickfix/lib.rc";
const MID_URI: &str = "file:///hover-secret-quickfix/mid.rc";
const ARMS: &str = "Add missing match arms";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
struct LCfg { mode: Mode, n: u32 }
";

const MID: &str = "edition \"2027\"
import \"lib.rc\"
struct MidCfg { mode: Mode }
";

const HEAD: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { X, Y }
struct Outer { a: u32, mode: Mode }
struct Cfg { mode: Mode, n: u32 }
struct SCfg { mode: secret Mode, n: u32 }
type Veil = secret Outer
type Plain = Outer
type Chain = Veil
type SecretWord = secret u32
type P = (u32, Mode)
type SP = secret (u32, Mode)
enum Sess { Closed, Open { key: secret u32, nonce: u32 } }
enum WVeil { Off, On(Veil) }
enum WBare { Off, On(Outer) }
enum WPlain { Off, On(Plain) }
enum WChain { Off, On(Chain) }
enum WWord { Off, On(SecretWord) }
enum WField { Off, On { fv: secret Outer, fw: SecretWord, fp: Outer } }
smodes: secret [Mode; 2]
modes: [Mode; 2]
scfgs: secret [Cfg; 2]
cfgs: [Cfg; 2]
fcfgs: [SCfg; 2]
sarr: secret [u32; 2]
arr: [u32; 2]
pairs: [P; 2]
spairs: secret [P; 2]
lib_cfgs: [lib::LCfg; 2]
lib_pairs: [(u32, lib::Mode); 2]
se: Sess
wv: WVeil
wb: WBare
wp: WPlain
wc: WChain
ww: WWord
wf: WField
i: u32
out: u32
sout: secret u32
";

fn start() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(LIB_URI, LIB);
    c.open(MID_URI, MID);
    c
}

fn open(c: &mut Client, uri: &str, text: &str) -> Json {
    c.open(uri, text);
    c.result("textDocument/documentSymbol", doc(uri));
    c.diagnostics[uri].clone()
}

fn hovers(c: &mut Client, text: &str, cases: &[(&str, usize, &str)]) {
    for (needle, shift, says) in cases {
        let offset = text.find(needle).unwrap_or_else(|| panic!("{needle}")) + shift;
        let hover = c.result("textDocument/hover", at(URI, text, offset));
        let value = field(field(&hover, "contents"), "value").str().unwrap();
        let title = value.lines().next().unwrap();
        assert_eq!(title, format!("**{says}**"), "{needle}+{shift}: {value}");
        assert!(!value.contains("$tuple"), "{needle}+{shift}: {value}");
    }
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

#[test]
fn secret_payload_bindings_hover_secret() {
    let body = "fn main() {
  match se { Sess::Open { key, nonce } => { nonce += 1; sout += key }, Sess::Closed => {} }
  if let Sess::Open { key, nonce } = se { sout += key; out += nonce }
  match wv { WVeil::On(ov) => { sout += ov.a }, WVeil::Off => {} }
  match wb { WBare::On(ob) => { out += ob.a }, WBare::Off => {} }
  match wp { WPlain::On(op) => { out += op.a }, WPlain::Off => {} }
  match wc { WChain::On(oc) => { sout += oc.a }, WChain::Off => {} }
  match ww { WWord::On(ow) => { sout += ow }, WWord::Off => {} }
  match wf { WField::On { fv, fw, fp } => { sout += fv.a; sout += fw; out += fp.a }, WField::Off => {} }
}
";
    let text = format!("{HEAD}{body}");
    let mut c = start();
    assert_eq!(open(&mut c, URI, &text), Json::Array(vec![]));
    hovers(
        &mut c,
        &text,
        &[
            ("key, nonce } =>", 0, "variable · u32 · secret"),
            ("key, nonce } =>", 5, "variable · u32"),
            ("nonce += 1", 0, "variable · u32"),
            ("sout += key }", 8, "variable · u32 · secret"),
            ("key, nonce } =", 0, "variable · u32 · secret"),
            ("sout += key;", 8, "variable · u32 · secret"),
            ("out += nonce }", 7, "variable · u32"),
            ("On(ov)", 3, "variable · Outer · secret"),
            ("ov.a", 0, "variable · Outer · secret"),
            ("ov.a", 3, "field · u32 · secret"),
            ("On(ob)", 3, "variable · Outer"),
            ("ob.a", 0, "variable · Outer"),
            ("ob.a", 3, "field · u32"),
            ("On(op)", 3, "variable · Outer"),
            ("op.a", 3, "field · u32"),
            ("On(oc)", 3, "variable · Outer · secret"),
            ("oc.a", 3, "field · u32 · secret"),
            ("On(ow)", 3, "variable · SecretWord · secret"),
            ("sout += ow", 8, "variable · SecretWord · secret"),
            ("fv, fw, fp", 0, "variable · Outer · secret"),
            ("fv, fw, fp", 4, "variable · SecretWord · secret"),
            ("fv, fw, fp", 8, "variable · Outer"),
            ("fv.a", 3, "field · u32 · secret"),
            ("fp.a", 3, "field · u32"),
        ],
    );
    c.close();
}

#[test]
fn tuple_payload_bindings_hover_written_tuple() {
    let body = "fn main() {
  match u { U::Pair(tp) => { out += tp.0; match tp.1 { Mode::X => {}, Mode::Y => {} } }, U::Off => {} }
  match su { SU::Pair(ts) => { sout += ts.0 }, SU::Off => {} }
  if let U::Pair(ti) = u { out += ti.0 }
}
";
    let text = format!(
        "{HEAD}enum U {{ Off, Pair(P) }}\nenum SU {{ Off, Pair(SP) }}\nu: U\nsu: SU\n{body}"
    );
    let mut c = start();
    open(&mut c, URI, &text);
    hovers(
        &mut c,
        &text,
        &[
            ("Pair(tp)", 5, "variable · (u32, Mode)"),
            ("tp.0", 0, "variable · (u32, Mode)"),
            ("tp.0", 3, "field · u32"),
            ("tp.1", 3, "field · Mode"),
            ("Pair(ts)", 5, "variable · (u32, Mode) · secret"),
            ("ts.0", 0, "variable · (u32, Mode) · secret"),
            ("ts.0", 3, "field · u32 · secret"),
            ("Pair(ti)", 5, "variable · (u32, Mode)"),
            ("ti.0", 3, "field · u32"),
        ],
    );
    c.close();
}

#[test]
fn inferred_with_locals_hover_types() {
    let body = "fn main() {
  with { let e1 = modes[i] } do { match e1 { Mode::X => {}, Mode::Y => {} } }
  with { let e2 = cfgs[i].mode } do { match e2 { Mode::X => {}, Mode::Y => {} } }
  with { let e3 = lib_cfgs[i].mode } do { match e3 { lib::Mode::A => {}, lib::Mode::B => {} } }
  with { let e4 = lib_pairs[i].1 } do { match e4 { lib::Mode::A => {}, lib::Mode::B => {} } }
  with { let v1 = arr[i] } do { out += v1 }
  with { let secret v2 = sarr[i] } do { sout += v2 }
}
";
    let text = format!("{HEAD}{body}");
    let mut c = start();
    assert_eq!(open(&mut c, URI, &text), Json::Array(vec![]));
    hovers(
        &mut c,
        &text,
        &[
            ("e1 =", 0, "variable · Mode"),
            ("match e1", 6, "variable · Mode"),
            ("e2 =", 0, "variable · Mode"),
            ("match e2", 6, "variable · Mode"),
            ("e3 =", 0, "variable · lib::Mode"),
            ("match e3", 6, "variable · lib::Mode"),
            ("e4 =", 0, "variable · lib::Mode"),
            ("v1 =", 0, "variable · word"),
            ("out += v1", 7, "variable · word"),
            ("v2 =", 0, "variable · word · secret"),
            ("sout += v2", 8, "variable · word · secret"),
        ],
    );
    c.close();
}

#[test]
fn secret_sources_taint_inferred_with_locals() {
    let body = "fn main() {
  with { let s1 = smodes[i] } do { sout += 1 }
  with { let s2 = scfgs[i].mode } do { sout += 1 }
  with { let s3 = fcfgs[i].mode } do { sout += 1 }
  with { let s4 = sarr[i] } do { sout += s4 }
  with { let s5 = scfgs[i] } do { sout += s5.n; match s5.mode { Mode::X => {}, Mode::Y => {} } }
  with { let s6 = spairs[i] } do { sout += s6.0 }
  with { let s7 = sarr[i] + arr[i] } do { with { let s8 = s7 } do { sout += s8 } }
  with { let s9 = declassify(sarr[i]) } do { out += s9 }
  with { let n1 = fcfgs[i].n } do { out += n1 }
  with { let n2 = cfgs[i] } do { out += n2.n; match n2.mode { Mode::X => {}, Mode::Y => {} } }
  with { let n3 = pairs[i] } do { out += n3.0 }
  with { let n4 = fcfgs[i] } do { out += n4.n; sout += 1; match n4.mode { Mode::X => {}, Mode::Y => {} } }
}
";
    let text = format!("{HEAD}{body}");
    let mut c = start();
    open(&mut c, URI, &text);
    hovers(
        &mut c,
        &text,
        &[
            ("s1 =", 0, "variable · Mode · secret"),
            ("s2 =", 0, "variable · Mode · secret"),
            ("s3 =", 0, "variable · Mode · secret"),
            ("s4 =", 0, "variable · word · secret"),
            ("sout += s4", 8, "variable · word · secret"),
            ("s5 =", 0, "variable · Cfg · secret"),
            ("s5.n", 0, "variable · Cfg · secret"),
            ("s5.n", 3, "field · u32 · secret"),
            ("s5.mode", 3, "field · Mode · secret"),
            ("s6 =", 0, "variable · (u32, Mode) · secret"),
            ("s6.0", 3, "field · u32 · secret"),
            ("s7 =", 0, "variable · word · secret"),
            ("s8 =", 0, "variable · word · secret"),
            ("s9 =", 0, "variable · word"),
            ("n1 =", 0, "variable"),
            ("n2 =", 0, "variable · Cfg"),
            ("n2.n", 0, "variable · Cfg"),
            ("n2.n", 3, "field · u32"),
            ("n2.mode", 3, "field · Mode"),
            ("n3 =", 0, "variable · (u32, Mode)"),
            ("n3.0", 3, "field · u32"),
            ("n4 =", 0, "variable · SCfg"),
            ("n4.n", 3, "field · u32"),
            ("n4.mode", 3, "field · Mode · secret"),
        ],
    );
    c.close();
}

#[test]
fn shadowed_enum_match_tries_every_import_spelling() {
    let mut c = start();
    for (imports, body, inserted) in [
        (
            "import \"lib.rc\" as lib\nimport \"mid.rc\" as mid\n",
            "match mc.mode {}",
            "\nmid::Mode::A => {},\nmid::Mode::B => {}\n",
        ),
        (
            "import \"mid.rc\" as mid\nimport \"lib.rc\" as lib\n",
            "match mc.mode {}",
            "\nmid::Mode::A => {},\nmid::Mode::B => {}\n",
        ),
        (
            "import \"lib.rc\" as lib\nimport \"mid.rc\" as mid\n",
            "match mc.mode { mid::Mode::A => {} }",
            ",\nmid::Mode::B => {}\n",
        ),
        (
            "import \"lib.rc\" as lib\nimport \"mid.rc\" as mid\n",
            "match lc.mode {}",
            "\nlib::Mode::A => {},\nlib::Mode::B => {}\n",
        ),
        (
            "import \"lib.rc\" as lib\nimport \"mid.rc\" as mid\n",
            "match own {}",
            "\nMode::X => {},\nMode::Y => {}\n",
        ),
    ] {
        let text = format!(
            "edition \"2027\"\n{imports}enum Mode {{ X, Y }}\nmc: mid::MidCfg\nlc: lib::LCfg\nown: Mode\nfn main() {{ {body} }}\n"
        );
        assert_ne!(open(&mut c, URI, &text), Json::Array(vec![]), "{text}");
        let offered = offered(&mut c, &text);
        let action = offered
            .array()
            .unwrap()
            .iter()
            .find(|action| field(action, "title").str() == Some(ARMS))
            .unwrap_or_else(|| panic!("{text}\n{offered:?}"));
        let edits = field(field(field(action, "edit"), "changes"), URI);
        let written: Vec<_> = edits
            .array()
            .unwrap()
            .iter()
            .map(|edit| field(edit, "newText").str().unwrap())
            .collect();
        assert_eq!(written, [inserted], "{text}");
        let next = apply(&text, edits);
        assert_eq!(open(&mut c, URI, &next), Json::Array(vec![]), "{next}");
    }
    c.close();
}
