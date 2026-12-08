#![doc = "Built-in const array, byte string and integer methods (v2) through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str =
    "edition \"2027\"\nstruct P { x: u32, y: u32 }\nenum Color { Red, Green, Blue }\n";

fn source(declaration: &str) -> String {
    format!("{TYPES}{declaration}\nout: u32\nfn main() {{ out += 1 }}\n")
}

fn rejected(declaration: &str, message: &str) {
    let errors = parse_checked(&source(declaration)).expect_err(declaration);
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::InvalidConst && e.message.contains(message)),
        "{declaration}\n{errors:?}"
    );
}

#[test]
fn array_and_byte_string_methods_evaluate_everywhere() {
    for declaration in [
        "const A: [u32; 3] = [1, 2, 3]\nconst assert A.first() == 1 && A.last() == 3 && A.sum() == 6\nconst assert A.reverse() == [3, 2, 1] && A.reverse().first() == 3\nconst assert A.reverse().starts_with([3, 2]) && A.ends_with([2, 3]) && !A.starts_with([1, 2, 3, 4])\nconst assert A.contains(2) && !A.contains(9) && A.count(2) == 1",
        "const U: [u8; 2] = [200, 100]\nconst I: [i8; 2] = [-100, -100]\nconst W: [u64; 2] = [0xffffffffffffffff, 2]\nconst S: [i64; 2] = [9223372036854775807, 1]\nconst assert U.sum() == 44 && I.sum() == 56 && W.sum() == 1 && S.sum() == -9223372036854775808",
        "const G: [[u32; 2]; 3] = [[1, 2], [3, 4], [5, 6]]\nconst assert G.reverse() == [[5, 6], [3, 4], [1, 2]] && G.first() == [1, 2] && G.contains([3, 4]) && G.starts_with([[1, 2]])",
        "const PS: [P; 2] = [P { x: 1, y: 2 }, P { x: 3, y: 4 }]\nconst assert PS.contains(P { x: 1, y: 2 }) && PS.last().x == 3 && PS.reverse().first().y == 4",
        "const T: [(u32, bool); 2] = [(1, true), (2, false)]\nconst C: [Color; 3] = [Color::Red, Color::Green, Color::Red]\nconst assert T.contains((2, false)) && C.count(Color::Red) == 2 && C.reverse().last() == Color::Red",
        "const B = b\"hello\"\nconst E = b\"\"\nconst assert B.first() == 104 && B.last() == 111 && B.reverse() == b\"olleh\" && E.reverse() == b\"\"\nconst assert B.contains(108) && B.count(108) == 2 && B.starts_with(b\"he\") && B.ends_with(b\"lo\")\nconst assert B.starts_with(b\"\") && E.starts_with(b\"\") && !B.starts_with(b\"helloo\")",
        "const fn flip<const N: u32>(a: [u32; N]) -> [u32; N] { a.reverse() }\nconst fn head<const N: u32>(a: [P; N]) -> P { a.reverse().first() }\nconst fn total<const N: u32>(a: [u32; N]) -> u32 { a.sum() + a.count(1) }\nconst assert flip([1, 2, 3]) == [3, 2, 1] && head([P { x: 1, y: 2 }, P { x: 5, y: 6 }]).x == 5 && total([1, 1, 3]) == 7",
        "const fn dead() -> u8 { let e = b\"\"; if e.len() == 0 { 0 } else { e.first() } }\nconst assert dead() == 0",
    ] {
        parse_checked(&source(declaration)).unwrap_or_else(|e| panic!("{declaration}\n{e:?}"));
    }
}

#[test]
fn integer_methods_use_the_exact_receiver_width() {
    for declaration in [
        "const N: i8 = -3\nconst B: u8 = 2\nconst T: u64 = 2\nconst Z: u32 = 0\nconst W = 16\nconst assert N.pow(3) == -27 && B.pow(8) == 0 && T.pow(32) == 0x100000000 && Z.pow(0) == 1 && W.pow(2) == 256",
        "const fn wrapped() -> u8 { let mut y: u8 = 255; y += 3; y.pow(3) }\nconst assert wrapped() == 8",
        "const Z: u32 = 0\nconst B: u8 = 128\nconst H: u64 = 0x8000000000000000\nconst M: u8 = 255\nconst assert !Z.is_power_of_two() && B.is_power_of_two() && H.is_power_of_two()\nconst assert Z.next_power_of_two() == 1 && B.next_power_of_two() == 128 && M.ilog2() == 7 && H.ilog2() == 63",
        "const A: i8 = -128\nconst L: i64 = -9223372036854775808\nconst R: i64 = 9223372036854775807\nconst U: u32 = 3\nconst assert A.abs_diff(127) == 255 && L.abs_diff(R) == 0xffffffffffffffff && U.abs_diff(10) == 7",
        "const A: i8 = -128\nconst N: i32 = -42\nconst Z: i16 = 0\nconst R: i64 = 9223372036854775807\nconst assert A.signum() == -1 && N.signum() == -1 && Z.signum() == 0 && R.signum() == 1",
    ] {
        parse_checked(&source(declaration)).unwrap_or_else(|e| panic!("{declaration}\n{e:?}"));
    }
}

#[test]
fn invalid_builtin_calls_are_invalid_const() {
    for (declaration, message) in [
        (
            "const E = b\"\"\nconst K = E.first()",
            "cannot take .first() of an empty byte string",
        ),
        (
            "const A: [u8; 2] = [1, 2]\nconst K = A.contains(256)",
            "outside the scalar type range",
        ),
        (
            "const A: [u8; 2] = [1, 2]\nconst K = A.starts_with([256])",
            "outside the scalar type range",
        ),
        (
            "const S = b\"abc\"\nconst K = S.contains(256)",
            "requires a u8 argument",
        ),
        (
            "const A: [bool; 1] = [true]\nconst K = A.sum()",
            "requires an integer array receiver",
        ),
        (
            "const fn f(xs: [u32; 2], y: i32) -> bool { xs.contains(y) }",
            "scalar type mismatch",
        ),
        (
            "const fn f(xs: [u32; 2]) -> bool { xs.starts_with(1) }",
            "requires an array argument",
        ),
        (
            "const A: u32 = 5\nconst K = A.pow(-1)",
            "requires a u32 exponent",
        ),
        (
            "const A: i32 = 4\nconst K = A.ilog2()",
            "requires an unsigned u8, u16, u32, or u64",
        ),
        (
            "const A: u8 = 129\nconst K = A.next_power_of_two()",
            "overflows the receiver type",
        ),
        (
            "const A: u32 = 0\nconst K = A.ilog2()",
            "of zero is undefined",
        ),
        (
            "const A: u32 = 1\nconst K = A.signum()",
            "requires a signed i8, i16, i32, or i64",
        ),
    ] {
        rejected(declaration, message);
    }
}
