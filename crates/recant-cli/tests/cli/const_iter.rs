use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
struct Table { rows: [u32; 3], scale: u32 }
enum Item { Skip, Add(u32), Scale { by: u32 } }
const XS: [u32; 4] = [1, 2, 3, 4]
const WIDE: [u64; 2] = [0x1_0000_0000, 2]
const SIGNED: [i32; 3] = [-1, 2, -4]
const FLAGS: [bool; 3] = [true, false, true]
const GRID: [[u32; 2]; 2] = [[1, 2], [3, 4]]
const PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]
const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const ITEMS: [Item; 3] = [Item::Add(2), Item::Skip, Item::Scale { by: 3 }]
const TABLE: Table = Table { rows: [5, 6, 7], scale: 2 }
const fn sum<const N: u32>(xs: [u32; N]) -> u32 {
  let mut acc: u32 = 0
  for x in xs {
    acc += x
  }
  acc
}
const fn reverse<const N: u32>(xs: [u32; N]) -> [u32; N] {
  [x for x in xs.rev()]
}
const fn shift_points<const N: u32>(ps: [Point; N], dx: u32) -> [Point; N] {
  [Point { x: x + dx, y } for Point { x, y } in ps]
}
const fn dot_pairs<const N: u32>(ps: [(u32, u32); N]) -> u32 {
  let mut acc: u32 = 0
  for (a, b) in ps {
    acc += a * b
  }
  acc
}
const fn digits<const N: u32>(xs: [u32; N]) -> u32 {
  let mut acc: u32 = 0
  for x in xs.rev().step_by(2) {
    acc = acc * 10 + x
  }
  for x in xs.step_by(2).rev() {
    acc = acc * 10 + x
  }
  for x in xs.rev() {
    acc = acc * 10 + x
  }
  for x in xs.step_by(3) {
    acc = acc * 10 + x
  }
  acc
}
const fn wide_sum() -> u64 {
  let mut acc: u64 = 0
  for w in WIDE {
    acc += w
  }
  acc
}
const fn signed_sum() -> i32 {
  let mut acc: i32 = 0
  for v in SIGNED {
    acc += v
  }
  acc
}
const fn flag_count() -> u32 {
  let mut n: u32 = 0
  for flag in FLAGS {
    if flag {
      n += 1
    }
  }
  n
}
const fn grid_sum() -> u32 {
  let mut acc: u32 = 0
  for row in GRID {
    for cell in row.rev() {
      acc = acc * 10 + cell
    }
  }
  for cell in GRID[1] {
    acc += cell
  }
  acc
}
const fn xs_only() -> u32 {
  let mut acc: u32 = 0
  for Point { x, .. } in PTS {
    acc += x
  }
  for Point { y: mut py, .. } in PTS {
    py *= 10
    acc += py
  }
  acc
}
const fn fold() -> u32 {
  let mut acc: u32 = 1
  for item in ITEMS {
    match item {
      Item::Skip => {},
      Item::Add(n) => {
        acc += n
      },
      Item::Scale { by } => {
        acc *= by
      },
    }
  }
  acc
}
const fn hash() -> u32 {
  let mut h: u32 = 0
  for b in b"recant" {
    h = h * 31 + b
  }
  h
}
const fn tail() -> u32 {
  let mut h: u32 = 0
  for b in b"abc".rev().step_by(2) {
    h = h * 256 + b
  }
  h
}
const fn empty() -> u32 {
  let mut n: u32 = 7
  for b in b"" {
    n += b
  }
  n
}
const fn control() -> u32 {
  let mut n: u32 = 0
  for _ in XS {
    n += 1
  }
  for mut x in XS {
    x += 1
    if x == 3 {
      continue
    }
    if x == 5 {
      break
    }
    n += x
  }
  n
}
const fn first_above(limit: u32) -> u32 {
  for x in XS {
    if x > limit {
      return x
    }
  }
  0
}
const fn make() -> [u32; 3] {
  [7, 8, 9]
}
const fn sources(t: Table) -> u32 {
  let mut acc: u32 = 0
  for r in t.rows {
    acc += r * t.scale
  }
  for v in make() {
    acc += v
  }
  for v in [1, 2, 3].rev() {
    acc = acc * 2 + v
  }
  for a in XS {
    for (b, _) in PAIRS {
      acc += a * b
    }
  }
  acc
}
const fn ranges() -> u32 {
  let mut acc: u32 = 0
  for i in 0..4 {
    acc += i
  }
  for i in (0..4).rev() {
    acc = acc * 2 + i
  }
  for _ in 0..=2 {
    acc += 1
  }
  for mut i in (0..8).step_by(4) {
    i += 1
    acc += i
  }
  acc
}
const DOUBLED: [u32; 4] = [x * 2 for x in XS]
const EVENS: [u32; 2] = [x for x in XS.step_by(2)]
const BACK: [u32; 2] = [x for x in XS.rev().step_by(2)]
const SWAPPED: [(u32, u32); 2] = [(b, a) for (a, b) in PAIRS]
const SUMS: [u32; 2] = [x + y for Point { x, y } in PTS.rev()]
const ROWS: [u32; 2] = [sum(row) for row in GRID]
const BYTES: [u32; 3] = [b - 96 for b in b"abc"]
const RANGE: [u32; 4] = [i * 2 for i in 0..4]
const STRIDE: [u32; 4] = [i for i in (0..8).step_by(2).rev()]
const REV: [u32; 4] = reverse(XS)
const SHIFTED: [Point; 2] = shift_points::<2>(PTS, 10)
const MIRROR: [Point; 2] = Point::mirror(PTS)
const assert sum(XS) == 10 && sum::<4>(XS) == 10 && sum([5, 6]) == 11
const assert REV[0] == 4 && REV[3] == 1 && reverse::<2>([8, 9])[0] == 9
const assert SHIFTED[1].x == 13 && SHIFTED[1].y == 4
const assert dot_pairs(PAIRS) == 14 && dot_pairs::<2>(PAIRS) == 14
const assert digits(XS) == 4231432114
const assert wide_sum() == 0x1_0000_0002 && signed_sum() == -3 && flag_count() == 2
const assert grid_sum() == 2143 + 7 && xs_only() == 4 + 60 && fold() == 9
const assert hash() == 3360044887 && tail() == 99 * 256 + 97 && empty() == 7
const assert control() == 4 + 2 + 4 && first_above(2) == 3 && first_above(9) == 0
const assert sources(TABLE) == (36 + 24) * 8 + 17 + 40 && ranges() == 6 * 16 + 34 + 3 + 6
const assert Point::total(PTS) == 10 && PTS[1].scaled([2, 3]) == 15
const assert MIRROR[0].x == 4 && MIRROR[0].y == 3 && MIRROR[1].x == 2
const assert DOUBLED[3] == 8 && EVENS[1] == 3 && BACK[0] == 4 && BACK[1] == 2
const assert SWAPPED[1].0 == 4 && SUMS[0] == 7 && ROWS[1] == 7 && BYTES[2] == 3
const assert RANGE[3] == 6 && STRIDE[0] == 6 && STRIDE[3] == 0
const RESULT = sum(DOUBLED) + dot_pairs(SWAPPED) + Point::total(MIRROR) + hash() % 7
out: u32
impl Point {
  const fn total<const N: u32>(ps: [Self; N]) -> u32 {
    let mut acc: u32 = 0
    for Self { x, y } in ps {
      acc += x + y
    }
    acc
  }
  const fn scaled(self, factors: [u32; 2]) -> u32 {
    let mut acc: u32 = 0
    for k in factors {
      acc += self.x * k
    }
    acc
  }
  const fn mirror<const N: u32>(ps: [Self; N]) -> [Self; N] {
    [Self { x: y, y: x } for Self { x, y } in ps.rev()]
  }
}
fn main() {
  out += RESULT
}
// run: [0] -> [47]
"#;

const LIBRARY: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
const fn x() -> u32 {
  100
}
const fn value() -> u32 {
  7
}
const fn total<const N: u32>(ps: [Point; N]) -> u32 {
  let mut acc: u32 = 0
  for Point { x, y } in ps {
    acc += x + y
  }
  for value in [1, 2] {
    acc += value
  }
  acc
}
const fn xs<const N: u32>(ps: [Point; N]) -> [u32; N] {
  [x + value for Point { x, y: value } in ps]
}
"#;

const IMPORTER: &str = r#"edition "2027"

import "lib.rc" as lib

const PTS: [lib::Point; 2] = [lib::Point { x: 1, y: 2 }, lib::Point { x: 3, y: 4 }]
const XS: [u32; 2] = lib::xs(PTS)
const assert lib::total(PTS) == 13 && XS[0] == 3 && XS[1] == 7
const assert lib::x() == 100 && lib::value() == 7
const RESULT = lib::total(PTS) + XS[1]
out: u32
fn main() {
  out += RESULT
}
// run: [0] -> [20]
"#;

const PRELUDE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
enum Item { Skip, Add(u32) }
const XS: [u32; 4] = [1, 2, 3, 4]
const PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]
const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]
const BIG: [u32; 600] = [7; 600]
"#;

fn program(declarations: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nfn main() {{\n  out += 1\n}}\n")
}

fn looped(header: &str, body: &str) -> String {
    format!(
        "const fn f(p: Point, e: Item, k: u32) -> u32 {{\n  let mut acc: u32 = k\n  {header} {{\n    {body}\n  }}\n  acc\n}}"
    )
}

fn value(expression: &str) -> String {
    format!(
        "const fn f<const N: u32>(k: u32, ns: [u32; N]) -> u32 {{\n  let made = {expression}\n  k\n}}"
    )
}

#[test]
fn const_iter_showcase_checks_runs_and_tools() {
    let file = Temp::with("const-iter.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path, "--json"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(check.out.trim(), "[]", "{check:?}");
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert_eq!(run.out.trim(), "[47]", "{run:?}");
    for args in [
        vec!["test", path, "--opt"],
        vec!["test", path, "--engine", "both"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        assert!(result.out.contains("1/1 vectors passed"), "{result:?}");
    }
    let fmt = recant(&["fmt", "--check", path]);
    assert_eq!(fmt.code, Exit::Ok, "{fmt:?}");
    let printed = recant(&["fmt", path]);
    assert_eq!(printed.out, SHOWCASE, "{printed:?}");
    let lint = recant(&["lint", path, "--json"]);
    assert_eq!(lint.code, Exit::Ok, "{lint:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(mir.out.contains("+= 47"), "{mir:?}");
    for name in ["reverse", "shift_points", "DOUBLED", "const fn"] {
        assert!(!mir.out.contains(name), "compile-time name leaked: {name}");
    }
}

#[test]
fn const_iter_doc_lists_signatures_and_values() {
    let file = Temp::with("const-iter-doc.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let doc = recant(&["doc", path]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    for expected in [
        "const fn sum<const N: u32>(xs: [u32; N]) -> u32",
        "const fn reverse<const N: u32>(xs: [u32; N]) -> [u32; N]",
        "const fn shift_points<const N: u32>(ps: [Point; N], dx: u32) -> [Point; N]",
        "`[x * 2 for x in XS]` → `[2, 4, 6, 8]`",
        "`[x for x in XS.step_by(2)]` → `[1, 3]`",
        "`[x for x in XS.rev().step_by(2)]` → `[4, 2]`",
        "`[(b, a) for (a, b) in PAIRS]` → `[(2, 1), (4, 3)]`",
        "`[x + y for Point { x, y } in PTS.rev()]` → `[7, 3]`",
        "`[sum(row) for row in GRID]` → `[3, 7]`",
        "`[b - 96 for b in b\"abc\"]` → `[1, 2, 3]`",
        "`[i for i in (0..8).step_by(2).rev()]` → `[6, 4, 2, 0]`",
        "`reverse(XS)` → `[4, 3, 2, 1]`",
        "`shift_points::<2>(PTS, 10)` → `[Point { x: 11, y: 2 }, Point { x: 13, y: 4 }]`",
        "`Point::mirror(PTS)` → `[Point { x: 4, y: 3 }, Point { x: 2, y: 1 }]`",
    ] {
        assert!(doc.out.contains(expected), "{expected}\n{}", doc.out);
    }
    let json = recant(&["doc", path, "--json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    assert!(json.out.contains("dot_pairs"), "{json:?}");
}

#[test]
fn const_iter_modifier_order_selects_different_elements() {
    for (source, expected) in [
        ("XS", "[1, 2, 3, 4]"),
        ("XS.rev()", "[4, 3, 2, 1]"),
        ("XS.step_by(2)", "[1, 3]"),
        ("XS.rev().step_by(2)", "[4, 2]"),
        ("XS.step_by(2).rev()", "[3, 1]"),
        ("XS.step_by(3)", "[1, 4]"),
        ("XS.rev().step_by(3)", "[4, 1]"),
        ("XS.step_by(4).rev()", "[1]"),
        ("b\"recant\".rev().step_by(2)", "[116, 97, 101]"),
        ("b\"recant\".step_by(2).rev()", "[110, 99, 114]"),
        ("[[1, 2], [3, 4]].rev()", "[[3, 4], [1, 2]]"),
    ] {
        let text = program(&format!(
            "const fn walk() -> u32 {{\n  let mut acc: u32 = 0\n  for v in {source} {{\n    acc += 1\n  }}\n  acc\n}}\nconst PICKED = [v for v in {source}]\nconst COUNT = walk()"
        ));
        let file = Temp::with("const-iter-order.rc", &text);
        let path = file.path().to_str().unwrap();
        let doc = recant(&["doc", path]);
        assert_eq!(doc.code, Exit::Ok, "{source}: {doc:?}");
        assert!(
            doc.out.contains(&format!("→ `{expected}`")),
            "{source}: {}",
            doc.out
        );
        let count = expected.matches(", ").count() + 1;
        let count = if source.starts_with("[[") { 2 } else { count };
        assert!(
            doc.out.contains(&format!("`walk()` → `{count}`")),
            "{source}: {}",
            doc.out
        );
    }
}

#[test]
fn const_iter_imported_bindings_stay_local() {
    let dir = Temp::new("const-iter-import");
    std::fs::create_dir(dir.path()).unwrap();
    std::fs::write(dir.path().join("lib.rc"), LIBRARY).unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(&main, IMPORTER).unwrap();
    let path = main.to_str().unwrap();
    let check = recant(&["check", path]);
    let test = recant(&["test", path, "--opt"]);
    let run = recant(&["run", path]);
    let fmt = recant(&["fmt", "--check", dir.path().to_str().unwrap()]);
    std::fs::remove_dir_all(dir.path()).unwrap();
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(test.code, Exit::Ok, "{test:?}");
    assert_eq!(run.out.trim(), "[20]", "{run:?}");
    assert_eq!(fmt.code, Exit::Ok, "{fmt:?}");
}

#[test]
fn const_iter_rejects_invalid_loops() {
    for (header, body, message) in [
        (
            "for x in 5",
            "acc += x",
            "requires a constant array or byte string",
        ),
        (
            "for x in k",
            "acc += x",
            "requires a constant array or byte string",
        ),
        (
            "for x in p",
            "acc += 1",
            "requires a constant array or byte string",
        ),
        (
            "for x in e",
            "acc += 1",
            "requires a constant array or byte string",
        ),
        (
            "for x in PTS[0]",
            "acc += 1",
            "requires a constant array or byte string",
        ),
        (
            "for (x, y) in XS",
            "acc += x",
            "destructuring requires a tuple or struct",
        ),
        (
            "for (x, y) in 0..4",
            "acc += x",
            "destructuring requires a tuple or struct",
        ),
        (
            "for (x, y, z) in PAIRS",
            "acc += x",
            "tuple pattern type or arity mismatch",
        ),
        (
            "for (x, y) in PTS",
            "acc += x",
            "tuple pattern type or arity mismatch",
        ),
        (
            "for Point { x, y } in PAIRS",
            "acc += x",
            "struct pattern type mismatch",
        ),
        (
            "for Point { x } in PTS",
            "acc += x",
            "missing struct pattern field",
        ),
        (
            "for Point { x, z } in PTS",
            "acc += x",
            "unknown struct pattern field",
        ),
        (
            "for k in XS",
            "acc += k",
            "duplicate, shadowed, or reserved",
        ),
        (
            "for acc in XS",
            "acc += 1",
            "duplicate, shadowed, or reserved",
        ),
        (
            "for (x, x) in PAIRS",
            "acc += x",
            "duplicate, shadowed, or reserved",
        ),
        (
            "for Point { x, y: x } in PTS",
            "acc += x",
            "duplicate, shadowed, or reserved",
        ),
        ("for mut _ in XS", "acc += 1", "wildcard cannot be mutable"),
        (
            "for x in XS.step_by(0)",
            "acc += x",
            "step_by requires a positive constant integer",
        ),
        (
            "for x in XS.step_by(k)",
            "acc += x",
            "step_by stride must not depend",
        ),
        (
            "for x in XS.step_by(acc)",
            "acc += x",
            "step_by stride must not depend",
        ),
        ("for x in XS", "x += 1", "mutable"),
        (
            "for x in XS",
            "acc += x\n  }\n  for y in XS {\n    acc += x",
            "`x` is not a constant or local",
        ),
    ] {
        let text = program(&looped(header, body));
        let file = Temp::with("const-iter-bad-loop.rc", &text);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{header}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{header}: {result:?}");
        assert!(result.err.contains(message), "{header}: {result:?}");
    }
}

#[test]
fn const_iter_rejects_invalid_comprehensions() {
    for (expression, message) in [
        ("[x for mut x in XS]", "comprehension binding cannot be mut"),
        (
            "[a for (a, mut b) in PAIRS]",
            "comprehension binding cannot be mut",
        ),
        ("[x for x in 5]", "requires a constant array or byte string"),
        (
            "[x for x in PTS[0]]",
            "requires a constant array or byte string",
        ),
        ("[k for k in XS]", "comprehension shadows a binding"),
        ("[a for (a, a) in PAIRS]", "comprehension shadows a binding"),
        (
            "[a for (a, b, c) in PAIRS]",
            "tuple pattern type or arity mismatch",
        ),
        ("[x for Point { x } in PTS]", "missing struct pattern field"),
        (
            "[x for x in XS.step_by(0)]",
            "step_by requires a positive constant integer",
        ),
        (
            "[x for x in XS.step_by(k)]",
            "step_by stride must not depend",
        ),
        (
            "[n for n in ns.step_by(2)]",
            "symbolic comprehension requires an array without a stride",
        ),
        (
            "[b for b in b\"\"]",
            "constant comprehension requires 1..=1024 elements",
        ),
        (
            "[(x, x) for x in BIG]",
            "constant array exceeds 1024 scalar leaves",
        ),
        (
            "[[x for x in BIG] for y in XS]",
            "constant array exceeds 1024 scalar leaves",
        ),
    ] {
        let text = program(&value(expression));
        let file = Temp::with("const-iter-bad-value.rc", &text);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{expression}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{expression}: {result:?}");
        assert!(result.err.contains(message), "{expression}: {result:?}");
    }
    for (declaration, message) in [
        (
            "const E = [b for b in b\"\"]",
            "constant comprehension requires 1..=1024 elements",
        ),
        (
            "const W = [(x, x) for x in BIG]",
            "constant array exceeds 1024 scalar leaves",
        ),
        (
            "const Q = [x for x in 7]",
            "requires a constant array or byte string",
        ),
        (
            "const M = [x for mut x in XS]",
            "comprehension binding cannot be mut",
        ),
        ("const L: [u32; 3] = [x for x in XS]", "length mismatch"),
    ] {
        let text = program(declaration);
        let file = Temp::with("const-iter-bad-const.rc", &text);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{declaration}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{declaration}: {result:?}");
        assert!(result.err.contains(message), "{declaration}: {result:?}");
    }
}

#[test]
fn const_iter_empty_bytes_loop_and_steps_are_bounded() {
    let text = program(
        "const fn empty() -> u32 {\n  let mut n: u32 = 7\n  for b in b\"\" {\n    n += b\n  }\n  for b in b\"\".rev() {\n    n += b\n  }\n  n\n}\nconst assert empty() == 7",
    );
    let file = Temp::with("const-iter-empty.rc", &text);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let text = program(
        "const fn spin() -> u32 {\n  let mut n: u32 = 0\n  for a in BIG {\n    for b in BIG {\n      n += a + b\n    }\n  }\n  n\n}\nconst SPUN = spin()",
    );
    let file = Temp::with("const-iter-steps.rc", &text);
    let result = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
    assert!(result.err.contains("MAX_CONST_STEPS"), "{result:?}");
}

#[test]
fn const_iter_reads_the_source_one_time() {
    let text = "edition \"2027\"\n\nconst XS: [u32; 4] = [1, 2, 3, 4]\nconst fn snapshot() -> u32 {\n  let mut ys: [u32; 4] = XS\n  let mut acc: u32 = 0\n  for y in ys {\n    ys[3] = 100\n    acc += y\n  }\n  acc + ys[3]\n}\nconst fn calls() -> u32 {\n  let mut n: u32 = 0\n  for v in [n + 1, n + 2] {\n    n += v\n  }\n  n\n}\nconst assert snapshot() == 110 && calls() == 3\nout: u32\nfn main() {\n  out += snapshot()\n}\n// run: [0] -> [110]\n";
    let file = Temp::with("const-iter-snapshot.rc", text);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--opt"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.contains("1/1 vectors passed"), "{result:?}");
    let fmt = recant(&["fmt", "--check", path]);
    assert_eq!(fmt.code, Exit::Ok, "{fmt:?}");
}
