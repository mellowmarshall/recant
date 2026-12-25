#![doc = "Reversible refactor code actions through the compiled stdio server."]

use crate::json::{Json, object, string};
use crate::protocol::*;

const URI: &str = "file:///reversible-refactors/main.rc";
const INVERT: &str = "Invert reversible statement";
const INVERT_MANY: &str = "Invert selected reversible statements";
const FLIP: &str = "Flip swap operands";
const WRAP: &str = "Wrap in with auto-uncompute block";
pub(crate) const EXTRACT: &str = "Extract to reversible procedure";
pub(crate) const UNUSED_MUT: &str = "Remove unused mut (unused-const-mut)";

pub(crate) const MODERN: &str = r#"edition "2027"

enum Mode { Idle, Busy }
struct Counter { n: u32 }
g: u32
h: u32
arr: [u32; 4]
md: Mode
secret k: u32
u: u32
v: u32
secret z: u32
c: Counter

impl Counter {
  fn bump(&mut self, d: &u32) {
    self.n += d
  }
}

fn helper(a: &mut u32, b: &u32) { a += b }

fn single() {
  g += h
  g rotl= 3
  cant helper(&mut g, &h)
  retag md: Mode::Idle -> Mode::Busy
  g ^= 1
  g <=> h
  arr[0] <=> arr[1]
}

// Runs every reversible form once.
#[budget(erased_bits <= 0)]
fn work(p: &mut u32, q: &u32, secret s: &mut u32) {
  p += q
  cant helper(&mut p, &q)
  if p == 0 { p += 1 } else { p -= 1 } fi p == 1
  from g == 0 { g += 1 } loop { p += 1 } until g == 4
  local t: u32 = 1 { t += 1; p += t } delocal t = 2
  with { let w: u32 = q } { p -= w }
  for i in 0..4 { arr[i] += 1 }
  for j in (0..4).step_by(2) { arr[j] += 1 }
  match h { 0 => { p += 1 }, _ => { p -= 1 } }
  p ^= 1
  s ^= k
  g += q
}

fn lossy() {
  burn g
  park h
  wake h
}

fn main() {
  cant single()
  cant work(&mut u, &v, &mut z)
  cant lossy()
  cant c.bump(&v)
}
"#;

const INVERTED: &str = r#"  p ^= 1
  match h { 0 => { p -= 1 }, _ => { p += 1 } }
  for j in (0..4).step_by(2).rev() { arr[j] -= 1 }
  for i in (0..4).rev() { arr[i] -= 1 }
  with { let w: u32 = q } { p += w }
  local t: u32 = 2 { p -= t; t -= 1 } delocal t = 1
  from g == 4 { g -= 1 } loop { p -= 1 } until g == 0
  if p == 1 { p -= 1 } else { p += 1 } fi p == 0
  recant helper(&mut p, &q)
  p -= q
"#;

const LEGACY: &str = "x y\narray a[4]\nprocedure helper(&mut p, &q) p += q\nprocedure main\n  x -= y;\n  call helper(&mut x, &y);\n  if x == 0 then x += 1 else x -= 1 fi x == 1;\n  from x == 0 do x += 1 loop y += 1 until x == 4;\n  local t = 1 do x += t delocal t = 2;\n  with let w = y do x += w end;\n  x rotr= 1;\n  for i = 0 to 3 do a[i] += 1 rof\n";

const LEGACY_INVERTED: &str = "  x rotl= 1;\n  with let w = y do x -= w end;\n  local t = 2 do x -= t delocal t = 1;\n  from x == 4 do x -= 1 loop y -= 1 until x == 0;\n  if x == 1 then x -= 1 else x += 1 fi x == 0;\n  uncall helper(&mut x, &y);\n  x += y;\n";

pub(crate) const LOOPS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
const XS: [u32; 3] = [1, 2, 3]
const PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]
const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const fn sum() -> u32 {
  let mut t = 0
  for mut x in XS { t += x }
  for (mut a, b) in PAIRS { t += a + b }
  for Point { x: mut px, y } in PTS { t += px + y }
  for mut kept in XS { kept += 1; t += kept }
  t
}
const S = sum()
g: u32
fn main() { g += S }
"#;

pub(crate) fn open(c: &mut Client, text: &str) {
    c.open(URI, text);
    c.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(c.diagnostics.get(URI), Some(&Json::Array(vec![])), "{text}");
}

pub(crate) fn actions(
    c: &mut Client,
    text: &str,
    range: (usize, usize),
    only: Option<&[&str]>,
) -> Json {
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(text, range.0)),
            ("end", position(text, range.1)),
        ]),
    );
    let mut context = object([("diagnostics", Json::Array(vec![]))]);
    if let Some(only) = only {
        put(
            &mut context,
            "only",
            Json::Array(only.iter().map(|kind| string(*kind)).collect()),
        );
    }
    put(&mut params, "context", context);
    c.result("textDocument/codeAction", params)
}

pub(crate) fn pick(actions: &Json, title: &str) -> Option<Json> {
    actions
        .array()
        .unwrap()
        .iter()
        .find(|action| field(action, "title").str() == Some(title))
        .cloned()
}

pub(crate) fn rewrite(text: &str, action: &Json) -> String {
    apply(text, field(field(field(action, "edit"), "changes"), URI))
}

pub(crate) fn cursor(text: &str, needle: &str) -> (usize, usize) {
    let at = text.find(needle).unwrap() + 1;
    (at, at)
}

pub(crate) fn selection(text: &str, needle: &str) -> (usize, usize) {
    let at = text.find(needle).unwrap();
    (at, at + needle.len())
}

pub(crate) fn run(c: &mut Client, text: &str, range: (usize, usize), title: &str) -> String {
    open(c, text);
    let offered = actions(c, text, range, None);
    let action = pick(&offered, title).unwrap_or_else(|| panic!("{title}: {offered:?}"));
    let next = rewrite(text, &action);
    assert_ne!(next, text);
    open(c, &next);
    recant_syntax::parse_checked(&next).unwrap();
    next
}

pub(crate) fn refused(
    c: &mut Client,
    text: &str,
    range: (usize, usize),
    only: Option<&[&str]>,
    title: &str,
) {
    let offered = actions(c, text, range, only);
    assert!(pick(&offered, title).is_none(), "{title}: {offered:?}");
}

#[test]
fn single_statements_invert_and_roundtrip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (text, from, to) in [
        (MODERN, "g += h", "g -= h"),
        (MODERN, "g rotl= 3", "g rotr= 3"),
        (
            MODERN,
            "cant helper(&mut g, &h)",
            "recant helper(&mut g, &h)",
        ),
        (
            MODERN,
            "retag md: Mode::Idle -> Mode::Busy",
            "retag md: Mode::Busy -> Mode::Idle",
        ),
        (LEGACY, "x -= y", "x += y"),
        (
            LEGACY,
            "call helper(&mut x, &y)",
            "uncall helper(&mut x, &y)",
        ),
        (LEGACY, "x rotr= 1", "x rotl= 1"),
    ] {
        open(&mut c, text);
        let offered = actions(&mut c, text, cursor(text, from), None);
        let action = pick(&offered, INVERT).unwrap_or_else(|| panic!("{from}: {offered:?}"));
        assert_eq!(field(&action, "kind").str(), Some("refactor.rewrite"));
        let next = rewrite(text, &action);
        assert_eq!(next, text.replacen(from, to, 1));
        let exact = run(&mut c, text, selection(text, from), INVERT);
        assert_eq!(exact, next);
        let back = run(&mut c, &next, cursor(&next, to), INVERT);
        assert_eq!(back, text);
    }
    c.close();
}

#[test]
fn selected_blocks_invert_and_roundtrip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    let start = MODERN.find("  p += q\n").unwrap();
    let end = MODERN.find("  s ^= k\n").unwrap();
    let next = run(&mut c, MODERN, (start + 2, end - 1), INVERT_MANY);
    assert_eq!(
        next,
        format!("{}{INVERTED}{}", &MODERN[..start], &MODERN[end..])
    );
    let back = run(
        &mut c,
        &next,
        (start + 2, start + INVERTED.len() - 1),
        INVERT_MANY,
    );
    assert_eq!(back, MODERN);

    let start = LEGACY.find("  x -= y;").unwrap();
    let end = LEGACY.find("  for i = 0").unwrap();
    let next = run(&mut c, LEGACY, (start + 2, end - 1), INVERT_MANY);
    assert_eq!(
        next,
        format!("{}{LEGACY_INVERTED}{}", &LEGACY[..start], &LEGACY[end..])
    );
    let back = run(
        &mut c,
        &next,
        (start, start + LEGACY_INVERTED.len()),
        INVERT_MANY,
    );
    assert_eq!(back, LEGACY);

    let mixed = MODERN.replacen("  g ^= 1\n  g <=> h\n", "  g ^= 1\n  g += 1\n", 1);
    let next = run(
        &mut c,
        &mixed,
        selection(&mixed, "g ^= 1\n  g += 1"),
        INVERT_MANY,
    );
    assert!(next.contains("  g -= 1\n  g ^= 1\n"), "{next}");
    c.close();
}

#[test]
fn inversion_refuses_irreversible_noop_and_partial_selections_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    open(&mut c, MODERN);
    for needle in [
        "burn g",
        "park h",
        "wake h",
        "let w: u32 = q",
        "g ^= 1",
        "g <=> h",
    ] {
        refused(&mut c, MODERN, cursor(MODERN, needle), None, INVERT);
        refused(&mut c, MODERN, selection(MODERN, needle), None, INVERT);
    }
    let lossy = selection(MODERN, "burn g\n  park h\n  wake h");
    refused(&mut c, MODERN, lossy, None, INVERT_MANY);
    refused(&mut c, MODERN, lossy, None, WRAP);
    let (start, end) = selection(MODERN, "g += h\n  g rotl= 3");
    for partial in [(start, end - 2), (start + 2, end), (start - 4, end)] {
        for title in [INVERT, INVERT_MANY, WRAP, EXTRACT] {
            refused(&mut c, MODERN, partial, None, title);
        }
    }
    for only in [["quickfix"], ["refactor.extract"]] {
        refused(
            &mut c,
            MODERN,
            cursor(MODERN, "g += h"),
            Some(&only),
            INVERT,
        );
        refused(&mut c, MODERN, (start, end), Some(&only), INVERT_MANY);
        refused(&mut c, MODERN, (start, end), Some(&only), WRAP);
        refused(&mut c, MODERN, cursor(MODERN, "g <=> h"), Some(&only), FLIP);
    }
    for only in [["refactor"], ["refactor.rewrite"]] {
        let offered = actions(&mut c, MODERN, cursor(MODERN, "g += h"), Some(&only));
        assert!(pick(&offered, INVERT).is_some(), "{offered:?}");
    }
    let specified = MODERN.replacen(
        "  g ^= 1\n",
        "  g ^= 1\n  from g == 0 invariant g <= 4 { g += 1 } until g == 4\n",
        1,
    );
    open(&mut c, &specified);
    refused(
        &mut c,
        &specified,
        cursor(&specified, "from g == 0"),
        None,
        INVERT,
    );
    open(&mut c, LEGACY);
    let counted = "for i = 0 to 3 do a[i] += 1 rof";
    refused(&mut c, LEGACY, selection(LEGACY, counted), None, INVERT);
    refused(&mut c, LEGACY, selection(LEGACY, "x -= y"), None, WRAP);
    refused(&mut c, LEGACY, selection(LEGACY, "x -= y"), None, EXTRACT);
    c.close();
}

#[test]
fn swap_operands_flip_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    for (from, to) in [
        ("g <=> h", "h <=> g"),
        ("arr[0] <=> arr[1]", "arr[1] <=> arr[0]"),
    ] {
        let next = run(&mut c, MODERN, cursor(MODERN, from), FLIP);
        assert_eq!(next, MODERN.replacen(from, to, 1));
        let back = run(&mut c, &next, selection(&next, to), FLIP);
        assert_eq!(back, MODERN);
    }
    open(&mut c, MODERN);
    refused(&mut c, MODERN, cursor(MODERN, "g += h"), None, FLIP);
    c.close();
}

#[test]
fn selected_statements_wrap_in_with_over_stdio() {
    let mut c = Client::start();
    c.initialize();
    let body = "p += q\n  cant helper(&mut p, &q)";
    let next = run(&mut c, MODERN, selection(MODERN, body), WRAP);
    assert_eq!(
        next,
        MODERN.replacen(
            body,
            "with {\n    p += q\n    cant helper(&mut p, &q)\n  } {\n    \n  }",
            1
        )
    );
    open(&mut c, MODERN);
    refused(&mut c, MODERN, cursor(MODERN, "p += q"), None, WRAP);
    refused(&mut c, MODERN, selection(MODERN, "burn g"), None, WRAP);
    c.close();
}
