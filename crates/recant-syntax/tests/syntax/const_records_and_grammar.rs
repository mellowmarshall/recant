#![doc = "Constant record, tuple, composite binary operand, and byte-string index checks."]

use crate::check_harness::{check_decls, ed2027_with, reject_msg};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct One { x: u32 }\nstruct Wrapper { ok: bool }\nconst x: u32 = 4\n";

fn record_source(head: &str, body: &str) -> String {
    format!("edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{head}\nfn main() {{ {body} }}")
}

fn accepted(declarations: &str) {
    check_decls(TYPES, declarations);
}

fn rejected(declarations: &str, code: Code, message: &str) {
    let src = ed2027_with(TYPES, declarations, "out += 1");
    reject_msg(&src, code, message);
}

#[test]
fn const_records_nested_reads_and_bulk() {
    let head = "const P: Point = Point { y: 2, x: 1, }\nconst T: ((u8, u16), u64) = ((3, 4), 5)\nstruct Line { a: Point, b: Point, pair: (u32, u32), arr: [u32; 3] }\nconst L: Line = Line { a: P, b: Point { x: 3, y: 4 }, pair: (5, 6), arr: [i for i in 0..3] }\nconst fn sum(n: u32) -> u32 { P.x + L.b.y + L.pair.1 + L.arr[n] }\nconst V = sum(2)\nconst PS: [Point; 4] = [Point { x: i, y: sum(i & 1) } for i in 0..4]\nconst TS: [(u32, u8); 4] = [(i, (i & 255) as u8) for i in 0..4]\np: Point\nps: [Point; 4]\nt: (u32, u8)\nx: u32\ni: u32\nimpl Point { const ZERO: Self = Self { x: 0, y: 0 } }";
    for body in [
        "x += P.x + L.a.y + L.arr[2] + V + len(PS)",
        "x += PS[i].y; x -= PS[i].y; x ^= PS[2].x",
        "p += P; p -= P; p ^= Point::ZERO; ps += PS; ps -= PS",
        "p ^= PS[i]; p ^= PS[i]; p += PS[2]; p -= PS[2]",
        "t ^= TS[i]; t ^= TS[i]",
    ] {
        let source = record_source(head, body);
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn const_records_invalid_initializers_and_accesses() {
    for head in [
        "const P: Point = Point { x: 1 }",
        "const P: Point = Point { x: 1, x: 2 }",
        "const P: Point = Point { x: 1, z: 2 }",
        "struct Other { x: u32, y: u32 }\nconst P: Point = Other { x: 1, y: 2 }",
        "x: u32\nconst P: Point = Point { x: x, y: 2 }",
        "const T: (u8, u32) = (256, 0)",
        "const T: (u32, u32) = (1, 2, 3)",
        "const P: [Point; 1000000] = [Point { x: i, y: i } for i in 0..1000000]",
        "const P: [Point; 513] = [Point { x: 0, y: 0 }; 513]",
        "const P: Point = Point { x: 1, y: 2 }\nconst fn bad() -> u32 { P.z }",
        "const T: (u32, u32) = (1, 2)\nconst fn bad() -> u32 { T.9 }",
        "const P: [Point; 2] = [Point { x: 1, y: 2 }; 2]\nconst fn bad() -> u32 { P[2].x }",
    ] {
        let source = record_source(head, "");
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn const_records_edition_and_runtime_literal_rejection() {
    assert!(
        parse_checked("struct Point { var x } const P = Point { x: 1 } proc main skip end")
            .is_err()
    );
    assert!(parse_checked(&record_source("p: Point", "p ^= Point { x: 1, y: 2 }")).is_err());
    parse_checked(&record_source("const N: u32 = (1)\nx: u32", "x += N")).unwrap();
}

#[test]
fn const_records_boundaries_arrays_aliases_and_bool_rules() {
    for (head, body) in [
        (
            "const P: [Point; 512] = [Point { x: 0, y: 1 }; 512]\nx: u32",
            "x += P[511].y",
        ),
        (
            "const P: [[Point; 2]; 2] = [[Point { x: r, y: c } for c in 0..2] for r in 0..2]\nx: u32\ni: u32",
            "x += P[i][1].y",
        ),
        (
            "type Alias = Point\nconst P: Alias = Point { x: 1, y: 2 }\np: Point",
            "p += P; p -= P",
        ),
        (
            "struct Data { arr: [u32; 2], pair: (u32, u32) }\nconst D: Data = Data { arr: [1, 2], pair: (3, 4) }\nd: Data\nx: u32\ni: u32",
            "d += D; d -= D; x += D.arr[i]",
        ),
        (
            "const T: (bool, u32) = (true, 1)\nt: (bool, u32)",
            "t ^= T; t ^= T",
        ),
        (
            "const P: Point = Point { x: 1, y: 2 }\np: secret Point",
            "p += P; p -= P",
        ),
    ] {
        let source = record_source(head, body);
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
    for (head, body) in [
        ("const T: (bool, u32) = (true, 1)\nt: (bool, u32)", "t += T"),
        (
            "struct Other { x: u32, y: u32 }\nconst P: Point = Point { x: 1, y: 2 }\np: Other",
            "p ^= P",
        ),
        ("const T: (u32, u64) = (1, 2)\nt: (u64, u32)", "t ^= T"),
        (
            "const P: [Point; 2] = [Point { x: 1, y: 2 }; 2]\nx: u32",
            "x += P[2].x",
        ),
        (
            "const P: Point = Point { x: 1, y: 2 }\nconst T: (u8, u8) = (P.x, 2)",
            "",
        ),
        ("const N: word = 256\nconst T: (u8, u8) = (N, 0)", ""),
        ("enum Choice { A, B }\nconst C: Choice = Choice {}", ""),
    ] {
        let source = record_source(head, body);
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn const_records_lookup_cannot_modify_its_index() {
    let head = "const PS: [Point; 4] = [Point { x: i, y: i } for i in 0..4]\np: Point\nx: u32";
    for body in ["p ^= PS[p.x]", "x += PS[x].x"] {
        let source = record_source(head, body);
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::SelfUpdate),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn composite_literals_compare_without_parentheses_in_const_declarations() {
    for (value, expected) in [
        ("[1, 2] == [1, 2]", true),
        ("[1, 2] != [1, 3]", true),
        ("[1, 2] == [1, 3]", false),
        ("(1, 2) == (1, 2)", true),
        ("(1, 2) != (1, 3)", true),
        ("(1, true) != (1, true)", false),
        ("Point { x: 1, y: 2 } == Point { x: 1, y: 2 }", true),
        ("Point { x: 1, y: 2 } != Point { x: 1, y: 2 }", false),
        ("Point { x, y: 2 } == Point { x: 4, y: 2 }", true),
        ("One { x, } == One { x: 4 }", true),
        (
            "Point { x: 1, y: 2 } == Point { x: 1, y: 2 } && [1] == [1]",
            true,
        ),
        ("[1, 2] != [1, 2] || (1, 2) == (1, 2)", true),
        ("[1, 2] == [1, 2] && (1, 2) == (1, 3)", false),
        ("[[1, 2], [3, 4]] == [[1, 2], [3, 4]]", true),
        ("[i for i in 0..3] == [0, 1, 2]", true),
        ("[7; 3] == [7, 7, 7]", true),
        ("([1, 2]) == [1, 2]", true),
    ] {
        accepted(&format!(
            "const K: bool = {value}\nconst U = {value}\nconst assert K == {expected} && U == {expected}"
        ));
    }
}

#[test]
fn composite_comparisons_nest_in_initializers_functions_and_assertions() {
    accepted(
        "const A = [[1, 2] == [1, 2], (1, 2) != (1, 3)]\nconst R = Wrapper { ok: [1, 2] == [1, 2] }\nconst T = ([1, 2] == [1, 2], (3, 4) == (3, 5))\nconst N: [bool; 2] = [Point { x: 1, y: 2 } == Point { x: 1, y: 2 }, [1] != [1]]\nconst assert A[0] && A[1] && R.ok && T.0 && !T.1 && N[0] && !N[1]\nconst assert [1, 2] == [1, 2]\nconst assert (1, 2) != (1, 3), \"tuples differ\"\nconst assert Point { x: 1, y: 2 } == Point { x: 1, y: 2 }, \"same point\"",
    );
    accepted(
        "const fn same(a: u32) -> bool {\n  let k = [a, 2] == [1, 2]\n  let w = Wrapper { ok: (a, 2) == (1, 2) }\n  assert Point { x: a, y: 2 } == Point { x: 1, y: 2 }\n  if [a] != [1] { return false }\n  [1, 2] == [a, 2] && k && w.ok\n}\nconst assert same(1)",
    );
}

#[test]
fn standalone_literals_and_postfix_chains_keep_their_meaning() {
    accepted(
        "const P = One { x }\nconst Q: Point = Point { x, y: 2 }\nconst PP = Point { x: 1, y: 2 }\nconst AA: [u32; 3] = [1, 2, 3]\nconst TT = (1, 2)\nconst E = Point { x: 1, y: 2 }.x\nconst F = [1, 2][0]\nconst G = (1, 2).1\nconst assert P.x == 4 && Q.x == 4 && PP.y == 2 && AA[2] == 3 && TT.0 == 1 && E == 1 && F == 1 && G == 2",
    );
    rejected(
        "const B: bool = One { x } == One { x }",
        Code::Syntax,
        "found `==`",
    );
    rejected("const K = [1, 2]\n[0]", Code::Syntax, "found `[`");
}

#[test]
fn a_byte_string_index_starts_on_the_line_of_the_literal() {
    accepted(
        "const H = b\"hi\"[0]\nconst I = b\"hi\" [1]\nconst B = b\"hi\"\nconst assert H == 104 && I == 105 && B[1] == 105 && b\"hi\"[0] == 104",
    );
    accepted(
        "const fn pair() -> [u32; 2] {\n  let bytes = b\"hi\"\n  [bytes[0], 2]\n}\nconst fn one() -> [u32; 1] {\n  let bytes = b\"hi\"\n  [bytes.len()]\n}\nconst fn head() -> u32 {\n  b\"hi\"[0]\n}\nconst assert pair() == [104, 2] && one() == [2] && head() == 104",
    );
    rejected("const B = b\"hi\"\n[0]", Code::Syntax, "found `[`");
    rejected(
        "const fn two() -> [u32; 1] {\n  b\"hi\"\n  [0]\n}\nconst K = two()",
        Code::InvalidConst,
        "only the final expression can be an implicit return",
    );
}

#[test]
fn edition_2026_keeps_its_byte_string_index_and_has_no_composite_values() {
    for body in ["x += b\"hi\"[0]", "x += b\"hi\"\n    [0]"] {
        parse_checked(&format!("x\nprocedure main\n  {body}\n"))
            .unwrap_or_else(|e| panic!("{body}\n{e:?}"));
    }
    for declaration in ["const K = [1, 2] == [1, 2]", "const K = (1, 2) != (1, 3)"] {
        let errors = parse_checked(&format!("{declaration}\nx\nprocedure main\n  x += 1\n"))
            .expect_err(declaration);
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
}
