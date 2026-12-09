#![doc = "Edition 2027 const polish v12: byte strings as elements of constant tuples, and chained index-after-field constant reads, through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct Arr { arr: [u32; 2], n: u8 }\nconst ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]\nconst DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]\nconst NEST: [(([u32; 2], u8), u8); 1] = [(([7, 8], 1), 2)]\n";

fn source(declarations: &str) -> String {
    format!("{TYPES}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn accepted(declarations: &str) {
    parse_checked(&source(declarations)).unwrap_or_else(|e| panic!("{declarations}\n{e:?}"));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
    accepted(&format!(
        "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
    ));
}

fn rejected_with(text: &str, code: Code, message: &str) {
    let errors = parse_checked(text).expect_err(text);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{text}\n{errors:?}"
    );
}

fn rejected(declarations: &str, message: &str) {
    rejected_with(&source(declarations), Code::InvalidConst, message);
}

fn invalid(expression: &str, message: &str) {
    rejected(&format!("const K = {expression}"), message);
    rejected(
        &format!("const fn probe(n: u32) -> u32 {{\n  let value = {expression}\n  1\n}}"),
        message,
    );
}

#[test]
fn byte_string_tuples_compare_structurally() {
    for assertion in [
        "b\"abc\".split_first() == ('a', b\"bc\")",
        "b\"abc\".split_last() == (b\"ab\", 'c')",
        "b\"x\".split_first() == ('x', b\"\")",
        "b\"x\".split_last() == (b\"\", 'x')",
        "b\"ab\".split_at::<1>() == (b\"a\", b\"b\")",
        "b\"ab\".split_at::<0>() == (b\"\", b\"ab\")",
        "b\"ab\".split_at::<2>() == (b\"ab\", b\"\")",
        "(b\"hi\", 1) == (b\"hi\", 1)",
        "(b\"hi\", 1) != (b\"ho\", 1)",
        "(b\"hi\", 1) != (b\"hi\", 2)",
        "(b\"hi\", 1) != (b\"hi!\", 1)",
        "(b\"hi\", b\"lo\") != (b\"hi\", b\"x\")",
        "(b\"hi\", b\"lo\") == (b\"hi\", b\"lo\")",
        "!((b\"hi\", 1) == (b\"ho\", 1)) && !((b\"hi\", 1) != (b\"hi\", 1))",
        "((b\"a\", b\"b\"), 2) == ((b\"a\", b\"b\"), 2)",
        "((b\"a\", b\"b\"), 2) != ((b\"a\", b\"c\"), 2)",
        "(b\"hi\", (b\"a\", 1)) == (b\"hi\", (b\"a\", 1))",
        "(b\"hi\", 42 as u32) == (b\"hi\", 42)",
        "(b\"hi\", 1) == (b\"hi\", 1 as u8) && ('a', b\"\") != ('b', b\"\")",
        "([1, 2], b\"x\") == ([1, 2], b\"x\") && ([1, 2], b\"x\") != ([1, 3], b\"x\")",
        "[(b\"hi\", 1)] == [(b\"hi\", 1)] && [(b\"hi\", 1)] != [(b\"hi\", 2)]",
        "(b\"hi\", n) == (b\"hi\", 1) && (b\"hi\", n) != (b\"ho\", n)",
        "((b\"a\", b\"b\"), n) == ((b\"a\", b\"b\"), 1)",
    ] {
        if assertion.contains(", n)") {
            accepted(&format!(
                "const fn probe(n: u32) -> bool {{\n  {assertion}\n}}\nconst assert probe(1)"
            ));
        } else {
            holds(assertion);
        }
    }
}

#[test]
fn byte_string_tuples_read_fields_bind_and_destructure() {
    for assertion in [
        "(b\"hi\", 1).0.len() == 2",
        "(b\"hi\", 1).0.is_ascii_lowercase()",
        "(b\"hi\", 1).0 == b\"hi\" && (b\"hi\", 1).1 == 1",
        "(b\"hi\", 1).0[0] == 'h' && (b\"hi\", 1).0.first() == 104",
        "((b\"a\", b\"bc\"), 2).0.1.len() == 2 && ((b\"a\", b\"bc\"), 2).0.1.reverse() == b\"cb\"",
        "(b\"Hi\", 1).0.to_ascii_uppercase() == b\"HI\"",
    ] {
        holds(assertion);
    }
    accepted(
        "const PAIR = (b\"hi\", 42 as u32)\nconst LIST = [(b\"hi\", 1), (b\"ho\", 2)]\nconst Q: u32 = PAIR.0[1] + PAIR.1\nconst assert PAIR.0 == b\"hi\" && PAIR.1 == 42 && Q == 147 && PAIR == (b\"hi\", 42) && PAIR != (b\"hi\", 2)\nconst assert LIST[1].0 == b\"ho\" && LIST[1].0[1] == 'o' && LIST[0].1 == 1",
    );
    accepted(
        "const fn bound(k: u32) -> u32 {\n  let p = (b\"hi\", 42 as u32)\n  let (a, b) = (b\"hi\", k)\n  let ((x, y), n) = ((b\"a\", b\"b\"), 2)\n  let (c, r) = b\"abc\".split_first()\n  assert p.0 == b\"hi\" && p.1 == 42\n  assert a == b\"hi\" && b == k && x == b\"a\" && y == b\"b\" && n == 2\n  assert (c, r) == ('a', b\"bc\") && p == (a, 42)\n  a.len() + x.len() + r.len()\n}\nconst assert bound(1) == 5",
    );
    accepted(
        "const fn updated(k: u32) -> bool {\n  let mut p = (b\"hi\", k)\n  p.0 = b\"xyz\"\n  p.1 += 1\n  let before = p == (b\"xyz\", k + 1) && p.0.len() == 3\n  p = (b\"ho\", 9)\n  while p.1 < 12 { p = (b\"zz\", p.1 + 1) }\n  if k == 1 { p.0 = b\"longer\" }\n  before && p == (b\"longer\", 12)\n}\nconst assert updated(1)",
    );
    accepted(
        "const fn chosen(k: u32) -> bool {\n  let q = if k == 1 { (b\"a\", 1) } else { (b\"bc\", 2) }\n  let w = match k { 1 => (b\"a\", 1), _ => (b\"bc\", 2) }\n  q == w && q.0.len() == w.1\n}\nconst assert chosen(1) && chosen(2)",
    );
    accepted(
        "const fn walked(k: u32) -> u32 {\n  let list = [(b\"a\", k), (b\"bc\", 2)]\n  let mut total = 0\n  for (text, weight) in list { total += text.len() + weight }\n  total + list[1].0.len() + list[1].0[1]\n}\nconst assert walked(1) == 6 + 2 + 99",
    );
}

#[test]
fn byte_string_tuples_reject_other_operators_and_mismatched_elements() {
    for op in [
        "<", "<=", ">", ">=", "+", "-", "*", "&", "|", "^", "&&", "||",
    ] {
        invalid(
            &format!("(b\"hi\", 1) {op} (b\"hi\", 1)"),
            "aggregate values support only `==` and `!=`",
        );
    }
    invalid(
        "(b\"hi\", 1).0 < b\"hi\"",
        "byte strings support only `==` and `!=`",
    );
    for expression in [
        "(b\"hi\", 1) == (1, 1)",
        "(b\"hi\", 1) == ([1 as u8, 2 as u8], 1)",
        "([104 as u8, 105 as u8], 1) == (b\"hi\", 1)",
        "(b\"hi\", 1) == (b\"hi\", 1, 2)",
        "((b\"a\", b\"b\"), 2) == ((b\"a\", 1), 2)",
        "(b\"hi\", 1) == [(b\"hi\", 1)]",
    ] {
        invalid(expression, "constant structural type mismatch");
    }
    invalid("(1, 1) != (b\"hi\", 1)", "constant");
    invalid("(b\"hi\", 1) == (b\"hi\", b\"x\")", "constant");
    rejected("const K = (b\"hi\", 1) == b\"hi\"", "mismatch");
    rejected(
        "const fn probe(n: u32) -> bool { (b\"hi\", n) == b\"hi\" }",
        "a byte string compares only with a byte string",
    );
    invalid("(b\"hi\", 1) == 1", "");
    invalid("!(b\"hi\", 1)", "expected a constant scalar");
    invalid("-(b\"hi\", 1)", "expected a constant scalar");
    invalid("(b\"hi\", 1) as u32", "expected a constant scalar");
    invalid("(b\"hi\", 1).2", "unknown constant field");
    invalid("(b\"hi\", 1).0.count_ones()", "count_ones");
}

#[test]
fn byte_string_tuples_have_no_declared_type() {
    rejected(
        "const P: ([u8; 2], u32) = (b\"hi\", 1)",
        "constant structural type mismatch",
    );
    rejected(
        "const P: (u32, u32) = (b\"hi\", 1)",
        "expected a constant scalar",
    );
    rejected(
        "const fn id(t: ([u8; 2], u32)) -> u32 { t.1 }\nconst K = id((b\"hi\", 1))",
        "constant structural type mismatch",
    );
    rejected(
        "const fn made(n: u32) -> ([u8; 2], u32) { (b\"hi\", n) }\nconst K = made(1)",
        "constant structural type mismatch",
    );
    rejected(
        "const fn bound(n: u32) -> bool {\n  let (a, b): ([u8; 2], u32) = (b\"hi\", n)\n  true\n}",
        "constant structural type mismatch",
    );
    rejected(
        "const fn stored(n: u32) -> bool {\n  let mut p = (b\"hi\", n)\n  p.0 = 5\n  true\n}",
        "constant structural type mismatch",
    );
    rejected(
        "const fn stored(n: u32) -> bool {\n  let mut p = (b\"hi\", n)\n  p.1 = b\"x\"\n  true\n}",
        "expected a constant scalar",
    );
    rejected(
        "struct S { t: u32 }\nconst X = S { t: b\"hi\" }",
        "expected a constant scalar",
    );
    rejected(
        "const fn listed(n: u32) -> bool {\n  let a = [b\"hi\", b\"ho\"]\n  true\n}",
        "unsupported constant literal element",
    );
    rejected(
        "const P = [b\"hi\", b\"ho\"]",
        "an array literal requires an array type",
    );
}

#[test]
fn chained_reads_need_no_parentheses_in_constant_positions() {
    for assertion in [
        "ROWS[0].0[1] == 2",
        "ROWS[1].0[0] == 4 && ROWS[1].0[1] == 5",
        "PS[0].arr[1] == 2 && PS[1].arr[0] == 4",
        "DEEP[0].0[1][2] == 6 && DEEP[0].0[0][1] == 2",
        "NEST[0].0.0[1] == 8",
        "ROWS[0].0[1] == (ROWS[0].0)[1]",
        "ROWS[0].0[1] + ROWS[1].0[0] == 6",
        "ROWS[1].0[1] as u8 == 5 && -(ROWS[0].0[0] as i32) == -1",
        "ROWS[0].0[1].count_ones() == 1 && PS[1].arr[1].pow(2) == 25",
        "DEEP[0].0[1].len() == 3 && DEEP[0].0[1] == [4, 5, 6]",
        "DEEP[0].0[1].reverse()[0] == 6",
        "ROWS[ROWS[0].0[0]].0[ROWS[0].0[0] - 1] == 4",
        "[ROWS[0].0[1], PS[0].arr[0]] == [2, 1]",
        "(ROWS[0].0[1], PS[1].arr[1]) == (2, 5)",
        "len(DEEP[0].0[1]) == 3",
    ] {
        holds(assertion);
    }
    accepted(
        "const K = ROWS[0].0[1]\nconst L: u32 = PS[0].arr[1]\nconst M = DEEP[0].0[1][2]\nconst A: [u32; ROWS[0].0[1]] = [K, L]\nconst R: [u32; 3] = DEEP[0].0[1]\nconst assert K == 2 && L == 2 && M == 6 && A == [2, 2] && R[2] == 6",
    );
    accepted(
        "const fn pick(i: u32, j: u32) -> u32 {\n  let rows = ROWS\n  let ps = PS\n  let cell = rows[i].0[j]\n  let lengths: [u32; ROWS[0].0[1]] = [cell; 2]\n  let size = match ps[i].arr[j] {\n    ROWS[1].0[1] => 50,\n    _ => 0,\n  }\n  if rows[i].0[j] != ROWS[i].0[j] { return 0 }\n  let mut total = 0\n  for step in 0..ps[0].arr[1] { total += step + rows[i].0[j].count_ones() }\n  while total < rows[1].0[1] { total += 1 }\n  cell + lengths[1] + size + total\n}\nconst assert pick(1, 1) == 5 + 5 + 50 + 5 && pick(0, 0) == 1 + 1 + 0 + 5",
    );
    parse_checked(&format!(
        "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += ROWS[0].0[1] + PS[1].arr[0] + DEEP[0].0[1][2]\n  if ROWS[0].0[1] == 2 {{ out += cells[0].n }}\n  for i in 0..PS[0].arr[1] {{ out += i }}\n  match PS[0].arr[1] {{ 2 => {{ out += 1 }}, _ => {{ out += 2 }} }}\n  cells[0].n += ROWS[1].0[1]\n  out <=> cells[1].n\n}}\n"
    ))
    .unwrap();
}

#[test]
fn chained_reads_report_invalid_accesses() {
    invalid("ROWS[0].0[2]", "constant index out of bounds");
    invalid("ROWS[2].0[0]", "constant index out of bounds");
    invalid("ROWS[0].1[0]", "constant index");
    invalid("ROWS[0].0[1][0]", "constant index");
    invalid("ROWS[0].2[0]", "unknown constant field `2`");
    invalid("PS[0].nope[0]", "unknown constant field `nope`");
    invalid("NOPE[0].0[1]", "constant");
    invalid("PS[0].arr[1].len()", "`.len()` requires a constant array");
    rejected_with(
        &format!(
            "{TYPES}struct Cell {{ n: u32 }}\ncells: [Cell; 2]\nout: u32\nfn main() {{\n  out += cells[0].n[1]\n}}\n"
        ),
        Code::InvalidConst,
        "is not constant",
    );
}

#[test]
fn chained_reads_keep_statement_places_calls_and_line_boundaries() {
    let runtime = |body: &str| {
        format!(
            "{TYPES}struct Cell {{ n: u32 }}\nps: [Cell; 2]\ngrid: [[u32; 2]; 2]\nout: u32\nimpl Cell {{ fn bump(&mut self) {{ self.n += 1 }} }}\nfn main() {{\n  {body}\n}}\n"
        )
    };
    parse_checked(&runtime(
        "cant ps[0].bump()\n  recant ps[0].bump()\n  out += ps[1].n + grid[0][1]",
    ))
    .unwrap();
    for body in [
        "cant ps[0].arr[1].bump()",
        "recant ps[0].arr[1].bump()",
        "cant grid[0][1].bump()",
        "cant PS[0].arr[1].bump()",
        "ps[0].n[1] += 1",
        "out <=> ps[0].n[1]",
        "out += ROWS[0].0\n    [1]",
        "out += ROWS[0].0[1]\n    [2]",
    ] {
        rejected_with(&runtime(body), Code::Syntax, "found `[`");
    }
    rejected_with(
        &source("const K = ROWS[0].0\n[1]"),
        Code::Syntax,
        "found `[`",
    );
    rejected_with(
        &source(
            "const fn f() -> u32 {\n  let mut rows = ROWS\n  rows[0].0[1] = 9\n  rows[0].0[1]\n}",
        ),
        Code::Syntax,
        "found `=`",
    );
    accepted(
        "const fn tail() -> [u32; 1] {\n  let rows = ROWS\n  let head = rows[0].0[1]\n  [head]\n}\nconst fn first() -> u32 {\n  let rows = ROWS\n  let row = rows[0].0\n  [row[1], 7][0]\n}\nconst K = ROWS[0]\n  .0[1]\nconst assert tail() == [2] && first() == 2 && K == 2",
    );
    for declaration in [
        "const K = ROWS[0].0[1]",
        "const K = (b\"hi\", 1) == (b\"hi\", 1)",
    ] {
        let text = format!("{declaration}\nx\nprocedure main\n  x += 1\n");
        let errors = parse_checked(&text).expect_err(declaration);
        assert!(errors.iter().any(|e| e.code == Code::Syntax), "{errors:?}");
    }
}
