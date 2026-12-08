#![doc = "Composite literals as binary operands in const values, and the same-line byte-string index, through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct One { x: u32 }\nstruct Wrapper { ok: bool }\nconst x: u32 = 4\n";

fn source(declarations: &str) -> String {
    format!("{TYPES}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn rejected(declarations: &str, code: Code, message: &str) {
    let errors = parse_checked(&source(declarations)).expect_err(declarations);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{declarations}\n{errors:?}"
    );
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
