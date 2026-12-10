#![doc = "Enum variants and inferred const, let, and pattern types through LSP stdio textDocument/typeDefinition."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///type-definition-v2/main.rc";
const TYPES_URI: &str = "file:///type-definition-v2/types.rc";
const METHOD: &str = "textDocument/typeDefinition";

const TYPES: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Choice { None, Some(u32) }
enum Mode { Idle, Run }
enum Shape { Nil, Dot(Point), Wide { at: Point, w: u64 } }
const ORIGIN = Point { x: 0, y: 0 }
const fn mk(v: u32) -> Point { Point { x: v, y: v } }
";

const LOCAL: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Mode { Idle, Run }
enum Choice { None, Some(u32) }
enum Shape { Nil, Dot(Point), Wide { at: Point, w: u64 } }
type Alias = Point
const P = Point { x: 1, y: 2 }
const M = Mode::Run
const C = Choice::Some(1)
const AGAIN = M
const SW = Shape::Wide { at: P, w: 1 }
const PTS = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const N = 5
const PAIR = (1, 2)
const MIXED = (Point { x: 1, y: 2 }, 3)
const UNWRAPPED = Choice::Some(1).unwrap_or(0)
a: Alias
mode: Mode
sel: Choice
x: u32
const fn make() -> Point { Point { x: 1, y: 2 } }
const fn pick() -> Choice { Choice::Some(4) }
const fn body(s: Shape, pts: [Point; 2]) -> u32 {
let lit = Point { x: 1, y: 2 }
let made = make()
let moved = made.shift(1)
let ch = Choice::Some(1)
let md = Mode::Run
let wide = Shape::Wide { at: lit, w: 2 }
let same = md
let got = pick()
let idx = pts[0]
let both = (lit, 7)
let fld = both.0
let (dp, _) = both
let Point { x: dx, y: dy } = lit
let pair = (1, 2)
let num = 5
let mut acc: u32 = 0
for it in pts {
acc += it.x
}
if let Shape::Dot(ip) = s {
acc += ip.x
}
acc += match s { Shape::Wide { at, w } => at.x, Shape::Dot(mp) => mp.y, Shape::Nil => 0 }
acc + lit.x + made.x + moved.x + idx.x + fld.x + dp.x + dx + dy + pair.0 + num
}
impl Point {
const UNIT = Point { x: 1, y: 1 }
const AXES = [Point { x: 1, y: 0 }, Point { x: 0, y: 1 }]
const KIND = Mode::Idle
const DIMS = 2
const fn shift(self, d: u32) -> Self { Point { x: self.x + d, y: self.y } }
}
impl Choice {
const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(inner) => inner, Self::None => d } }
}
fn main() {
match mode { Mode::Idle => { x += 1 }, Mode::Run => { x += 2 } }
if let Choice::Some(v) = sel { x += v }
x += P.x + PTS[0].x + Point::UNIT.x + N
}
";

type Mark<'a> = (&'a str, usize);

fn start() -> Client {
    let mut client = Client::start();
    client.initialize();
    client.open(TYPES_URI, TYPES);
    client
}

fn quiet(client: &mut Client, text: &str) {
    client.open(URI, text);
    client.result("textDocument/documentSymbol", doc(URI));
    assert_eq!(client.diagnostics[URI], Json::Array(vec![]), "{text}");
}

fn ask(client: &mut Client, text: &str, (needle, shift): Mark) -> Json {
    let offset = text.find(needle).unwrap_or_else(|| panic!("{needle}")) + shift;
    client.result(METHOD, at(URI, text, offset))
}

fn jumps(client: &mut Client, text: &str, from: Mark, to: (&str, &str, &str)) {
    let (uri, target, needle) = to;
    let found = ask(client, text, from);
    assert_ne!(found, Json::Null, "{from:?}");
    assert_eq!(field(&found, "uri").str(), Some(uri), "{from:?}: {found:?}");
    let start = target.find(needle).unwrap_or_else(|| panic!("{needle}"));
    let name = needle
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap();
    assert_eq!(
        field(&found, "range"),
        &object([
            ("start", position(target, start)),
            ("end", position(target, start + name.len())),
        ]),
        "{from:?}"
    );
}

fn all(client: &mut Client, text: &str, to: (&str, &str), cases: &[(Mark, &str)]) {
    for (from, needle) in cases {
        jumps(client, text, *from, (to.0, to.1, needle));
    }
}

fn nothing(client: &mut Client, text: &str, cases: &[Mark]) {
    for from in cases {
        assert_eq!(ask(client, text, *from), Json::Null, "{from:?}");
    }
}

#[test]
fn local_variants_jump_to_their_enum_at_declarations_and_references() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("Idle, Run", 0), "Mode {"),
            (("Idle, Run", 6), "Mode {"),
            (("None, Some(u32)", 0), "Choice {"),
            (("None, Some(u32)", 6), "Choice {"),
            (("Nil, Dot", 0), "Shape {"),
            (("Dot(Point)", 0), "Shape {"),
            (("Wide { at: Point", 0), "Shape {"),
            (("M = Mode::Run", 10), "Mode {"),
            (("C = Choice::Some", 12), "Choice {"),
            (("Choice::Some(1).unwrap_or", 8), "Choice {"),
            (("-> Choice { Choice::Some(4)", 20), "Choice {"),
            (("ch = Choice::Some", 13), "Choice {"),
            (("md = Mode::Run", 11), "Mode {"),
            (("wide = Shape::Wide", 14), "Shape {"),
            (("Shape::Dot(ip)", 7), "Shape {"),
            (("Shape::Wide { at, w }", 7), "Shape {"),
            (("Shape::Dot(mp)", 7), "Shape {"),
            (("Shape::Nil =>", 7), "Shape {"),
            (("KIND = Mode::Idle", 13), "Mode {"),
            (("Self::Some(inner)", 6), "Choice {"),
            (("Self::None => d", 6), "Choice {"),
            (("Mode::Idle => {", 6), "Mode {"),
            (("Mode::Run => {", 6), "Mode {"),
            (("Choice::Some(v)", 8), "Choice {"),
        ],
    );
    client.close();
}

#[test]
fn imported_variants_jump_into_the_library_for_bare_and_aliased_imports() {
    let mut client = start();
    for (import, pre) in [
        ("import \"types.rc\"", ""),
        ("import \"types.rc\" as t", "t::"),
    ] {
        let text = format!(
            "edition \"2027\"
{import}
const K = {pre}Choice::Some(3)
const R = {pre}Mode::Run
const W = {pre}Shape::Wide {{ at: {pre}ORIGIN, w: 1 }}
mode: {pre}Mode
sel: {pre}Choice
x: u32
const fn f(s: {pre}Shape) -> u32 {{
let pick = {pre}Choice::Some(1)
let run = {pre}Mode::Run
let wd = {pre}Shape::Wide {{ at: {pre}ORIGIN, w: 2 }}
if let {pre}Shape::Dot(ip) = s {{
ip.x
}} else {{
match s {{ {pre}Shape::Wide {{ at, w }} => at.y, _ => 0 }}
}}
}}
fn main() {{
match mode {{ {pre}Mode::Idle => {{ x += 1 }}, {pre}Mode::Run => {{ x += 2 }} }}
if let {pre}Choice::Some(v) = sel {{ x += v }}
}}
"
        );
        quiet(&mut client, &text);
        all(
            &mut client,
            &text,
            (TYPES_URI, TYPES),
            &[
                (("Choice::Some(3)", 8), "Choice {"),
                (("Mode::Run\n", 6), "Mode {"),
                (("Shape::Wide { at: ", 7), "Shape {"),
                (("Choice::Some(1)", 8), "Choice {"),
                (("Shape::Dot(ip)", 7), "Shape {"),
                (("Shape::Wide { at, w }", 7), "Shape {"),
                (("Mode::Idle =>", 6), "Mode {"),
                (("Mode::Run =>", 6), "Mode {"),
                (("Choice::Some(v)", 8), "Choice {"),
                (("K =", 0), "Choice {"),
                (("R =", 0), "Mode {"),
                (("W =", 0), "Shape {"),
                (("pick =", 0), "Choice {"),
                (("run =", 0), "Mode {"),
                (("wd =", 0), "Shape {"),
                (("ip) = s", 0), "Point {"),
                (("ip.x", 0), "Point {"),
                (("at, w", 0), "Point {"),
                (("at.y", 0), "Point {"),
            ],
        );
        nothing(&mut client, &text, &[("v) = sel", 0), ("x += v", 5)]);
    }
    client.close();
}

#[test]
fn duplicate_enum_names_keep_each_variant_in_its_own_enum() {
    let text = "edition \"2027\"
enum Mode { Idle, Run }
enum Mode { Stop(u32), Go { n: u32 } }
fn main() {}
";
    let mut client = start();
    client.open(URI, text);
    all(
        &mut client,
        text,
        (URI, text),
        &[
            (("Idle, Run", 0), "Mode { Idle"),
            (("Idle, Run", 6), "Mode { Idle"),
            (("Stop(u32)", 0), "Mode { Stop"),
            (("Go { n", 0), "Mode { Stop"),
        ],
    );
    client.close();
}

#[test]
fn const_fn_let_bindings_infer_struct_and_enum_types() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("lit =", 0), "Point {"),
            (("lit.x +", 0), "Point {"),
            (("made =", 0), "Point {"),
            (("made.x", 0), "Point {"),
            (("moved =", 0), "Point {"),
            (("moved.x", 0), "Point {"),
            (("ch =", 0), "Choice {"),
            (("md =", 0), "Mode {"),
            (("wide =", 0), "Shape {"),
            (("same =", 0), "Mode {"),
            (("got =", 0), "Choice {"),
            (("idx =", 0), "Point {"),
            (("idx.x", 0), "Point {"),
            (("fld =", 0), "Point {"),
            (("fld.x", 0), "Point {"),
        ],
    );
    client.close();
}

#[test]
fn const_fn_loops_and_patterns_infer_record_types() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("it in pts", 0), "Point {"),
            (("it.x", 0), "Point {"),
            (("ip) = s", 0), "Point {"),
            (("ip.x", 0), "Point {"),
            (("at, w }", 0), "Point {"),
            (("at.x", 0), "Point {"),
            (("mp) =>", 0), "Point {"),
            (("mp.y", 0), "Point {"),
            (("dp, _", 0), "Point {"),
            (("dp.x", 0), "Point {"),
        ],
    );
    nothing(
        &mut client,
        LOCAL,
        &[
            ("at, w }", 4),
            ("x: dx", 3),
            ("y: dy", 3),
            ("inner) =>", 0),
            ("v) = sel", 0),
        ],
    );
    client.close();
}

#[test]
fn top_level_and_associated_consts_infer_struct_enum_and_array_types() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("P =", 0), "Point {"),
            (("P.x", 0), "Point {"),
            (("M =", 0), "Mode {"),
            (("C =", 0), "Choice {"),
            (("AGAIN =", 0), "Mode {"),
            (("SW =", 0), "Shape {"),
            (("PTS =", 0), "Point {"),
            (("PTS[0]", 0), "Point {"),
            (("UNIT =", 0), "Point {"),
            (("UNIT.x", 0), "Point {"),
            (("AXES =", 0), "Point {"),
            (("KIND =", 0), "Mode {"),
        ],
    );
    for (import, pre) in [
        ("import \"types.rc\"", ""),
        ("import \"types.rc\" as t", "t::"),
    ] {
        let text = format!(
            "edition \"2027\"
{import}
struct Local {{ n: u32 }}
const Q = {pre}Point {{ x: 1, y: 2 }}
const QS = [{pre}Point {{ x: 1, y: 2 }}]
const O = {pre}ORIGIN
x: u32
const fn f() -> u32 {{
let got = {pre}mk(2)
got.x
}}
impl Local {{
const HOME = {pre}Point {{ x: 0, y: 0 }}
const MODE = {pre}Mode::Idle
}}
fn main() {{
x += Q.x + QS[0].x + O.x
}}
"
        );
        quiet(&mut client, &text);
        all(
            &mut client,
            &text,
            (TYPES_URI, TYPES),
            &[
                (("Q =", 0), "Point {"),
                (("Q.x", 0), "Point {"),
                (("QS =", 0), "Point {"),
                (("QS[0]", 0), "Point {"),
                (("O =", 0), "Point {"),
                (("O.x", 0), "Point {"),
                (("got =", 0), "Point {"),
                (("got.x", 0), "Point {"),
                (("HOME =", 0), "Point {"),
                (("MODE =", 0), "Mode {"),
            ],
        );
    }
    client.close();
}

#[test]
fn scalars_and_synthetic_tuples_stay_null_and_aliases_keep_their_alias() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    nothing(
        &mut client,
        LOCAL,
        &[
            ("N = 5", 0),
            ("+ N\n", 2),
            ("PAIR =", 0),
            ("MIXED =", 0),
            ("UNWRAPPED =", 0),
            ("DIMS =", 0),
            ("both =", 0),
            ("pair =", 0),
            ("pair.0", 0),
            ("num =", 0),
            ("num\n", 0),
            ("acc:", 0),
            ("x: u32\nconst fn make", 0),
            ("make()\nlet moved", 0),
            ("2027", 0),
        ],
    );
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("a: Alias", 0), "Alias ="),
            (("a: Alias", 3), "Alias ="),
            (("mode: Mode", 0), "Mode {"),
            (("sel: Choice", 0), "Choice {"),
            (("s: Shape", 0), "Shape {"),
            (("pts: [Point; 2]", 0), "Point {"),
            (("self.x + d", 0), "Point {"),
        ],
    );
    client.close();
}

#[test]
fn incomplete_sources_answer_without_panicking_and_shut_down_cleanly() {
    let mut client = start();
    for text in [
        "edition \"2027\"\nenum Mode { Idle, Run",
        "edition \"2027\"\nenum Mode { Idle, Run(",
        "edition \"2027\"\nenum Mode {",
        "edition \"2027\"\nstruct Point { x: u32,\nenum Mode { Idle, Run }\nconst M = Mode::",
        "edition \"2027\"\nenum Mode { Idle, Run }\nconst M = Mode::Run(\nconst fn f() -> u32 { let md = Mode::Run {",
        "edition \"2027\"\nstruct Point { x: u32 }\nconst fn f() -> u32 { let p = Point { x: \nlet (q, _) = (p, \nfor it in [p",
        "edition \"2027\"\nenum Mode { Idle, Run }\nfn main() { match mode { Mode::Idle => ",
        "enum { , }\nconst = ::\nlet = (",
        "",
    ] {
        client.open(URI, text);
        for offset in 0..=text.len() {
            if !text.is_char_boundary(offset) {
                continue;
            }
            let found = client.result(METHOD, at(URI, text, offset));
            assert!(
                found == Json::Null || field(&found, "uri").str() == Some(URI),
                "{text}@{offset}: {found:?}"
            );
        }
    }
    let text = "edition \"2027\"\nenum Mode { Idle, Run }\nconst M = Mode::Run\nconst fn f() -> u32 { let md = Mode::";
    client.open(URI, text);
    all(
        &mut client,
        text,
        (URI, text),
        &[(("Idle, Run", 0), "Mode {"), (("Idle, Run", 6), "Mode {")],
    );
    client.close();
}
