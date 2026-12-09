use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
type ModeAlias = Mode
struct Cfg { mode: Mode, val: u8 }
";

const SHAPES: &str = "struct Holder { t: ([Mode; 2], bool) }
const N = 2
const fn keep(x: ([Mode; 2], bool)) -> ([ModeAlias; N], bool) { let y: ([Mode; N], bool) = x; y }
const fn first<const K: u32>(x: ([Mode; K], bool)) -> Mode { x.0[0] }
const fn fill<const K: u32>(v: Mode) -> ([Mode; K], bool) { ([v; K], true) }
const T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)
const F: ([ModeAlias; 2], bool) = ([Mode::A, Mode::B], true)
const K: ([Mode; N], bool) = keep(F)
const H: ([ModeAlias; 3], bool) = fill::<3>(first(T))
const SAME: bool = T == F && K == T && keep(T) == F
const assert SAME
x: u32
plain: ([Mode; 2], bool)
named: ([ModeAlias; N], bool)
hold: Holder
fn take(v: &mut ([Mode; 2], bool)) { v.1 ^= 1 }
fn give(v: &mut ([ModeAlias; 2], bool)) { v.1 ^= 1 }
fn main() {
  cant take(&mut named)
  cant give(&mut plain)
  cant give(&mut hold.t)
  if SAME { x += 1 }
  if T.0[1] == F.0[1] { x += 2 }
  if K.0[0] == Mode::A { x += 4 }
  if H.0[2] == first(F) { x += 8 }
  if plain.1 == named.1 { x += 16 }
  if hold.t.1 { x += 32 }
}
// run: {} -> { x = 63, plain.1 = 1, named.1 = 1, hold.t.1 = 1 }
";

const READS: &str = "const M: (Mode, u8) = (Mode::B, 1)
const T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)
const C: Cfg = Cfg { mode: Mode::B, val: 7 }
const ROW: [Mode; 2] = [Mode::A, Mode::B]
const GRID: [[Mode; 2]; 2] = [[Mode::A, Mode::B], [Mode::B, Mode::A]]
const E: Mode = Mode::B
x: u32
i: u32
mv: Mode
fn main() {
  if M.0 == Mode::B { x += 1 }
  if M.0 != Mode::A { x += 2 }
  if T.0[1] == Mode::B { x += 4 }
  if T.0[i] == Mode::B { x += 8 }
  if C.mode == Mode::B { x += 16 }
  if ROW[i] == Mode::B { x += 32 }
  if GRID[i][0] == Mode::B { x += 64 }
  if E == T.0[i] { x += 128 }
  if M.0 == mv { x += 256 }
  if mv != ROW[i] { x += 512 }
  if (M.0) == ModeAlias::B && T.0[i] != Mode::A { x += 1024 }
  with { let e = M.0 } do { if e == Mode::B { x += 2048 } }
  with { let e = T.0[i] } do { if e == mv { x += 4096 } }
  with { let e: Mode = ROW[i] } do { if e == C.mode { x += 8192 } }
  with { let c: Cfg = C } do { if c.mode == E { x += 16384 } }
}
// run: {} -> { x = 22551 }
// run: { i = 1 } -> { x = 28415, i = 1 }
// run: { i = 1, mv.tag = 1 } -> { x = 32255, i = 1, mv.tag = 1 }
// run: { i = 2 } -> stop SAssert
";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
type Kind = Mode
const M: (Mode, u8) = (Mode::B, 1)
const T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)
const K: ([Kind; 2], bool) = T
const fn flip(x: ([Mode; 2], bool)) -> ([Mode; 2], bool) { ([x.0[1], x.0[0]], x.1) }
";

const IMPORTER: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B }
const L: ([lib::Mode; 2], bool) = lib::flip(lib::T)
const A: ([lib::Kind; 2], bool) = lib::T
const SAME: bool = lib::K == lib::T && A == lib::flip(L)
const assert SAME
x: u32
i: u32
held: ([lib::Mode; 2], bool)
fn main() {
  if lib::M.0 == lib::Mode::B { x += 1 }
  if lib::T.0[i] == lib::Mode::B { x += 2 }
  if L.0[i] == lib::Mode::B { x += 4 }
  if A.0[1] == lib::M.0 { x += 8 }
  if SAME { x += 16 }
  with { let e = lib::T.0[i] } do { if e != L.0[i] { x += 32 } }
  if held.1 { x += 64 }
}
// run: {} -> { x = 61 }
// run: { i = 1 } -> { x = 59, i = 1 }
// run: { i = 2 } -> stop SAssert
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

fn rejects(tag: &str, head: &str, body: &str, messages: &[&str]) {
    let source = format!(
        "{HEAD}{head}\nconst M: (Mode, u8) = (Mode::B, 1)\nconst T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)\nconst G: (Tagged, u8) = (Tagged::On(3), 1)\nx: u32\ni: u32\nsec: secret u32\nmv: Mode\nfn main() {{\n  {body}\n}}\n"
    );
    let file = Temp::with(tag, &source);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
    let seen = format!("{}{}", result.out, result.err);
    for message in messages {
        assert!(seen.contains(message), "{body}: {seen}");
    }
}

#[test]
fn enum_tuple_reads_plain_and_aliased_shapes_are_one_type() {
    let file = Temp::with("enum-tuple-shapes.rc", &format!("{HEAD}{SHAPES}"));
    let path = file.path().to_str().unwrap();
    passes(path);
    let rust = consts(path, "rust");
    for line in [
        "pub const T: ([u32; 2], bool) = ([0, 1], true);\n",
        "pub const F: ([u32; 2], bool) = ([0, 1], true);\n",
        "pub const K: ([u32; 2], bool) = ([0, 1], true);\n",
        "pub const H: ([u32; 3], bool) = ([0, 0, 0], true);\n",
        "pub const SAME: bool = true;\n",
    ] {
        assert!(rust.contains(line), "{line}\n{rust}");
    }
    let c = consts(path, "c");
    let shape = "static const struct { uint32_t _0[2]; bool _1; }";
    for name in ["T", "F", "K"] {
        let line = format!("{shape} kernel_{name} = {{ {{ 0u, 1u }}, true }};\n");
        assert!(c.contains(&line), "{line}\n{c}");
    }
}

#[test]
fn enum_tuple_reads_run_on_mir_and_emulator() {
    let file = Temp::with("enum-tuple-reads.rc", &format!("{HEAD}{READS}"));
    passes(file.path().to_str().unwrap());
}

#[test]
fn enum_tuple_reads_cross_module_boundaries() {
    let dir = Dir::new("enum-tuple-read-imports");
    dir.write("lib.rc", LIB);
    let main = dir.write("main.rc", IMPORTER);
    passes(&main);
    let rust = consts(&main, "rust");
    for line in [
        "pub const L: ([u32; 2], bool) = ([1, 0], true);\n",
        "pub const A: ([u32; 2], bool) = ([0, 1], true);\n",
        "pub const SAME: bool = true;\n",
    ] {
        assert!(rust.contains(line), "{line}\n{rust}");
    }
    let library = recant(&["check", &dir.write("only.rc", LIB), "--library"]);
    assert_eq!(library.code, Exit::Ok, "{library:?}");
}

#[test]
fn enum_tuple_reads_keep_enum_types_apart() {
    let other = "cannot compare enum `Mode` with enum `Other`";
    let plain = "cannot compare enum `Mode` with a value that is not a `Mode`";
    let scalar = "expected a scalar value, found enum `Mode`";
    for (tag, body, messages) in [
        ("other", "if M.0 == Other::X { x += 1 }", &[other][..]),
        ("other-index", "if T.0[i] == Other::Y { x += 1 }", &[other]),
        ("other-variable", "if mv == Other::X { x += 1 }", &[other]),
        ("literal", "if M.0 == 1 { x += 1 }", &[plain]),
        ("literal-left", "if 1 == T.0[i] { x += 1 }", &[plain]),
        ("word", "if M.0 == x { x += 1 }", &[plain]),
        ("field", "if mv == M.1 { x += 1 }", &[plain]),
        ("update", "x += M.0", &["R-WF-027"]),
        ("update-index", "x += T.0[i]", &["R-WF-027"]),
        ("cast", "x += M.0 as u32", &[scalar]),
        (
            "order",
            "if M.0 < Mode::B { x += 1 }",
            &["support only `==` and `!=`"],
        ),
        ("not", "if !M.0 { x += 1 }", &[scalar]),
        ("index", "x += T.0[M.0] as u32", &[scalar]),
        (
            "let-typed",
            "with { let e: u32 = M.0 } do { x += e }",
            &[scalar],
        ),
        ("let-use", "with { let e = M.0 } do { x += e }", &[scalar]),
        (
            "let-other",
            "with { let e = M.0 } do { if e == Other::X { x += 1 } }",
            &[other],
        ),
        (
            "secret-index",
            "if T.0[sec] == Mode::B { x += 1 }",
            &["R-SEC-001", "constant array lookup reads secret `sec`"],
        ),
        (
            "bounds",
            "if T.0[2] == Mode::B { x += 1 }",
            &["R-WF-017", "out of bounds"],
        ),
        (
            "tagged",
            "if G.0 == Tagged::Off { x += 1 }",
            &["R-WF-017", "expected a scalar constant field"],
        ),
        (
            "tagged-mode",
            "if G.0 == Mode::B { x += 1 }",
            &["R-WF-017", "expected a scalar constant field"],
        ),
        (
            "whole",
            "if T.0 == Mode::B { x += 1 }",
            &["R-WF-017", "expected a scalar constant field"],
        ),
    ] {
        rejects(&format!("enum-tuple-read-{tag}.rc"), "", body, messages);
    }
    let folded = "const fn id(v: u32) -> u32 { v }";
    for (tag, body, message) in [
        ("other", "if M.0 == Other::X { x += 1 }", other),
        (
            "literal",
            "if M.0 == 1 { x += 1 }",
            "cannot compare a value of enum `Mode` with a non-enum value",
        ),
        ("index", "if T.0[i] == Other::Y { x += 1 }", other),
        ("let", "with { let e = M.0 } do { x += e }", scalar),
    ] {
        rejects(
            &format!("enum-tuple-read-folded-{tag}.rc"),
            folded,
            body,
            &[message],
        );
    }
}
