#![doc = "Impl blocks of structs, enums, aliases, and typed values through LSP stdio textDocument/implementation."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, number, object, string};
use support::*;

const METHOD: &str = "textDocument/implementation";
const URI: &str = "file:///implementation/main.rc";
const TYPES_URI: &str = "file:///implementation/types.rc";
const EXT_URI: &str = "file:///implementation/ext.rc";
const USER_URI: &str = "file:///implementation/user.rc";
const ALIASED_URI: &str = "file:///implementation/aliased.rc";
const QUALIFIED_URI: &str = "file:///implementation/qualified.rc";
const OTHER_URI: &str = "file:///implementation-other/main.rc";

#[doc = "A marker in a document and the byte shift from its start to the queried or expected name."]
type Mark<'a> = (&'a str, usize);

const MAIN: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
struct Solo { v: u32 }
struct Bare { v: u32 }
enum Mode { Idle, Run }
enum Choice { None, Some(u32) }
enum Lone { One }
type Alias = Point
p: Point
a: Alias
s: Solo
b: Bare
mode: Mode
sel: Choice
lone: Lone
u: u32
const ORIGIN: Point = Point { x: 0, y: 0 }
impl Point { fn copy(&mut self, other: &Self) { self.x += other.x } }
impl Solo { fn bump(&mut self) { self.v += 1 } }
impl Mode { fn poke(&mut self) { u += 1 } }
impl Point { fn grow(&mut self) { self.y += 1 } }
impl Choice { fn hit(&mut self) { u += 2 } }
fn main() {
 u += p.x + a.y + s.v + b.v + ORIGIN.x;
 match mode { Mode::Idle => { u += 1 }, Mode::Run => { u += 2 } }
 if let Choice::Some(got) = sel { u += got }
}
";

const POINT_IMPLS: [Mark; 2] = [("impl Point { fn copy", 5), ("impl Point { fn grow", 5)];

const GENERIC: &str = "edition \"2027\"
struct Ring<const N: u32> { slots: [u32; N] }
type Ring4 = Ring<4>
r: Ring4
w: Ring<4>
u: u32
impl<const N: u32> Ring<N> { fn first(&mut self) { u += self.slots[0] } }
fn main() { u += r.slots[0] + w.slots[1] }
";

const TYPES: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Mode { Idle, Run }
impl Point { fn bump(&mut self) { self.x += 1 } }
";

const USER: &str = "edition \"2027\"
import \"types.rc\"
p: Point
mode: Mode
fn main() { p.y += p.x }
";

const ALIASED: &str = "edition \"2027\"
import \"types.rc\" as geo
q: geo::Point
fn main() { q.x += 1 }
";

const EXT: &str = "edition \"2027\"
import \"types.rc\"
p: Point
impl Point { fn lift(&mut self) { self.y += 1 } }
impl Mode { fn poke(&mut self) { p.x += 1 } }
fn main() { p.y += p.x }
";

const QUALIFIED: &str = "edition \"2027\"
import \"types.rc\" as geo
q: geo::Point
impl geo::Point { fn lift(&mut self) { self.y += 1 } }
fn main() { q.x += 1 }
";

const OTHER: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
p: Point
impl Point { fn far(&mut self) { self.x += 1 } }
fn main() { p.x += 1 }
";

#[doc = "Opens each document and requires every program to be clean; `types.rc` is a library with no `main`, so only its importers are checked."]
fn open(client: &mut Client, documents: &[(&str, &str)]) {
    for (uri, text) in documents {
        client.open(uri, text);
        client.result("textDocument/documentSymbol", doc(uri));
        if *uri != TYPES_URI {
            assert_eq!(client.diagnostics[*uri], Json::Array(vec![]), "{uri}");
        }
    }
}

fn start(documents: &[(&str, &str)]) -> Client {
    let mut client = Client::start();
    client.initialize();
    open(&mut client, documents);
    client
}

fn offset(text: &str, (needle, shift): Mark) -> usize {
    text.find(needle).unwrap_or_else(|| panic!("{needle}")) + shift
}

fn ask(client: &mut Client, uri: &str, text: &str, from: Mark) -> Json {
    client.result(METHOD, at(uri, text, offset(text, from)))
}

fn location(uri: &str, text: &str, name: Mark) -> Json {
    let start = offset(text, name);
    let length = text[start..]
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap();
    object([
        (
            "range",
            object([
                ("start", position(text, start)),
                ("end", position(text, start + length)),
            ]),
        ),
        ("uri", string(uri)),
    ])
}

fn finds(client: &mut Client, uri: &str, text: &str, from: Mark, expected: &[Json]) {
    assert_eq!(
        ask(client, uri, text, from),
        Json::Array(expected.to_vec()),
        "{from:?}"
    );
}

fn local(text: &str, names: &[Mark]) -> Vec<Json> {
    names
        .iter()
        .map(|name| location(URI, text, *name))
        .collect()
}

#[test]
fn initialize_advertises_the_implementation_provider() {
    let mut client = Client::start();
    let init = client.initialize();
    assert_eq!(
        field(field(&init, "capabilities"), "implementationProvider"),
        &Json::Bool(true)
    );
    client.close();
}

#[test]
fn struct_impl_blocks_from_declarations_types_values_and_receivers() {
    let mut client = start(&[(URI, MAIN)]);
    let both = local(MAIN, &POINT_IMPLS);
    for from in [
        ("struct Point", 7),
        ("struct Point", 11),
        ("p: Point", 3),
        ("p: Point", 0),
        ("p.x + a.y", 0),
        ("type Alias", 5),
        ("a: Alias", 3),
        ("a: Alias", 0),
        ("a.y + s.v", 0),
        ("ORIGIN: Point", 0),
        ("ORIGIN.x", 0),
        ("Point { x: 0, y: 0 }", 0),
        ("self.x += other.x", 0),
        ("self.y += 1", 0),
        ("other: &Self", 0),
        ("other: &Self", 8),
        ("other.x }", 0),
        POINT_IMPLS[0],
        POINT_IMPLS[1],
    ] {
        finds(&mut client, URI, MAIN, from, &both);
    }
    let solo = local(MAIN, &[("impl Solo", 5)]);
    for from in [
        ("struct Solo", 7),
        ("s: Solo", 3),
        ("s: Solo", 0),
        ("s.v + b.v", 0),
        ("self.v += 1", 0),
        ("impl Solo", 5),
    ] {
        finds(&mut client, URI, MAIN, from, &solo);
    }
    client.close();
}

#[test]
fn enum_impl_blocks_from_declarations_variants_and_values() {
    let mut client = start(&[(URI, MAIN)]);
    let mode = local(MAIN, &[("impl Mode", 5)]);
    for from in [
        ("enum Mode", 5),
        ("Idle, Run }", 0),
        ("Idle, Run }", 6),
        ("mode: Mode", 6),
        ("mode: Mode", 0),
        ("match mode", 6),
        ("Mode::Idle =>", 0),
        ("Mode::Idle =>", 6),
        ("Mode::Run =>", 6),
        ("impl Mode", 5),
    ] {
        finds(&mut client, URI, MAIN, from, &mode);
    }
    let choice = local(MAIN, &[("impl Choice", 5)]);
    for from in [
        ("enum Choice", 5),
        ("Some(u32) }", 0),
        ("sel: Choice", 5),
        ("sel: Choice", 0),
        ("Choice::Some(got)", 0),
        ("Choice::Some(got)", 8),
        ("= sel {", 2),
    ] {
        finds(&mut client, URI, MAIN, from, &choice);
    }
    client.close();
}

#[test]
fn const_generic_impl_blocks_from_the_struct_its_alias_and_typed_values() {
    let mut client = start(&[(URI, GENERIC)]);
    let ring = local(GENERIC, &[("Ring<N> {", 0)]);
    for from in [
        ("struct Ring", 7),
        ("type Ring4", 5),
        ("= Ring<4>", 2),
        ("r: Ring4", 3),
        ("r: Ring4", 0),
        ("w: Ring<4>", 3),
        ("w: Ring<4>", 0),
        ("r.slots[0]", 0),
        ("w.slots[1]", 0),
        ("self.slots[0]", 0),
        ("Ring<N> {", 0),
    ] {
        finds(&mut client, URI, GENERIC, from, &ring);
    }
    client.close();
}

#[test]
fn impl_blocks_of_imported_types_are_found_from_the_library_and_its_importers() {
    let mut client = start(&[(TYPES_URI, TYPES), (USER_URI, USER), (ALIASED_URI, ALIASED)]);
    let point = [location(TYPES_URI, TYPES, ("impl Point", 5))];
    for from in [("struct Point", 7), ("impl Point", 5), ("self.x += 1", 0)] {
        finds(&mut client, TYPES_URI, TYPES, from, &point);
    }
    for from in [("p: Point", 3), ("p: Point", 0), ("p.y += p.x", 0)] {
        finds(&mut client, USER_URI, USER, from, &point);
    }
    for from in [("q: geo::Point", 8), ("q: geo::Point", 0), ("q.x += 1", 0)] {
        finds(&mut client, ALIASED_URI, ALIASED, from, &point);
    }
    for from in [("enum Mode", 5), ("Idle, Run", 0)] {
        finds(&mut client, TYPES_URI, TYPES, from, &[]);
    }
    for from in [("mode: Mode", 6), ("mode: Mode", 0)] {
        finds(&mut client, USER_URI, USER, from, &[]);
    }
    client.close();
}

#[test]
fn impl_blocks_written_in_open_importers_are_found_from_every_file() {
    let mut client = start(&[(TYPES_URI, TYPES), (USER_URI, USER)]);
    for (uri, text) in [(EXT_URI, EXT), (QUALIFIED_URI, QUALIFIED)] {
        client.open(uri, text);
        client.result("textDocument/documentSymbol", doc(uri));
        let codes: Vec<_> = client.diagnostics[uri]
            .array()
            .unwrap()
            .iter()
            .map(|d| field(d, "code").str().unwrap().to_owned())
            .collect();
        assert!(
            codes.iter().all(|code| code == "R-WF-018"),
            "{uri}: {codes:?}"
        );
    }
    let point = [
        location(EXT_URI, EXT, ("impl Point", 5)),
        location(QUALIFIED_URI, QUALIFIED, ("impl geo::Point", 10)),
        location(TYPES_URI, TYPES, ("impl Point", 5)),
    ];
    let mode = [location(EXT_URI, EXT, ("impl Mode", 5))];
    finds(&mut client, TYPES_URI, TYPES, ("struct Point", 7), &point);
    finds(&mut client, TYPES_URI, TYPES, ("impl Point", 5), &point);
    finds(&mut client, TYPES_URI, TYPES, ("enum Mode", 5), &mode);
    finds(&mut client, TYPES_URI, TYPES, ("Idle, Run", 6), &mode);
    finds(&mut client, USER_URI, USER, ("p: Point", 0), &point);
    finds(&mut client, USER_URI, USER, ("mode: Mode", 0), &mode);
    for from in [
        ("p: Point", 3),
        ("p: Point", 0),
        ("impl Point", 5),
        ("p.y += p.x", 0),
    ] {
        finds(&mut client, EXT_URI, EXT, from, &point);
    }
    finds(&mut client, EXT_URI, EXT, ("impl Mode", 5), &mode);
    for from in [
        ("q: geo::Point", 8),
        ("q: geo::Point", 0),
        ("impl geo::Point", 10),
        ("q.x += 1", 0),
    ] {
        finds(&mut client, QUALIFIED_URI, QUALIFIED, from, &point);
    }
    client.close();
}

#[test]
fn same_named_types_in_unrelated_files_keep_their_own_impl_blocks() {
    let mut client = start(&[
        (URI, MAIN),
        (OTHER_URI, OTHER),
        (TYPES_URI, TYPES),
        (USER_URI, USER),
    ]);
    let main = local(MAIN, &POINT_IMPLS);
    let other = [location(OTHER_URI, OTHER, ("impl Point", 5))];
    let library = [location(TYPES_URI, TYPES, ("impl Point", 5))];
    for from in [("struct Point", 7), ("p: Point", 0), POINT_IMPLS[0]] {
        finds(&mut client, URI, MAIN, from, &main);
    }
    for from in [("struct Point", 7), ("p: Point", 0), ("impl Point", 5)] {
        finds(&mut client, OTHER_URI, OTHER, from, &other);
    }
    finds(&mut client, TYPES_URI, TYPES, ("struct Point", 7), &library);
    finds(&mut client, USER_URI, USER, ("p: Point", 0), &library);
    client.close();
}

#[test]
fn types_without_impl_blocks_and_non_type_positions_return_nothing() {
    let mut client = start(&[(URI, MAIN)]);
    for from in [
        ("struct Bare", 7),
        ("b: Bare", 3),
        ("b: Bare", 0),
        ("b.v + ORIGIN", 0),
        ("enum Lone", 5),
        ("One }", 0),
        ("lone: Lone", 0),
        ("lone: Lone", 6),
        ("u: u32", 0),
        ("u: u32", 3),
        ("u += p.x", 0),
        ("x: u32, y: u32 }\nstruct Solo", 0),
        ("struct Point", 12),
        ("p.x + a.y", 2),
        ("fn main", 3),
        ("fn main", 0),
        ("fn copy", 3),
        ("struct Point", 0),
        ("impl Point", 0),
        ("enum Mode", 0),
        ("match mode", 0),
        ("edition", 0),
        ("\"2027\"", 1),
        (" u += p.x", 0),
        (" += p.x", 0),
        ("+= p.x", 0),
    ] {
        finds(&mut client, URI, MAIN, from, &[]);
    }
    client.close();
}

#[test]
fn unopened_documents_and_out_of_range_positions_return_nothing() {
    let mut client = start(&[(URI, MAIN)]);
    let inside = offset(MAIN, ("struct Point", 7));
    assert_eq!(
        client.result(
            METHOD,
            at("file:///implementation/missing.rc", MAIN, inside)
        ),
        Json::Array(vec![])
    );
    for (line, character) in [(999_999, 0), (1, 999_999), (MAIN.lines().count() + 1, 0)] {
        let mut params = doc(URI);
        put(
            &mut params,
            "position",
            object([("line", number(line)), ("character", number(character))]),
        );
        assert_eq!(
            client.result(METHOD, params),
            Json::Array(vec![]),
            "{line}:{character}"
        );
    }
    client.close();
}

#[test]
fn malformed_params_are_invalid() {
    let mut client = start(&[(URI, MAIN)]);
    let good = position(MAIN, offset(MAIN, ("struct Point", 7)));
    let mut no_uri = object([("textDocument", object([]))]);
    put(&mut no_uri, "position", good.clone());
    let mut bad_document = object([("textDocument", Json::Null)]);
    put(&mut bad_document, "position", good.clone());
    let mut bad_position = doc(URI);
    put(&mut bad_position, "position", string("top"));
    let mut negative = doc(URI);
    put(
        &mut negative,
        "position",
        object([("line", number(-1)), ("character", number(0))]),
    );
    let mut half = doc(URI);
    put(&mut half, "position", object([("line", number(1))]));
    for params in [
        doc(URI),
        object([("position", good)]),
        object([]),
        no_uri,
        bad_document,
        bad_position,
        negative,
        half,
        string("invalid"),
        number(-1),
    ] {
        invalid(&client.request(METHOD, params.clone()));
    }
    finds(
        &mut client,
        URI,
        MAIN,
        ("struct Point", 7),
        &local(MAIN, &POINT_IMPLS),
    );
    client.close();
}
