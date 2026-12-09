use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const HEAD: &str = "edition \"2027\"\nstruct Point { x: u8, y: u8 }\nenum Mode { A, B }\n";

const LOCAL: &str = "const N = 2
type Byte = u8
type Pair = (Point, bool)
type Row = [u8; 4]
type PointAlias = Point
type ModeAlias = Mode
type Deep = (Pair, Byte)
const fn keep(x: (Pair, u8)) -> (Pair, u8) { let y: (Pair, u8) = x; y }
const fn wide(x: ((Point, bool), u8)) -> (Pair, Byte) { x }
const fn narrow(x: (Pair, Byte)) -> ((Point, bool), u8) { x }
const fn head<const K: u32>(x: ([Byte; K], Pair)) -> (Pair, u8) { (x.1, x.0[0]) }
const fn spread<const K: u32>(x: (Pair, Byte)) -> ([Pair; K], Byte) { ([x.0; K], x.1) }
const T: (Byte, u8) = (1, 2)
const P: (Pair, u8) = ((Point { x: 1, y: 2 }, true), 5)
const Q: ((Point, bool), u8) = P
const R: (Row, bool) = ([1, 2, 3, 4], true)
const S: (PointAlias, bool) = (Point { x: 1, y: 2 }, true)
const M: (ModeAlias, u8) = (Mode::A, 1)
const MX: (Mode, u8) = M
const K: (Pair, u8) = keep(narrow(wide(Q)))
const A: [(Pair, u8); N] = [((Point { x: 1, y: 2 }, true), 5), ((Point { x: 3, y: 4 }, false), 6)]
const B: ([Pair; N], u8) = ([(Point { x: 1, y: 2 }, true), (Point { x: 3, y: 4 }, false)], 7)
const C: ([Byte; 2], [PointAlias; 2]) = ([1, 2], [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }])
const D: (Deep, bool) = (((Point { x: 1, y: 2 }, true), 9), true)
const G: (Pair, u8) = head(([4, 5, 6], (Point { x: 7, y: 8 }, true)))
const H: ([Pair; 3], Byte) = spread::<3>(P)
const SAME: bool = P == Q && K == P && M == MX
x: u8
y: u8
fn main() {
  x += T.0 + T.1 + P.0.0.x + Q.1 + R.0[2] + S.0.y + M.1 + MX.1
  y += K.0.0.y + A[1].1 + A[1].0.0.x + B.1 + B.0[1].0.y + C.0[1] + C.1[1].x + D.0.1 + G.1 + G.0.0.x + H.1 + H.0[2].0.y
  if SAME { x += 100 }
  with { let q: (Pair, u8) = Q } do { y += q.1 + q.0.0.x }
}
// run: [0, 0, 0, 0, 0, 0] -> [116, 60, 0, 0, 0, 0]
";

const LIB: &str = "edition \"2027\"
struct Point { x: u8, y: u8 }
const N = 2
type Pair = (Point, bool)
type Byte = u8
type Row = [u8; N]
const LP: (Pair, u8) = ((Point { x: 1, y: 2 }, true), 5)
const LR: (Row, Byte) = ([3, 4], 6)
const fn lmake(v: Byte) -> (Pair, Byte) { ((Point { x: v, y: v }, false), v) }
";

const IMPORTER: &str = "edition \"2027\"
import \"lib.rc\" as lib
const A: (lib::Pair, u8) = lib::LP
const B: (lib::Byte, bool) = (3, true)
const C: ((lib::Point, bool), u8) = A
const D: (lib::Row, lib::Byte) = lib::LR
const fn f(x: (lib::Pair, u8)) -> (lib::Pair, u8) { let y: (lib::Pair, u8) = lib::LP; if x == y { y } else { lib::lmake(9) } }
const E: (lib::Pair, lib::Byte) = f(C)
const SAME: bool = A == C && E == lib::LP
x: u8
fn main() {
  x += A.1 + B.0 + C.0.0.y + D.0[1] + D.1 + E.1
  if SAME { x += 100 }
  with { let q: (lib::Pair, u8) = lib::LP } do { x += q.0.0.x }
}
// run: [0, 0, 0, 0, 0] -> [126, 0, 0, 0, 0]
";

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn passes(path: &str) {
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both"],
        vec!["test", path, "--engine", "both", "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

fn consts(path: &str, lang: &str) -> String {
    let result = recant(&[
        "bindgen", path, "--lang", lang, "--name", "kernel", "--consts",
    ]);
    assert_eq!(result.code, Exit::Ok, "{lang}: {result:?}");
    result.out
}

fn rejects(tag: &str, body: &str, message: &str) {
    let file = Temp::with(tag, &format!("{HEAD}{body}\nfn main() {{ }}\n"));
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
    let seen = format!("{}{}", result.out, result.err);
    assert!(seen.contains(message), "{body}: {seen}");
    assert!(!seen.contains("unknown struct type `S"), "{body}: {seen}");
}

#[test]
fn const_tuple_aliases_run_on_mir_and_emulator() {
    let file = Temp::with("const-tuple-aliases.rc", &format!("{HEAD}{LOCAL}"));
    passes(file.path().to_str().unwrap());
}

#[test]
fn const_tuple_aliases_export_the_expanded_shape() {
    let file = Temp::with("const-tuple-alias-consts.rc", &format!("{HEAD}{LOCAL}"));
    let path = file.path().to_str().unwrap();
    let rust = consts(path, "rust");
    for line in [
        "pub const T: (u8, u8) = (1, 2);\n",
        "pub const P: ((Point, bool), u8) = ((Point { x: 1, y: 2 }, true), 5);\n",
        "pub const Q: ((Point, bool), u8) = ((Point { x: 1, y: 2 }, true), 5);\n",
        "pub const K: ((Point, bool), u8) = ((Point { x: 1, y: 2 }, true), 5);\n",
        "pub const R: ([u8; 4], bool) = ([1, 2, 3, 4], true);\n",
        "pub const S: (Point, bool) = (Point { x: 1, y: 2 }, true);\n",
        "pub const M: (u32, u8) = (0, 1);\n",
        "pub const MX: (u32, u8) = (0, 1);\n",
        "pub const D: (((Point, bool), u8), bool) = (((Point { x: 1, y: 2 }, true), 9), true);\n",
        "pub const G: ((Point, bool), u8) = ((Point { x: 7, y: 8 }, true), 4);\n",
        "pub const SAME: bool = true;\n",
    ] {
        assert!(rust.contains(line), "{line}\n{rust}");
    }
    let c = consts(path, "c");
    let shape = "static const struct { struct { struct { uint8_t x; uint8_t y; } _0; bool _1; } _0; uint8_t _1; }";
    for name in ["P", "Q", "K"] {
        let line = format!("{shape} kernel_{name} = {{ {{ {{ 1u, 2u }}, true }}, 5u }};\n");
        assert!(c.contains(&line), "{line}\n{c}");
    }
    assert!(c.contains("static const struct { uint8_t _0; uint8_t _1; } kernel_T = { 1u, 2u };\n"));
}

#[test]
fn const_tuple_aliases_cross_module_boundaries() {
    let dir = Dir::new("const-tuple-alias-imports");
    dir.write("lib.rc", LIB);
    let main = dir.write("main.rc", IMPORTER);
    passes(&main);
    let rust = consts(&main, "rust");
    for line in [
        "pub const A: ((lib_Point, bool), u8) = ((lib_Point { x: 1, y: 2 }, true), 5);\n",
        "pub const B: (u8, bool) = (3, true);\n",
        "pub const D: ([u8; 2], u8) = ([3, 4], 6);\n",
        "pub const E: ((lib_Point, bool), u8) = ((lib_Point { x: 1, y: 2 }, true), 5);\n",
        "pub const SAME: bool = true;\n",
    ] {
        assert!(rust.contains(line), "{line}\n{rust}");
    }
    let library = recant(&["check", &dir.write("only.rc", LIB), "--library"]);
    assert_eq!(library.code, Exit::Ok, "{library:?}");
}

#[test]
fn const_tuple_aliases_keep_the_secrecy_rules() {
    let fields = "secret constant fields are unsupported";
    for (tag, body) in [
        ("alias", "type SB = secret u8\nconst T: (SB, u8) = (1, 2)"),
        ("inline", "const T: (secret u8, u8) = (1, 2)"),
        (
            "record",
            "type SP = secret Point\nconst T: (SP, u8) = (Point { x: 1, y: 2 }, 1)",
        ),
        (
            "field",
            "struct W { s: secret u8 }\ntype WA = W\nconst T: (WA, u8) = (W { s: 1 }, 1)",
        ),
        (
            "array",
            "type SB = secret u8\ntype SR = [SB; 2]\nconst T: (SR, u8) = ([1, 2], 1)",
        ),
        (
            "nested",
            "type SB = secret u8\ntype ST = (SB, u8)\nconst T: (ST, u8) = ((1, 2), 1)",
        ),
        (
            "parameter",
            "type SB = secret u8\nconst fn f(x: (SB, u8)) -> u8 { x.1 }\nconst T: u8 = f((1, 2))",
        ),
    ] {
        rejects(&format!("const-tuple-alias-secret-{tag}.rc"), body, fields);
    }
    rejects(
        "const-tuple-alias-secret-generic.rc",
        "type SB = secret u8\nconst fn f<const K: u32>(x: (SB, [u8; K])) -> u8 { x.1[0] }\nconst T: u8 = f((1, [2]))",
        "secret constant types are unsupported",
    );
}

#[test]
fn const_tuple_aliases_keep_the_shape_limits() {
    for (tag, body, message) in [
        (
            "unknown",
            "const T: (Nope, u8) = (1, 2)",
            "unknown struct type `Nope`",
        ),
        (
            "unknown-array",
            "type Byte = u8\nconst T: ([Nope; 2], Byte) = ([1, 2], 2)",
            "Nope",
        ),
        (
            "empty",
            "type Row = [u8; 0]\nconst T: (Row, bool) = ([], true)",
            "array types must have length at least 1",
        ),
        (
            "leaves",
            "type Big = [u8; 1024]\nconst T: (Big, u8) = ([0; 1024], 1)",
            "constant record exceeds 1024 scalar leaves",
        ),
        (
            "leaves-inline",
            "const T: ([u8; 1024], u8) = ([0; 1024], 1)",
            "constant record exceeds 1024 scalar leaves",
        ),
        (
            "wide",
            "type A0 = (u8, u8)\ntype A1 = (A0, A0)\ntype A2 = (A1, A1)\ntype A3 = (A2, A2)\ntype A4 = (A3, A3)\ntype A5 = (A4, A4)\ntype A6 = (A5, A5)\ntype A7 = (A6, A6)\ntype A8 = (A7, A7)\ntype A9 = (A8, A8)\ntype A10 = (A9, A9)\nconst fn z(x: (A10, u8)) -> u8 { x.1 }",
            "tuple exceeds the record leaf limit",
        ),
        (
            "mismatch",
            "type Pair = (Point, bool)\nconst T: (Pair, u8) = ((Point { x: 1, y: 2 }, 3), 4)",
            "R-WF-017",
        ),
        (
            "arity",
            "type Pair = (Point, bool)\nconst T: (Pair, u8) = (Point { x: 1, y: 2 }, true, 4)",
            "R-WF-017",
        ),
    ] {
        rejects(&format!("const-tuple-alias-{tag}.rc"), body, message);
    }
}

#[test]
fn const_tuple_aliases_agree_with_the_expanded_spelling() {
    let prelude = "enum Tagged { A(u8), B }\ntype TA = Tagged\ntype Pair = (Point, bool)\ntype Row = [u8; 2]\ntype Kind = Mode\n";
    for (tag, aliased, expanded, value) in [
        ("tagged", "(TA, u8)", "(Tagged, u8)", "(Tagged::B, 1)"),
        ("payload", "(TA, u8)", "(Tagged, u8)", "(Tagged::A(3), 1)"),
        (
            "pair",
            "(Pair, Row)",
            "((Point, bool), [u8; 2])",
            "((Point { x: 1, y: 2 }, true), [1, 2])",
        ),
        (
            "kind",
            "[(Kind, u8); 1]",
            "[(Mode, u8); 1]",
            "[(Mode::B, 1)]",
        ),
        ("short", "(Row, u8)", "([u8; 2], u8)", "([1], 2)"),
        ("scalar", "(Kind, u8)", "(Mode, u8)", "(1, 2)"),
    ] {
        let outcome = |ty: &str| {
            let source = format!("{HEAD}{prelude}const T: {ty} = {value}\nfn main() {{ }}\n");
            let file = Temp::with(&format!("const-tuple-alias-same-{tag}.rc"), &source);
            let result = recant(&["check", file.path().to_str().unwrap()]);
            let lines: Vec<String> = format!("{}{}", result.out, result.err)
                .lines()
                .filter_map(|line| line.split_once(": ").map(|(_, rest)| rest.to_owned()))
                .collect();
            (result.code, lines)
        };
        assert_eq!(outcome(aliased), outcome(expanded), "{tag}");
    }
}
