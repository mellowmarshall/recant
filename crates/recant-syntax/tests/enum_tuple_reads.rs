#![doc = "Unit-enum arrays inside tuples and unit-enum reads from constant tuples, records and arrays."]

use recant_ast::diag::Code;
use recant_syntax::{host_layout, parse_checked};

const HEAD: &str = "enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
type ModeAlias = Mode
struct Cfg { mode: Mode, val: u8 }
const M: (Mode, u8) = (Mode::B, 1)
const T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)
const G: (Tagged, u8) = (Tagged::On(3), 1)
const GA: [Tagged; 1] = [Tagged::Off]
const C: Cfg = Cfg { mode: Mode::B, val: 7 }
const ROW: [Mode; 2] = [Mode::A, Mode::B]
const GRID: [[Mode; 2]; 2] = [[Mode::A, Mode::B], [Mode::B, Mode::A]]
const E: Mode = Mode::B
x: u32
i: u32
j: u32
sec: secret u32
mv: Mode";

fn program(head: &str, body: &str) -> String {
    format!("edition \"2027\"\n{head}\nfn main() {{ {body} }}")
}

#[test]
fn plain_and_aliased_enum_array_tuples_are_one_type() {
    let head = "enum Mode { A, B }
type ModeAlias = Mode
const N = 2
struct Plain { t: ([Mode; 2], bool) }
struct Named { t: ([ModeAlias; N], bool) }
const T: ([Mode; 2], bool) = ([Mode::A, Mode::B], true)
const F: ([ModeAlias; 2], bool) = ([Mode::A, Mode::B], true)
const fn keep(x: ([Mode; 2], bool)) -> ([ModeAlias; N], bool) { let y: ([Mode; N], bool) = x; y }
const fn first<const K: u32>(x: ([Mode; K], bool)) -> Mode { x.0[0] }
const fn fill<const K: u32>(v: Mode) -> ([Mode; K], bool) { ([v; K], true) }
const K: ([Mode; N], bool) = keep(F)
const H: ([ModeAlias; 3], bool) = fill::<3>(first(T))
const SAME: bool = T == F && K == T && keep(T) == F
const assert SAME
plain: ([Mode; 2], bool)
named: ([ModeAlias; N], bool)
p: Plain
q: Named
out: u32
fn take(v: &mut ([Mode; 2], bool)) { v.1 ^= 1 }
fn give(v: &mut ([ModeAlias; 2], bool)) { v.1 ^= 1 }";
    let body = "cant take(&mut named); cant give(&mut plain); cant take(&mut q.t); cant give(&mut p.t); \
                with { let a: ([Mode; 2], bool) = F; let b: ([ModeAlias; 2], bool) = T } { if a.1 == b.1 { out += 1 } }";
    let source = program(head, body);
    parse_checked(&source).unwrap_or_else(|e| panic!("{e:?}"));
    let layout = host_layout::read(&source).unwrap();
    let kind = |name: &str| {
        let field = layout.globals.iter().find(|f| f.name == name).unwrap();
        format!("{:?}", field.kind)
    };
    assert_eq!(kind("plain"), kind("named"));
    assert!(kind("plain").contains("Tuple"), "{}", kind("plain"));
}

#[test]
fn unit_enum_reads_from_constants_compare_as_enums() {
    for body in [
        "if M.0 == Mode::B { x += 1 }",
        "if M.0 != Mode::A { x += 1 }",
        "if Mode::B == M.0 { x += 1 }",
        "if (M.0) == (Mode::B) { x += 1 }",
        "if T.0[1] == Mode::B { x += 1 }",
        "if T.0[i] == Mode::B { x += 1 }",
        "if C.mode == Mode::B { x += 1 }",
        "if ROW[0] == Mode::A { x += 1 }",
        "if ROW[i] == Mode::B { x += 1 }",
        "if GRID[1][0] == Mode::B { x += 1 }",
        "if GRID[i][j] == Mode::B { x += 1 }",
        "if GRID[i][1] != GRID[0][j] { x += 1 }",
        "if E == Mode::B { x += 1 }",
        "if E == T.0[i] { x += 1 }",
        "if M.0 == ModeAlias::B { x += 1 }",
        "if M.0 == mv { x += 1 }",
        "if mv == Mode::A { x += 1 }",
        "if mv != ROW[i] { x += 1 }",
        "if M.0 == Mode::B && T.0[i] != Mode::A { x += 1 }",
        "with { let e = M.0 } { if e == Mode::B { x += 1 } }",
        "with { let e = T.0[i] } { if e != mv { x += 1 } }",
        "with { let e: Mode = T.0[i] } { if e == M.0 { x += 1 } }",
        "with { let e = mv } { if e == C.mode { x += 1 } }",
        "with { let c: Cfg = C } { if c.mode == E { x += c.val as u32 } }",
        "with { let r: [Mode; 2] = ROW } { if r[1].tag == Mode::B { x += 1 } }",
    ] {
        parse_checked(&program(HEAD, body)).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
}

#[test]
fn unit_enum_reads_reject_other_types() {
    for (body, code, message) in [
        (
            "if M.0 == Other::X { x += 1 }",
            Code::TypeMismatch,
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "if T.0[i] == Other::Y { x += 1 }",
            Code::TypeMismatch,
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "if ROW[0] == Other::X { x += 1 }",
            Code::TypeMismatch,
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "if M.0 == 1 { x += 1 }",
            Code::TypeMismatch,
            "with a value that is not a `Mode`",
        ),
        (
            "if 1 == M.0 { x += 1 }",
            Code::TypeMismatch,
            "with a value that is not a `Mode`",
        ),
        (
            "if C.mode == x { x += 1 }",
            Code::TypeMismatch,
            "with a value that is not a `Mode`",
        ),
        (
            "if mv == M.1 { x += 1 }",
            Code::TypeMismatch,
            "with a value that is not a `Mode`",
        ),
        (
            "if mv == Other::X { x += 1 }",
            Code::TypeMismatch,
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "if M.0 < Mode::B { x += 1 }",
            Code::TypeMismatch,
            "support only `==` and `!=`",
        ),
        (
            "if !M.0 { x += 1 }",
            Code::TypeMismatch,
            "found enum `Mode`",
        ),
        ("x += M.0", Code::TypeMismatch, ""),
        ("x += T.0[i]", Code::TypeMismatch, ""),
        ("x += M.0 as u32", Code::TypeMismatch, "found enum `Mode`"),
        (
            "x += T.0[M.0] as u32",
            Code::TypeMismatch,
            "found enum `Mode`",
        ),
        (
            "with { let e: u32 = M.0 } { x += e }",
            Code::TypeMismatch,
            "found enum `Mode`",
        ),
        (
            "with { let e = M.0 } { x += e }",
            Code::TypeMismatch,
            "found enum `Mode`",
        ),
        (
            "with { let e = M.0 } { if e == Other::X { x += 1 } }",
            Code::TypeMismatch,
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "if T.0[sec] == Mode::B { x += 1 }",
            Code::SecretControl,
            "constant array lookup reads secret `sec`",
        ),
        (
            "if T.0[2] == Mode::B { x += 1 }",
            Code::InvalidConst,
            "out of bounds",
        ),
        (
            "if G.0 == Tagged::Off { x += 1 }",
            Code::InvalidConst,
            "expected a scalar constant field",
        ),
        (
            "if GA[0] == Tagged::Off { x += 1 }",
            Code::InvalidConst,
            "expected a scalar constant field",
        ),
        (
            "if G.0 == Mode::B { x += 1 }",
            Code::InvalidConst,
            "expected a scalar constant field",
        ),
        (
            "if T.0 == Mode::B { x += 1 }",
            Code::InvalidConst,
            "expected a scalar constant field",
        ),
    ] {
        let errors = parse_checked(&program(HEAD, body)).expect_err(body);
        assert!(
            errors
                .iter()
                .any(|d| d.code == code && d.message.contains(message)),
            "{body}: {errors:?}"
        );
    }
}

#[test]
fn variant_tags_and_tag_fields_keep_their_word_typing() {
    for body in [
        "x += Mode::B",
        "if Mode::B == 1 { x += 1 }",
        "if mv.tag == Mode::A { x += 1 }",
        "if mv.tag == 1 { x += 1 }",
    ] {
        parse_checked(&program(HEAD, body)).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
}
