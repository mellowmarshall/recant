#![doc = "Linked `local`/`delocal` names of reversible blocks through LSP stdio textDocument/linkedEditingRange."]

use crate::json::{Json, object, string};
use crate::protocol::*;

pub(crate) const METHOD: &str = "textDocument/linkedEditingRange";
const WORD_PATTERN: &str = "[A-Za-z_][A-Za-z0-9_]*";

#[doc = "A marker in a document and the byte shift from its start to the queried or expected name."]
type Mark<'a> = (&'a str, usize);

const BLOCK: &str = "edition \"2027\"
x: u32
fn main() {
  local t: u32 = 0 { t += 1; x += t } delocal t = 1
}
";

const EMPTY: &str = "edition \"2027\"
x: u32
fn main() {
  local t: u32 = 0 {} delocal t = 0
}
";

const LEGACY: &str = "u32 x
procedure main
  local u32 t = 0 do
    t += 1;
    x += t
  delocal t = 1
";

const LEGACY_INFERRED: &str = "u32 x
procedure main
  local t = x do x += 1 delocal t = x
";

const NESTED: &str = "edition \"2027\"
x: u32
fn main() {
  local a: u32 = 0 { local b = a { b += 1; x += b } delocal b = a } delocal a = 0
}
";

pub(crate) const FIELD: &str = "edition \"2027\"
struct S { t: u32 }
s: S
fn main() {
  local t: u32 = 0 { s.t += t } delocal t = 0
}
";

pub(crate) const TYPED: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
out: u32
big: u64
sx: secret u32
fn main() {
  local w: u64 = 0 { big += w } delocal w = 0
  local secret s: u32 = 0 { skip } delocal s = 0
  local secret ls = sx { skip } delocal ls = sx
  local bare = out { skip } delocal bare = out
  local q: Point = Point { x: 1, y: 2 } {
    out += q.x
  } delocal q = Point { x: 1, y: 2 }
}
";

pub(crate) const MISMATCHED: &str = "edition \"2027\"
x: u32
fn main() {
  local a: u32 = 0 { a += 1 } delocal b = 0
}
";

const SHADOWED: &str = "edition \"2027\"
x: u32
fn main() {
  local t: u32 = 0 { local t: u32 = 1 { t += 1 } delocal t = 2 } delocal t = 0
}
";

pub(crate) const OTHERS: &str = "edition \"2027\"
g: u32
out: u32
arr: [u32; 4]
fn step(p: &mut u32) { p += 1 }
fn main() {
  // note t 😀 here
  with { let v = g } do { out += v }
  for i in 0..4 { arr[i] += 1 }
  cant step(&mut g)
  local t: u32 = 0 { t += g } delocal t = 0 // 😀 tail
}
";

pub(crate) fn uri(name: &str) -> String {
    format!("file:///linked-editing/{name}.rc")
}

pub(crate) fn codes(client: &mut Client, uri: &str, text: &str) -> Vec<String> {
    client.open(uri, text);
    client.result("textDocument/documentSymbol", doc(uri));
    client.diagnostics[uri]
        .array()
        .unwrap()
        .iter()
        .map(|d| field(d, "code").str().unwrap().to_owned())
        .collect()
}

#[doc = "Starts a server with one document that has no diagnostics."]
pub(crate) fn start(name: &str, text: &str) -> (Client, String) {
    let mut client = Client::start();
    client.initialize();
    let uri = uri(name);
    assert_eq!(codes(&mut client, &uri, text), [""; 0], "{name}");
    (client, uri)
}

pub(crate) fn offset(text: &str, (needle, shift): Mark) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle}")) + shift
}

fn ask(client: &mut Client, uri: &str, text: &str, from: Mark) -> Json {
    client.result(METHOD, at(uri, text, offset(text, from)))
}

fn range(text: &str, name: Mark) -> Json {
    let start = offset(text, name);
    let length = text[start..]
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap();
    object([
        ("start", position(text, start)),
        ("end", position(text, start + length)),
    ])
}

pub(crate) fn expected(text: &str, names: &[Mark]) -> Json {
    object([
        (
            "ranges",
            Json::Array(names.iter().map(|name| range(text, *name)).collect()),
        ),
        ("wordPattern", string(WORD_PATTERN)),
    ])
}

#[doc = "Requires every listed name to answer with all of them, in source order."]
pub(crate) fn links(client: &mut Client, uri: &str, text: &str, names: &[Mark]) -> Json {
    let all = expected(text, names);
    for from in names {
        assert_eq!(ask(client, uri, text, *from), all, "{from:?}");
    }
    all
}

pub(crate) fn nulls(client: &mut Client, uri: &str, text: &str, marks: &[Mark]) {
    for from in marks {
        assert_eq!(ask(client, uri, text, *from), Json::Null, "{from:?}");
    }
}

#[doc = "Types `name` over every linked range at once, as a client does, and returns the edited document."]
pub(crate) fn retype(text: &str, linked: &Json, name: &str) -> String {
    let edits = field(linked, "ranges")
        .array()
        .unwrap()
        .iter()
        .map(|range| object([("range", range.clone()), ("newText", string(name))]))
        .collect();
    apply(text, &Json::Array(edits))
}

#[doc = "Requires the linked names to hold from each of them, and the simultaneous edit to leave a clean document with the same links."]
fn round_trip(name: &str, text: &str, names: &[Mark], renamed: &[Mark]) {
    let (mut client, uri) = start(name, text);
    let linked = links(&mut client, &uri, text, names);
    let next = retype(text, &linked, "tmp");
    assert_ne!(next, text);
    let next_uri = self::uri(&format!("{name}-renamed"));
    assert_eq!(codes(&mut client, &next_uri, &next), [""; 0], "{next}");
    links(&mut client, &next_uri, &next, renamed);
    client.close();
}

#[test]
fn initialize_advertises_the_linked_editing_range_provider() {
    let mut client = Client::start();
    let init = client.initialize();
    assert_eq!(
        field(field(&init, "capabilities"), "linkedEditingRangeProvider"),
        &Json::Bool(true)
    );
    client.close();
}

#[test]
fn modern_block_links_the_declaration_the_body_uses_and_the_delocal() {
    round_trip(
        "block",
        BLOCK,
        &[
            ("local t", 6),
            ("t += 1", 0),
            ("x += t", 5),
            ("delocal t", 8),
        ],
        &[
            ("local tmp", 6),
            ("tmp += 1", 0),
            ("x += tmp", 5),
            ("delocal tmp", 8),
        ],
    );
    assert_eq!(
        retype(
            BLOCK,
            &expected(BLOCK, &[("local t", 6), ("delocal t", 8)]),
            "tmp"
        ),
        BLOCK
            .replace("local t:", "local tmp:")
            .replace("delocal t ", "delocal tmp ")
    );
}

#[test]
fn modern_block_with_an_empty_body_links_the_two_headers() {
    round_trip(
        "empty",
        EMPTY,
        &[("local t", 6), ("delocal t", 8)],
        &[("local tmp", 6), ("delocal tmp", 8)],
    );
}

#[test]
fn legacy_blocks_link_the_declaration_the_body_uses_and_the_delocal() {
    round_trip(
        "legacy",
        LEGACY,
        &[("u32 t", 4), ("t += 1", 0), ("x += t", 5), ("delocal t", 8)],
        &[
            ("u32 tmp", 4),
            ("tmp += 1", 0),
            ("x += tmp", 5),
            ("delocal tmp", 8),
        ],
    );
    round_trip(
        "legacy-inferred",
        LEGACY_INFERRED,
        &[("local t", 6), ("delocal t", 8)],
        &[("local tmp", 6), ("delocal tmp", 8)],
    );
    let (mut client, uri) = start("legacy-others", LEGACY);
    nulls(
        &mut client,
        &uri,
        LEGACY,
        &[
            ("local u32", 0),
            ("delocal t", 0),
            ("u32 x", 4),
            ("x += t", 0),
            ("procedure main", 10),
        ],
    );
    client.close();
}

#[test]
fn nested_blocks_link_each_variable_on_its_own() {
    let (mut client, uri) = start("nested", NESTED);
    let outer = links(
        &mut client,
        &uri,
        NESTED,
        &[
            ("local a", 6),
            ("b = a {", 4),
            ("delocal b = a", 12),
            ("delocal a", 8),
        ],
    );
    let inner = links(
        &mut client,
        &uri,
        NESTED,
        &[
            ("local b", 6),
            ("b += 1", 0),
            ("x += b", 5),
            ("delocal b", 8),
        ],
    );
    assert_eq!(
        retype(NESTED, &outer, "tmp"),
        NESTED
            .replace("local a", "local tmp")
            .replace("= a", "= tmp")
            .replace("delocal a", "delocal tmp")
    );
    for (linked, name) in [(&outer, "outer"), (&inner, "inner")] {
        let next = retype(NESTED, linked, "tmp");
        let next_uri = self::uri(&format!("nested-{name}"));
        assert_eq!(codes(&mut client, &next_uri, &next), [""; 0], "{next}");
    }
    client.close();
}

#[test]
fn shadowing_blocks_keep_the_inner_and_outer_names_apart() {
    let mut client = Client::start();
    client.initialize();
    let uri = uri("shadowed");
    assert_eq!(codes(&mut client, &uri, SHADOWED), ["R-WF-007"]);
    links(
        &mut client,
        &uri,
        SHADOWED,
        &[("local t", 6), ("delocal t = 0", 8)],
    );
    links(
        &mut client,
        &uri,
        SHADOWED,
        &[("{ local t", 8), ("t += 1", 0), ("delocal t = 2", 8)],
    );
    client.close();
}
