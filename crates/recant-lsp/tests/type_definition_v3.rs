#![doc = "Turbofish variants, parenthesized, if, and match initializers through LSP stdio textDocument/typeDefinition."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///type-definition-v3/main.rc";
const TYPES_URI: &str = "file:///type-definition-v3/types.rc";
const METHOD: &str = "textDocument/typeDefinition";

const TYPES: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Mode { Idle, Run }
enum Choice<const N: u32> { Empty, Data(u32) }
";

const LOCAL: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Mode { Idle, Run }
enum Opt { None, Some(u32) }
enum Choice<const N: u32> { Empty, Data(u32) }
type Alias = Point
const FLAG = true
const PAREN = (Mode::Idle)
const DEEP = ((Opt::Some(1)))
const PT = (Point { x: 1, y: 2 })
const TA = (Mode::Idle)
const TB = (TA)
const IFC = if FLAG { Mode::Idle } else { Mode::Run }
const ELIF = if FLAG { Mode::Idle } else if FLAG { Mode::Run } else { Mode::Idle }
const MAT = match 3 { 0 => Mode::Idle, 1 => { let t = 1; Mode::Run }, _ => Mode::Idle, }
const KC = Choice::<4>::Data(1)
const KX = Choice::<(1 + 2)>::Data(1)
const IFP = if FLAG { Point { x: 1, y: 2 } } else { PT }
const fn body(fl: bool, n: u32, md: Mode, al: Alias) -> u32 {
let k = Choice::<4>::Data(1)
let e = Choice::<4>::Empty
let expr = Choice::<(1 + 2)>::Data(1)
let p = (Choice::<4>::Data(1))
let ps = ((Point { x: 1, y: 2 }))
let a = (Mode::Idle)
let b = (a)
let c = if fl { Mode::Idle } else { Mode::Run }
let ec = if fl { Mode::Idle } else if n == 1 { Mode::Run } else { Mode::Idle }
let il = if let Opt::Some(v) = DEEP { Mode::Idle } else { Mode::Run }
let s = if fl { Point { x: 1, y: 2 } } else { Point { x: 3, y: 4 } }
let mt = match n { 0 => Mode::Idle, 1 => { let t = 1; Mode::Run }, _ => Mode::Idle, }
let ml = match n { 0 => { let t = 1
Mode::Idle }, _ => md }
let pm = if fl { md } else { Mode::Run }
let im = Mode::Idle
let ii = if fl { im } else { Mode::Run }
let ia = if fl { al } else { al }
0
}
impl Opt {
const fn mk(self) -> u32 {
let so = Self::Some(1)
let sn = Self::None
let sp = (Self::Some(2))
0
}
}
fn main() {}
";

const NEGATIVE: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
enum Mode { Idle, Run }
enum Opt { None, Some(u32) }
const FLAG = true
const EQ = Mode::Idle == Mode::Run
const NE = Mode::Idle != Mode::Run
const PEQ = (Mode::Idle) == Mode::Run
const TUP = (Mode::Idle, Mode::Run)
const TUP2 = (Point { x: 1, y: 2 }, 3)
const UNW = (Opt::Some(1)).unwrap_or(0)
const UNW2 = (if FLAG { Opt::Some(1) } else { Opt::None }).unwrap_or(0)
const CAST = (Mode::Idle) as u32
const NOT = !FLAG
const fn body(fl: bool, n: u32) -> u32 {
let bt = (Mode::Idle, Mode::Run)
let bc = (Mode::Idle) == Mode::Run
0
}
impl Opt {
const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(inner) => inner, Self::None => d } }
}
fn main() {}
";

const BROKEN: &str = "edition \"2027\"
enum Mode { Idle, Run }
enum Opt { None, Some(u32) }
const FLAG = true
const SEMI = if FLAG { Mode::Idle; } else { Mode::Run }
const EMPTY = if FLAG { } else { Mode::Run }
const NUM = if FLAG { Mode::Idle } else { 0 }
const MIX = if FLAG { Mode::Idle } else { Opt::None }
const ARM = match 2 { 0 => Mode::Idle, _ => 1 }
const CA = (CB)
const CB = (CA)
const fn body(n: u32) -> u32 {
let x = (x)
let lt = { let t = 1 }
0
}
fn main() {}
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

fn all(client: &mut Client, text: &str, to: (&str, &str), cases: &[(Mark, &str)]) {
    let (uri, target) = to;
    for (from, needle) in cases {
        let found = ask(client, text, *from);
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
}

fn nothing(client: &mut Client, text: &str, cases: &[Mark]) {
    for from in cases {
        assert_eq!(ask(client, text, *from), Json::Null, "{from:?}");
    }
}

#[test]
fn turbofish_variants_and_struct_literals_jump_to_their_type() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("KC =", 0), "Choice<"),
            (("KX =", 0), "Choice<"),
            (("k =", 0), "Choice<"),
            (("e =", 0), "Choice<"),
            (("expr =", 0), "Choice<"),
            (("so =", 0), "Opt {"),
            (("sn =", 0), "Opt {"),
            (("sp =", 0), "Opt {"),
            (("KC = Choice::<4>::Data", 18), "Choice<"),
        ],
    );
    client.close();
}

#[test]
fn imported_turbofish_variants_jump_into_the_library() {
    let text = "edition \"2027\"
import \"types.rc\" as t
const FLAG = true
const IC = t::Choice::<4>::Data(1)
const IFM = if FLAG { t::Mode::Idle } else { t::Mode::Run }
const MTM = match 1 { 0 => t::Mode::Idle, _ => { t::Mode::Run } }
const fn body() -> u32 {
let imp = t::Choice::<4>::Data(1)
let ime = t::Choice::<4>::Empty
let ip = (t::Point { x: 1, y: 2 })
0
}
fn main() {}
";
    let mut client = start();
    quiet(&mut client, text);
    all(
        &mut client,
        text,
        (TYPES_URI, TYPES),
        &[
            (("IC =", 0), "Choice<"),
            (("IFM =", 0), "Mode {"),
            (("MTM =", 0), "Mode {"),
            (("imp =", 0), "Choice<"),
            (("ime =", 0), "Choice<"),
            (("ip =", 0), "Point {"),
        ],
    );
    client.close();
}

#[test]
fn parenthesized_initializers_unwrap_to_the_inner_type() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("PAREN =", 0), "Mode {"),
            (("DEEP =", 0), "Opt {"),
            (("PT =", 0), "Point {"),
            (("TA =", 0), "Mode {"),
            (("TB =", 0), "Mode {"),
            (("(TA)", 1), "Mode {"),
            (("p = (", 0), "Choice<"),
            (("ps =", 0), "Point {"),
            (("a = (", 0), "Mode {"),
            (("b = (", 0), "Mode {"),
        ],
    );
    client.close();
}

#[test]
fn if_and_match_initializers_jump_when_every_branch_agrees() {
    let mut client = start();
    quiet(&mut client, LOCAL);
    all(
        &mut client,
        LOCAL,
        (URI, LOCAL),
        &[
            (("IFC =", 0), "Mode {"),
            (("ELIF =", 0), "Mode {"),
            (("MAT =", 0), "Mode {"),
            (("IFP =", 0), "Point {"),
            (("c = if", 0), "Mode {"),
            (("ec =", 0), "Mode {"),
            (("il =", 0), "Mode {"),
            (("s = if", 0), "Point {"),
            (("mt =", 0), "Mode {"),
            (("ml =", 0), "Mode {"),
            (("pm =", 0), "Mode {"),
            (("ii =", 0), "Mode {"),
            (("ia =", 0), "Alias ="),
            (("al: Alias", 0), "Alias ="),
        ],
    );
    client.close();
}

#[test]
fn comparisons_tuples_postfix_and_casts_have_no_type_definition() {
    let mut client = start();
    quiet(&mut client, NEGATIVE);
    nothing(
        &mut client,
        NEGATIVE,
        &[
            ("EQ =", 0),
            ("NE =", 0),
            ("PEQ =", 0),
            ("TUP =", 0),
            ("TUP2 =", 0),
            ("UNW =", 0),
            ("UNW2 =", 0),
            ("CAST =", 0),
            ("NOT =", 0),
            ("bt =", 0),
            ("bc =", 0),
        ],
    );
    client.close();
}

#[test]
fn mismatched_branches_cycles_and_broken_syntax_return_null() {
    let mut client = start();
    client.open(URI, BROKEN);
    nothing(
        &mut client,
        BROKEN,
        &[
            ("SEMI =", 0),
            ("EMPTY =", 0),
            ("NUM =", 0),
            ("MIX =", 0),
            ("ARM =", 0),
            ("CA =", 0),
            ("CB =", 0),
            ("x = (x)", 0),
            ("lt =", 0),
        ],
    );
    for (text, mark) in [
        (
            "edition \"2027\"\nenum Choice<const N: u32> { Empty }\nconst fn f() -> u32 {\nlet x = Choice::<4\n0\n}\n",
            "x =",
        ),
        (
            "edition \"2027\"\nenum Mode { Idle }\nconst fn f() -> u32 {\nlet y = (Mode::Idle\n0\n}\n",
            "y =",
        ),
        (
            "edition \"2027\"\nenum Mode { Idle }\nconst fn f(fl: bool) -> u32 {\nlet z = if fl { Mode::Idle }\n0\n}\n",
            "z =",
        ),
    ] {
        client.open(URI, text);
        nothing(&mut client, text, &[(mark, 0)]);
    }
    client.close();
}

#[test]
fn duplicate_enum_names_never_fall_back_to_another_enum() {
    let text = "edition \"2027\"
enum Mode { Idle, Run }
enum Mode { Stop(u32), Go { n: u32 } }
const S = (Mode::Stop(1))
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
            (("Stop(u32)", 0), "Mode { Stop"),
            (("Go { n", 0), "Mode { Stop"),
        ],
    );
    client.close();
}
