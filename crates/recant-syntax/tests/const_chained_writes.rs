#![doc = "Chained index-after-field `const fn` assignment targets through the source compiler."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const TYPES: &str = "edition \"2027\"\nstruct P { arr: [u32; 2] }\nstruct M { arr: [[u32; 3]; 2] }\nstruct In { vals: [u32; 2] }\nstruct Bx { inner: In }\nstruct S { v: u32 }\n";

const SHAPES: [(&str, &str); 8] = [
    ("let mut rows = [(v, 1), (2, 3)]", "rows[0].0"),
    ("let mut rows = [(1, v), (2, 3)]", "rows[0].1"),
    ("let mut rows = [([1, v], 1), ([3, 4], 2)]", "rows[0].0[1]"),
    (
        "let mut ps = [P { arr: [1, v] }, P { arr: [3, 4] }]",
        "ps[0].arr[1]",
    ),
    (
        "let mut ms = [M { arr: [[1, 2, 3], [4, 5, v]] }]",
        "ms[0].arr[1][2]",
    ),
    (
        "let mut boxes = [Bx { inner: In { vals: [1, v] } }]",
        "boxes[0].inner.vals[1]",
    ),
    ("let mut grid = [[1, v], [3, 4]]", "grid[0][1]"),
    (
        "let mut rows = [([S { v: 1 }, S { v }], 2)]",
        "rows[0].0[1].v",
    ),
];

type Apply = fn(u32, u32) -> u32;

const OPS: [(&str, Apply); 13] = [
    ("=", |_, r| r),
    ("+=", |o, r| o + r),
    ("-=", |o, r| o - r),
    ("^=", |o, r| o ^ r),
    ("*=", |o, r| o * r),
    ("/=", |o, r| o / r),
    ("%=", |o, r| o % r),
    ("&=", |o, r| o & r),
    ("|=", |o, r| o | r),
    ("<<=", |o, r| o << r),
    (">>=", |o, r| o >> r),
    ("rotl=", u32::rotate_left),
    ("rotr=", u32::rotate_right),
];

fn function(body: &str) -> String {
    format!("{TYPES}const fn f(v: u32, r: u32) -> u32 {{\n{body}\n}}\n")
}

fn accepted(source: &str) {
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

fn rejected(source: &str, code: Code, message: &str) {
    let errors = parse_checked(source).expect_err(source);
    assert!(
        errors
            .iter()
            .any(|e| e.code == code && e.message.contains(message)),
        "{source}\n{errors:?}"
    );
}

fn invalid(setup: &str, write: &str, message: &str) {
    let body = format!("  {setup}\n  {write}\n  0");
    rejected(
        &format!(
            "{}const assert f(13, 3) == 0\nfn main() {{}}\n",
            function(&body)
        ),
        Code::InvalidConst,
        message,
    );
}

#[test]
fn every_operator_writes_every_chained_shape() {
    for (setup, target) in SHAPES {
        for (op, apply) in OPS {
            let body = format!("  {setup}\n  {target} {op} r\n  {target}");
            let expected = apply(13, 3);
            accepted(&format!(
                "{}const assert f(13, 3) == {expected}\nfn main() {{}}\n",
                function(&body)
            ));
            rejected(
                &format!(
                    "{}const assert f(13, 3) == {}\nfn main() {{}}\n",
                    function(&body),
                    expected ^ 1
                ),
                Code::InvalidConst,
                "const assert failed",
            );
        }
    }
}

#[test]
fn a_chained_write_changes_only_its_target() {
    accepted(&function(
        "  let mut rows = [([1, 2], 3), ([4, 5], 6)]\n  rows[1].0[0] = v\n  rows[0].0[1] += r\n  let mut ps = [P { arr: [1, 2] }, P { arr: [3, 4] }]\n  ps[r - 2].arr[v - 13] ^= 8\n  assert rows[0].0[0] == 1 && rows[0].0[1] == 5 && rows[0].1 == 3\n  assert rows[1].0[0] == 13 && rows[1].0[1] == 5 && rows[1].1 == 6\n  assert ps[0].arr[0] == 1 && ps[0].arr[1] == 2 && ps[1].arr[0] == 11 && ps[1].arr[1] == 4\n  0",
    ).replace("\n}\n", "\n}\nconst assert f(13, 3) == 0\nfn main() {}\n"));
}

#[test]
fn tuple_index_writes_reach_the_field_and_not_the_row() {
    accepted(
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut rows = [(1, 2), (3, 4)]\n  rows[0].0 = 5\n  rows[1].1 += 1\n  assert rows[0].1 == 2 && rows[1].0 == 3\n  rows[0].0 * 10 + rows[1].1\n}\nconst assert f() == 55\nfn main() {}\n",
    );
}

#[test]
fn receiver_methods_write_through_mutable_self() {
    let source = |receiver: &str| {
        format!(
            "edition \"2027\"\nstruct T {{ rows: [(u32, u32); 2], grid: [[u32; 2]; 2] }}\nconst Q: T = T {{ rows: [(1, 2), (3, 4)], grid: [[1, 2], [3, 4]] }}.set()\nconst assert Q.rows[1].0 == 9 && Q.rows[0].0 == 1 && Q.grid[1][0] == 12 && Q.grid[1][1] == 4\nimpl T {{\n  const fn set({receiver}) -> Self {{\n    self.rows[1].0 = 9\n    self.grid[1][0] *= 4\n    self\n  }}\n}}\nfn main() {{}}\n"
        )
    };
    accepted(&source("mut self"));
    rejected(&source("self"), Code::InvalidConst, "immutable");
}

#[test]
fn immutable_bindings_and_parameters_reject_chained_writes() {
    invalid(
        "let rows = [([1, 2], 3)]",
        "rows[0].0[1] = 9",
        "immutable local or parameter",
    );
    invalid(
        "let ps = [P { arr: [1, 2] }]",
        "ps[0].arr[1] += 1",
        "immutable local or parameter",
    );
    rejected(
        &format!(
            "{TYPES}const fn f(ps: [P; 1]) -> u32 {{\n  ps[0].arr[1] = 9\n  0\n}}\nconst assert f([P {{ arr: [1, 2] }}]) == 0\nfn main() {{}}\n"
        ),
        Code::InvalidConst,
        "immutable local or parameter",
    );
}

#[test]
fn out_of_bounds_indices_reject_at_every_segment() {
    let rows = "let mut rows = [([1, 2], 3)]";
    for write in [
        "rows[5].0[0] = 1",
        "rows[0].0[9] = 1",
        "rows[v].0[0] += 1",
        "rows[0].0[r] ^= 1",
    ] {
        invalid(rows, write, "bounds");
    }
    invalid(
        "let mut ms = [M { arr: [[1, 2, 3], [4, 5, 6]] }]",
        "ms[0].arr[1][3] = 4",
        "bounds",
    );
    invalid(
        "let mut ms = [M { arr: [[1, 2, 3], [4, 5, 6]] }]",
        "ms[0].arr[2][0] = 4",
        "bounds",
    );
}

#[test]
fn unknown_fields_and_tuple_indices_reject() {
    let rows = "let mut rows = [([1, 2], 3)]";
    let ps = "let mut ps = [P { arr: [1, 2] }]";
    for (setup, write) in [
        (rows, "rows[0].9 = 1"),
        (rows, "rows[0].9[0] = 1"),
        (rows, "rows[0].0[1].v = 1"),
        (rows, "rows[0].1[0] = 1"),
        (ps, "ps[0].nope[0] = 1"),
        (ps, "ps[0].arr[1].nope = 1"),
        (ps, "ps[0].arr[1][0] = 1"),
    ] {
        let body = format!("  {setup}\n  {write}\n  0");
        let source = format!(
            "{}const assert f(13, 3) == 0\nfn main() {{}}\n",
            function(&body)
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors.iter().all(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn mismatched_values_reject() {
    let rows = "let mut rows = [([1, 2], 3)]";
    for (setup, write) in [
        (rows, "rows[0].0[1] = true"),
        (rows, "rows[0].0[1] = [1, 2]"),
        (rows, "rows[0].0 = [1, 2, 3]"),
        (rows, "rows[0].0[1] += true"),
        ("let mut rows = [([v, v], 3)]", "rows[0].0[1] = r as u8"),
        ("let mut rows = [([v as u8, 2], 3)]", "rows[0].0[1] = r"),
        (
            "let mut rows = [[b\"ab\"], [b\"cd\"]]",
            "rows[0][0] = b\"xyz\"",
        ),
        (
            "let mut ps = [P { arr: [1, 2] }]",
            "ps[0].arr[1] = S { v: 1 }",
        ),
    ] {
        let body = format!("  {setup}\n  {write}\n  0");
        let source = format!(
            "{}const assert f(13, 3) == 0\nfn main() {{}}\n",
            function(&body)
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors.iter().all(|e| e.code == Code::InvalidConst),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn byte_string_bytes_stay_immutable_at_every_depth() {
    for (setup, write) in [
        ("let mut s = b\"ab\"", "s[0] = 120"),
        ("let mut rows = [(b\"ab\", 1)]", "rows[0].0[0] = 120"),
        ("let mut rows = [(b\"ab\", 1)]", "rows[0].0[0] += 1"),
    ] {
        invalid(setup, write, "index requires a constant array");
    }
}

#[test]
fn constants_and_qualified_names_are_not_assignable() {
    for write in [
        "X[0].0 = 1",
        "X[0].0[1] = 1",
        "alias::X[0].0 = 1",
        "alias::X[0].0[1] += 1",
        "alias::X = 1",
        "missing[0].a[1] = 1",
    ] {
        let body = format!("  {write}\n  0");
        rejected(
            &format!(
                "{}const X: [(u32, u32); 2] = [(1, 2), (3, 4)]\nconst assert f(13, 3) == 0\nfn main() {{}}\n",
                function(&body)
            ),
            Code::InvalidConst,
            "assignment requires a mutable const fn local",
        );
    }
}

#[test]
fn runtime_procedures_still_reject_chained_writes() {
    let source = |write: &str| {
        format!(
            "edition \"2027\"\nstruct Pair {{ a: u32, b: u32 }}\nps: [Pair; 2]\nfn main() {{\n  {write}\n}}\n"
        )
    };
    accepted(&source("ps[0].a += 1"));
    for write in ["ps[0].a[1] += 1", "ps[0].a[1][2] ^= 1", "ps[0].a.b[1] += 1"] {
        rejected(&source(write), Code::Syntax, "");
    }
}

#[test]
fn a_bracket_on_the_next_line_never_joins_a_chained_target() {
    let body = "  let mut rows = [([1, 2], 3)]\n  let x = rows[0].1\n  [x][0]";
    accepted(&format!(
        "{}const assert f(13, 3) == 3\nfn main() {{}}\n",
        function(body)
    ));
    for body in [
        "  let mut rows = [([1, 2], 3)]\n  rows[0].0\n  [1] = 9\n  0",
        "  let mut ps = [P { arr: [1, 2] }]\n  ps[0].arr\n  [1] += 9\n  0",
    ] {
        rejected(
            &format!("{}fn main() {{}}\n", function(body)),
            Code::Syntax,
            "",
        );
    }
}
