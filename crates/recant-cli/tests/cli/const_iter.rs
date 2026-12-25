use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = concat!(
    "edition \"2027\"\n",
    "struct Point { x: u32, y: u32 }\n",
    "struct Table { rows: [u32; 3], scale: u32 }\n",
    "enum Item { Skip, Add(u32), Scale { by: u32 } }\n",
    "const XS: [u32; 4] = [1, 2, 3, 4]\n",
    "const WIDE: [u64; 2] = [0x1_0000_0000, 2]\n",
    "const SIGNED: [i32; 3] = [-1, 2, -4]\n",
    "const FLAGS: [bool; 3] = [true, false, true]\n",
    "const GRID: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
    "const PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]\n",
    "const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const ITEMS: [Item; 3] = [Item::Add(2), Item::Skip, Item::Scale { by: 3 }]\n",
    "const TABLE: Table = Table { rows: [5, 6, 7], scale: 2 }\n",
    "const fn sum<const N: u32>(xs: [u32; N]) -> u32 { let mut acc: u32 = 0; for x in xs { acc += x }; acc }\n",
    "const fn reverse<const N: u32>(xs: [u32; N]) -> [u32; N] { [x for x in xs.rev()] }\n",
    "const fn shift_points<const N: u32>(ps: [Point; N], dx: u32) -> [Point; N] { [Point { x: x + dx, y } for Point { x, y } in ps] }\n",
    "const fn dot_pairs<const N: u32>(ps: [(u32, u32); N]) -> u32 { let mut acc: u32 = 0; for (a, b) in ps { acc += a * b }; acc }\n",
    "const fn digits<const N: u32>(xs: [u32; N]) -> u32 { let mut acc: u32 = 0; for x in xs.rev().step_by(2) { acc = acc * 10 + x }; for x in xs.step_by(2).rev() { acc = acc * 10 + x }; for x in xs.rev() { acc = acc * 10 + x }; for x in xs.step_by(3) { acc = acc * 10 + x }; acc }\n",
    "const fn wide_sum() -> u64 { let mut a: u64 = 0; for w in WIDE { a += w }; a }\n",
    "const fn signed_sum() -> i32 { let mut a: i32 = 0; for v in SIGNED { a += v }; a }\n",
    "const fn flag_count() -> u32 { let mut n: u32 = 0; for f in FLAGS { if f { n += 1 } }; n }\n",
    "const fn grid_sum() -> u32 { let mut a: u32 = 0; for r in GRID { for c in r.rev() { a = a * 10 + c } }; for c in GRID[1] { a += c }; a }\n",
    "const fn xs_only() -> u32 { let mut a: u32 = 0; for Point { x, .. } in PTS { a += x }; for Point { y: mut py, .. } in PTS { py *= 10; a += py }; a }\n",
    "const fn fold() -> u32 { let mut a: u32 = 1; for item in ITEMS { match item { Item::Skip => {}, Item::Add(n) => { a += n }, Item::Scale { by } => { a *= by } } }; a }\n",
    "const fn hash() -> u32 { let mut h: u32 = 0; for b in b\"recant\" { h = h * 31 + b }; h }\n",
    "const fn tail() -> u32 { let mut h: u32 = 0; for b in b\"abc\".rev().step_by(2) { h = h * 256 + b }; h }\n",
    "const fn control() -> u32 { let mut n: u32 = 0; for _ in XS { n += 1 }; for mut x in XS { x += 1; if x == 3 { continue }; if x == 5 { break }; n += x }; n }\n",
    "const fn first_above(limit: u32) -> u32 { for x in XS { if x > limit { return x } }; 0 }\n",
    "const fn make() -> [u32; 3] { [7, 8, 9] }\n",
    "const fn sources(t: Table) -> u32 { let mut a: u32 = 0; for r in t.rows { a += r * t.scale }; for v in make() { a += v }; for v in [1, 2, 3].rev() { a = a * 2 + v }; for x in XS { for (b, _) in PAIRS { a += x * b } }; a }\n",
    "const fn ranges() -> u32 { let mut a: u32 = 0; for i in 0..4 { a += i }; for i in (0..4).rev() { a = a * 2 + i }; for _ in 0..=2 { a += 1 }; for mut i in (0..8).step_by(4) { i += 1; a += i }; a }\n",
    "const DOUBLED: [u32; 4] = [x * 2 for x in XS]\n",
    "const EVENS: [u32; 2] = [x for x in XS.step_by(2)]\n",
    "const BACK: [u32; 2] = [x for x in XS.rev().step_by(2)]\n",
    "const SWAPPED: [(u32, u32); 2] = [(b, a) for (a, b) in PAIRS]\n",
    "const SUMS: [u32; 2] = [x + y for Point { x, y } in PTS.rev()]\n",
    "const ROWS: [u32; 2] = [sum(row) for row in GRID]\n",
    "const BYTES: [u32; 3] = [b - 96 for b in b\"abc\"]\n",
    "const STRIDE: [u32; 4] = [i for i in (0..8).step_by(2).rev()]\n",
    "const REV: [u32; 4] = reverse(XS)\n",
    "const SHIFTED: [Point; 2] = shift_points::<2>(PTS, 10)\n",
    "const MIRROR: [Point; 2] = Point::mirror(PTS)\n",
    "const assert sum(XS) == 10 && REV[0] == 4 && SHIFTED[1].x == 13 && dot_pairs(PAIRS) == 14\n",
    "const assert digits(XS) == 4231432114 && wide_sum() == 0x1_0000_0002 && signed_sum() == -3 && flag_count() == 2\n",
    "const assert grid_sum() == 2150 && xs_only() == 64 && fold() == 9 && hash() == 3360044887 && tail() == 99 * 256 + 97\n",
    "const assert control() == 10 && first_above(2) == 3 && sources(TABLE) == 537 && ranges() == 139\n",
    "const assert Point::total(PTS) == 10 && PTS[1].scaled([2, 3]) == 15 && MIRROR[0].x == 4\n",
    "const fn snapshot() -> u32 { let mut ys: [u32; 4] = XS; let mut acc: u32 = 0; for y in ys { ys[3] = 100; acc += y }; acc + ys[3] }\n",
    "const fn calls() -> u32 { let mut n: u32 = 0; for v in [n + 1, n + 2] { n += v }; n }\n",
    "const assert snapshot() == 110 && calls() == 3\n",
    "const assert DOUBLED[3] == 8 && EVENS[1] == 3 && BACK[0] == 4 && SWAPPED[1].0 == 4 && SUMS[0] == 7 && ROWS[1] == 7 && BYTES[2] == 3 && STRIDE[0] == 6\n",
    "const RESULT = sum(DOUBLED) + dot_pairs(SWAPPED) + Point::total(MIRROR) + hash() % 7\n",
    "out: u32\n",
    "impl Point {\n",
    "  const fn total<const N: u32>(ps: [Self; N]) -> u32 { let mut a: u32 = 0; for Self { x, y } in ps { a += x + y }; a }\n",
    "  const fn scaled(self, fs: [u32; 2]) -> u32 { let mut a: u32 = 0; for k in fs { a += self.x * k }; a }\n",
    "  const fn mirror<const N: u32>(ps: [Self; N]) -> [Self; N] { [Self { x: y, y: x } for Self { x, y } in ps.rev()] }\n",
    "}\n",
    "fn main() { out += RESULT }\n",
    "// run: [0] -> [47]\n",
);

const LIBRARY: &str = concat!(
    "edition \"2027\"\nstruct Point { x: u32, y: u32 }\n",
    "const fn x() -> u32 { 100 }\nconst fn value() -> u32 { 7 }\n",
    "const fn total<const N: u32>(ps: [Point; N]) -> u32 { let mut a: u32 = 0; for Point { x, y } in ps { a += x + y }; for value in [1, 2] { a += value }; a }\n",
    "const fn xs<const N: u32>(ps: [Point; N]) -> [u32; N] { [x + value for Point { x, y: value } in ps] }\n",
);

const IMPORTER: &str = concat!(
    "edition \"2027\"\nimport \"lib.rc\" as lib\n",
    "const PTS: [lib::Point; 2] = [lib::Point { x: 1, y: 2 }, lib::Point { x: 3, y: 4 }]\n",
    "const XS: [u32; 2] = lib::xs(PTS)\n",
    "const assert lib::total(PTS) == 13 && XS[0] == 3 && XS[1] == 7 && lib::x() == 100 && lib::value() == 7\n",
    "out: u32\nfn main() { out += lib::total(PTS) + XS[1] }\n",
    "// run: [0] -> [20]\n",
);

const PRELUDE: &str = concat!(
    "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum Item { Skip, Add(u32) }\n",
    "const XS: [u32; 4] = [1, 2, 3, 4]\nconst PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]\n",
    "const PTS: [Point; 2] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]\n",
    "const BIG: [u32; 600] = [7; 600]\n",
);

fn program(declarations: &str) -> String {
    format!("{PRELUDE}{declarations}\nout: u32\nfn main() {{ out += 1 }}\n")
}

fn looped(header: &str, body: &str) -> String {
    format!(
        "const fn f(p: Point, e: Item, k: u32) -> u32 {{ let mut acc: u32 = k; {header} {{ {body} }}; acc }}"
    )
}

fn value(expression: &str) -> String {
    format!(
        "const fn f<const N: u32>(k: u32, ns: [u32; N]) -> u32 {{ let made = {expression}; k }}"
    )
}

#[test]
fn const_iter_showcase_and_modifier_order() {
    let file = Temp::with("const-iter.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path, "--json"]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(check.out.trim(), "[]", "{check:?}");
    let test = recant(&["test", path, "--engine", "both"]);
    assert_eq!(test.code, Exit::Ok, "{test:?}");
    assert!(test.out.contains("1/1 vectors passed"), "{test:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(mir.out.contains("+= 47"), "{mir:?}");
    for name in ["reverse", "shift_points", "DOUBLED", "const fn"] {
        assert!(!mir.out.contains(name), "compile-time name leaked: {name}");
    }

    let cases = [
        ("XS", "[1, 2, 3, 4]", 4),
        ("XS.rev()", "[4, 3, 2, 1]", 4),
        ("XS.step_by(2)", "[1, 3]", 2),
        ("XS.rev().step_by(2)", "[4, 2]", 2),
        ("XS.step_by(2).rev()", "[3, 1]", 2),
        ("XS.step_by(3)", "[1, 4]", 2),
        ("XS.rev().step_by(3)", "[4, 1]", 2),
        ("XS.step_by(4).rev()", "[1]", 1),
        ("b\"recant\".rev().step_by(2)", "[116, 97, 101]", 3),
        ("b\"recant\".step_by(2).rev()", "[110, 99, 114]", 3),
        ("[[1, 2], [3, 4]].rev()", "[[3, 4], [1, 2]]", 2),
    ];
    let mut decls = String::new();
    for (idx, (source, _, _)) in cases.iter().enumerate() {
        decls += &format!(
            "const fn walk_{idx}() -> u32 {{ let mut a: u32 = 0; for v in {source} {{ a += 1 }}; a }}\nconst P_{idx} = [v for v in {source}]\nconst C_{idx} = walk_{idx}()\n"
        );
    }
    let order = Temp::with("const-iter-order.rc", &program(&decls));
    let doc = recant(&["doc", order.path().to_str().unwrap()]);
    assert_eq!(doc.code, Exit::Ok, "{doc:?}");
    for (idx, (source, expected, count)) in cases.iter().enumerate() {
        assert!(
            doc.out.contains(&format!("→ `{expected}`")),
            "{source}: {}",
            doc.out
        );
        assert!(
            doc.out.contains(&format!("`walk_{idx}()` → `{count}`")),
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
    let test = recant(&["test", path, "--engine", "both"]);
    std::fs::remove_dir_all(dir.path()).unwrap();
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    assert_eq!(test.code, Exit::Ok, "{test:?}");
    assert!(test.out.contains("1/1 vectors passed"), "{test:?}");
}

#[test]
fn const_iter_rejects_invalid_loops_and_comprehensions() {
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
            "acc += x }; for y in XS { acc += x",
            "`x` is not a constant or local",
        ),
    ] {
        let file = Temp::with("const-iter-bad-loop.rc", &program(&looped(header, body)));
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{header}: {result:?}");
        assert!(
            result.err.contains("R-WF-017") && result.err.contains(message),
            "{header}: {result:?}"
        );
    }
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
            "[n for n in ns.step_by(0)]",
            "step_by requires a positive constant integer",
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
        let file = Temp::with("const-iter-bad-value.rc", &program(&value(expression)));
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{expression}: {result:?}");
        assert!(
            result.err.contains("R-WF-017") && result.err.contains(message),
            "{expression}: {result:?}"
        );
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
        let file = Temp::with("const-iter-bad-const.rc", &program(declaration));
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{declaration}: {result:?}");
        assert!(
            result.err.contains("R-WF-017") && result.err.contains(message),
            "{declaration}: {result:?}"
        );
    }
}

#[test]
fn const_iter_empty_bytes_loop_and_steps_are_bounded() {
    let empty = Temp::with(
        "const-iter-empty.rc",
        &program(
            "const fn empty() -> u32 { let mut n: u32 = 7; for b in b\"\" { n += b }; for b in b\"\".rev() { n += b }; n }\nconst assert empty() == 7",
        ),
    );
    let ok = recant(&["check", empty.path().to_str().unwrap()]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    let spin = Temp::with(
        "const-iter-steps.rc",
        &program(
            "const fn spin() -> u32 { let mut n: u32 = 0; for a in BIG { for b in BIG { n += a + b } }; n }\nconst SPUN = spin()",
        ),
    );
    let fail = recant(&["check", spin.path().to_str().unwrap()]);
    assert_eq!(fail.code, Exit::Diagnostics, "{fail:?}");
    assert!(fail.err.contains("MAX_CONST_STEPS"), "{fail:?}");
}
