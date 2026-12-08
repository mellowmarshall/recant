use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
struct Rect { w: u32, h: u32 }
const ARR: [u32; 3] = [1, 2, 3]
const ROWS: [[u32; 2]; 2] = [[1, 2], [3, 4]]
const PAIRS: [(u32, u32); 2] = [(1, 2), (3, 4)]
const PTS: [Point; 2] = [Point { x: 5, y: 6 }, Point { x: 7, y: 8 }]
const SUMS: [u32; 2] = [x + y for [x, y] in ROWS]
const assert SUMS[0] == 3 && SUMS[1] == 7
const assert lets() == 6 + 3 + 10 + 10 + 11
const assert loops() == 10 + 11 + 12
const assert step(4) == 5 && ignore(1, 2) == 2 && dot((1, 2), (3, 4)) == 11
const assert area(Rect { w: 3, h: 4 }) == 12 && area_partial(Rect { w: 3, h: 4 }) == 3
const assert bump_pt(Point { x: 1, y: 2 }) == 3 && sum3(ARR) == 6 && sum3([4, 5, 6]) == 15
const assert nested((Point { x: 1, y: 2 }, [3, 4])) == 10 && swap([1, 2]) == 21
const assert first2(ROWS[0]) == 3 && first2::<2>([8, 9]) == 17 && keep() == 3
const P: Point = Point { x: 2, y: 3 }
const assert P.scale((2, 3), [1, 1]) == 15 && P.grow(4) == 9 && P.x == 2
out: u32
const fn lets() -> u32 {
  let [a, b, c] = ARR
  let [mut x, _] = ROWS[0]
  x += 2
  let [(p, q), (r, s)] = PAIRS
  let [[e, f], [g, h]] = ROWS
  let [Point { x: px, y: py }, _] = PTS
  a + b + c + x + p + q + r + s + e + f + g + h + px + py
}
const fn loops() -> u32 {
  let mut total: u32 = 0
  for [x, y] in ROWS {
    total += x + y
  }
  for [Point { x, y }, _] in [PTS] {
    total += x + y
  }
  for [mut x, y] in ROWS {
    x += y
    total += x
  }
  total + 2
}
const fn step(mut x: u32) -> u32 {
  x += 1
  x
}
const fn ignore(_: u32, x: u32) -> u32 {
  x
}
const fn dot((a, b): (u32, u32), (c, d): (u32, u32)) -> u32 {
  a * c + b * d
}
const fn area(Rect { w, h }: Rect) -> u32 {
  w * h
}
const fn area_partial(Rect { w, .. }: Rect) -> u32 {
  w
}
const fn bump_pt(Point { x: mut a, y }: Point) -> u32 {
  a += y
  a
}
const fn sum3([a, b, c]: [u32; 3]) -> u32 {
  a + b + c
}
const fn nested((Point { x, y }, [a, b]): (Point, [u32; 2])) -> u32 {
  x + y + a + b
}
const fn swap([mut a, b]: [u32; 2]) -> u32 {
  a = a + b * 10
  a
}
const fn first2<const N: u32>(arr: [u32; N]) -> u32 {
  let [a, b] = arr
  a + b
}
const fn keep() -> u32 {
  let v: u32 = 3
  let w = step(v)
  v + w - w
}
impl Point {
  const fn scale(self, (a, b): (u32, u32), [c, d]: [u32; 2]) -> u32 {
    self.x * a + self.y * b + c + d
  }
  const fn grow(mut self, mut k: u32) -> u32 {
    k += 1
    self.x += k
    self.x + self.y - 1
  }
}
fn main() {
  out += lets() + sum3(ARR)
}
// run: [0] -> [46]
"#;

const LIBRARY: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }
const fn area(Point { x, y }: Point, [a, b]: [u32; 2]) -> u32 {
  x * y + a + b
}
const fn step(mut x: u32) -> u32 {
  x += 1
  x
}
"#;

const HEADER: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nenum E { X, Y }\nconst A: [u32; 3] = [1, 2, 3]\nconst T: (u32, u32) = (1, 2)\nconst P: Point = Point { x: 1, y: 2 }\nout: u32\n";

fn check(body: &str) -> crate::support::Ran {
    let file = Temp::with(
        "const-array-param-patterns-case.rc",
        &format!("{HEADER}{body}\nfn main() {{ out += 1 }}\n"),
    );
    recant(&["check", file.path().to_str().unwrap()])
}

#[test]
fn const_array_param_patterns_showcase_engines_and_tools() {
    let file = Temp::with("const-array-param-patterns.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let run = recant(&["run", path]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(run.out.contains("[46]"), "{run:?}");
    for args in [
        vec!["check", path],
        vec!["test", path, "--opt"],
        vec!["test", path, "--engine", "both"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path],
        vec!["doc", path, "--json"],
        vec!["mir", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        match (args[0], args.len()) {
            ("doc", 2) => {
                for text in [
                    "const fn step(mut x: u32) -> u32",
                    "const fn ignore(_: u32, x: u32) -> u32",
                    "const fn dot((a, b): (u32, u32), (c, d): (u32, u32)) -> u32",
                    "const fn area(Rect { w, h }: Rect) -> u32",
                    "const fn area_partial(Rect { w, .. }: Rect) -> u32",
                    "const fn bump_pt(Point { x: mut a, y }: Point) -> u32",
                    "const fn sum3([a, b, c]: [u32; 3]) -> u32",
                    "const fn nested((Point { x, y }, [a, b]): (Point, [u32; 2])) -> u32",
                    "const fn swap([mut a, b]: [u32; 2]) -> u32",
                    "const fn scale(self, (a, b): (u32, u32), [c, d]: [u32; 2]) -> u32",
                    "const fn grow(mut self, mut k: u32) -> u32",
                    "`[x + y for [x, y] in ROWS]` → `[3, 7]`",
                ] {
                    assert!(result.out.contains(text), "{text}: {result:?}");
                }
            }
            ("doc", _) => {
                for text in ["[mut a, b]: [u32; 2]", "(Point { x, y }, [a, b])"] {
                    assert!(result.out.contains(text), "{text}: {result:?}");
                }
            }
            ("lint", _) => assert!(result.out.contains("\"lints\":[]"), "{result:?}"),
            ("mir", _) => {
                assert!(result.out.contains("+= 46"), "{result:?}");
                for name in ["sum3", "lets", "Point", "const fn"] {
                    assert!(!result.out.contains(name), "{name}: {result:?}");
                }
            }
            _ => {}
        }
    }
}

#[test]
fn const_array_param_patterns_format_from_dense_source() {
    let file = Temp::with(
        "const-array-param-patterns-dense.rc",
        "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst R:[[u32;2];2]=[[1,2],[3,4]]\nconst S:[u32;2]=[x+y for[x,y]in R]\nconst fn f(mut k:u32,_:u32,(a,b):(u32,u32),Point{x,y:mut z,..}:Point,[c,[mut d,_],]:[[u32;2];2])->u32{let[p,mut q]=R[0];for[mut t,u]in R{t+=u;k+=t};q+=1;d+=1;z+=1;k+a+b+x+z+c[0]+d+p+q}\nout:u32\nfn main(){out+=S[0]}\n",
    );
    let path = file.path().to_str().unwrap();
    let dense = recant(&["check", path]);
    assert_eq!(dense.code, Exit::Ok, "{dense:?}");
    let unformatted = recant(&["fmt", "--check", path]);
    assert_ne!(unformatted.code, Exit::Ok, "{unformatted:?}");
    let formatted = recant(&["fmt", path]);
    assert_eq!(formatted.code, Exit::Ok, "{formatted:?}");
    for text in [
        "const S: [u32; 2] = [x + y for [x, y] in R]",
        "const fn f(mut k: u32, _: u32, (a, b): (u32, u32), Point { x, y: mut z, .. }: Point, [c, [mut d, _],]: [[u32; 2]; 2]) -> u32 {",
        "  let [p, mut q] = R[0]",
        "  for [mut t, u] in R {",
    ] {
        assert!(formatted.out.contains(text), "{text}: {formatted:?}");
    }
    let canonical = Temp::with("const-array-param-patterns-canonical.rc", &formatted.out);
    let path = canonical.path().to_str().unwrap();
    for args in [vec!["fmt", "--check", path], vec!["check", path]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn const_array_param_patterns_imports_and_generic_impls() {
    let library = Temp::with("const-array-param-patterns-lib.rc", LIBRARY);
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = Temp::with(
        "const-array-param-patterns-import.rc",
        &format!(
            "edition \"2027\"\n\nimport \"{name}\" as lib\n\nconst x: u32 = 9\nconst fn mine(lib::Point {{ x, y }}: lib::Point, mut lib: u32) -> u32 {{\n  lib += x\n  lib + y\n}}\nconst fn pair([lib::Point {{ x: a, .. }}, lib::Point {{ y, .. }}]: [lib::Point; 2]) -> u32 {{\n  a + y\n}}\nconst V: u32 = lib::area(lib::Point {{ x: 2, y: 3 }}, [1, 1]) + lib::step(x)\nconst assert V == 18 && x == 9 && mine(lib::Point {{ x: 2, y: 3 }}, 1) == 6\nconst assert pair([lib::Point {{ x: 2, y: 3 }}, lib::Point {{ x: 4, y: 5 }}]) == 7\nout: u32\nfn main() {{\n  out += V\n}}\n// run: [0] -> [18]\n"
        ),
    );
    let generic = Temp::with(
        "const-array-param-patterns-generic.rc",
        "edition \"2027\"\n\nstruct Buf<const N: u32> { data: [u32; N] }\nconst V: u32 = Buf::<2>::mix([1, 2], 3) + Buf::<2>::pick((7, 8)) + first2([4, 5]) + lead::<2>([6, 7], (1, 9))\nconst assert V == 6 + 9 + 9 + 14\nout: u32\nconst fn first2<const N: u32>(arr: [u32; N]) -> u32 {\n  let [a, b] = arr\n  a + b\n}\nconst fn lead<const N: u32>([a, b]: [u32; N], (mut c, _): (u32, u32)) -> u32 {\n  c += a\n  c + b\n}\nimpl<const N: u32> Buf<N> {\n  const fn mix([a, b]: [u32; N], mut k: u32) -> u32 {\n    k += a\n    k + b\n  }\n  const fn pick((a, _): (u32, u32)) -> u32 {\n    a + N\n  }\n}\nfn main() {\n  out += V\n}\n// run: [0] -> [38]\n",
    );
    for (file, expected) in [(&source, "[18]"), (&generic, "[38]")] {
        let path = file.path().to_str().unwrap();
        for args in [
            vec!["check", path],
            vec!["test", path, "--opt"],
            vec!["test", path, "--engine", "both"],
            vec!["fmt", "--check", path],
            vec!["lint", path, "--json"],
            vec!["doc", path],
        ] {
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        }
        let run = recant(&["run", path]);
        assert!(run.out.contains(expected), "{run:?}");
    }
    for (call, pattern) in [
        ("first2([4, 5, 6])", "let [a, b] = arr"),
        ("lead([6, 7, 8], (1, 9))", "[a, b]: [u32; N]"),
        ("Buf::<3>::mix([1, 2, 3], 3)", "[a, b]: [u32; N]"),
    ] {
        let result = check(&format!(
            "struct Buf<const N: u32> {{ data: [u32; N] }}\nconst V: u32 = {call}\nconst fn first2<const N: u32>(arr: [u32; N]) -> u32 {{ let [a, b] = arr; a + b }}\nconst fn lead<const N: u32>([a, b]: [u32; N], (mut c, _): (u32, u32)) -> u32 {{ c += a; c + b }}\nimpl<const N: u32> Buf<N> {{ const fn mix([a, b]: [u32; N], mut k: u32) -> u32 {{ k += a; k + b }} }}"
        ));
        assert_eq!(result.code, Exit::Diagnostics, "{call}: {result:?}");
        assert!(
            result.err.contains("R-WF-017")
                && result
                    .err
                    .contains("array pattern binds 2 elements but the array has 3"),
            "{call} {pattern}: {result:?}"
        );
    }
}

#[test]
fn const_array_param_patterns_accept_values_and_copy_semantics() {
    for body in [
        "const fn f() -> u32 { let [a, b, c] = A; let [mut x, _, _,] = A; x += 9; x + a + b + c + A[0] }\nconst assert f() == 17",
        "const fn f() -> u32 { let v: [u8; 2] = [97, 98]; let [a, b] = v; a as u32 + b as u32 }\nconst assert f() == 195",
        "const fn f() -> u32 { let [[a, b], [c, d]]: [[u32; 2]; 2] = [[1, 2], [3, 4]]; a + b * c + d }\nconst assert f() == 11",
        "const fn f() -> u32 { let [(a, b), (c, _)] = [(1, 2), (3, 4)]; let [Point { x, .. }, Point { y, .. }] = [P, P]; a + b + c + x + y }\nconst assert f() == 9",
        "const fn f() -> u32 { let [e, _] = [E::Y, E::X]; match e { E::Y => 1, _ => 2 } }\nconst assert f() == 1",
        "const fn f() -> u32 { let mut t: u32 = 0; for [Point { x, y }, _] in [[P, P]] { t += x + y }; for [mut a, b] in [[1, 2], [3, 4]] { a += b; t += a }; t }\nconst assert f() == 13",
        "const V: [u32; 2] = [a * b for [a, b] in [[2, 3], [4, 5]]]\nconst assert V[0] == 6 && V[1] == 20",
        "const fn f(mut x: u32, [mut a, b]: [u32; 2], Point { x: mut px, y }: Point) -> u32 { x += 1; a += b; px += y; x + a + px }\nconst assert f(T.0, [A[0], A[1]], P) == 2 + 3 + 3 && T.0 == 1 && A[0] == 1 && P.x == 1",
        "const fn f(mut arr: [u32; 3], (mut p, mut t): (Point, (u32, u32))) -> u32 { arr[0] = 9; p.x = 7; t.0 = 5; arr[0] + p.x + t.0 }\nconst assert f(A, (P, T)) == 21 && A[0] == 1 && P.x == 1 && T.0 == 1",
        "const fn f(_: u32, _: [u32; 3], (_, b): (u32, u32)) -> u32 { b }\nconst assert f(1, A, T) == 2",
        "const fn f([a, b, c]: [u32; 3]) -> u32 { a + b + c }\nconst fn g(v: [u32; 3]) -> u32 { f(v) + f([v[2], v[1], v[0]]) }\nconst assert g(A) == 12",
        "const assert P.sum([1, 2], (3, 4)) == 13 && P.bump(1) == 3 && P.x == 1\nimpl Point { const fn sum(self, [a, b]: [u32; 2], (c, d): (u32, u32)) -> u32 { self.x + self.y + a + b + c + d } const fn bump(mut self, mut k: u32) -> u32 { k += 1; self.x += k; self.x } }",
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Ok, "{body}: {result:?}");
    }
}

#[test]
fn const_array_param_patterns_reject_invalid_shapes_and_bindings() {
    for (body, message) in [
        (
            "const fn f() -> u32 { let [a, b] = A; a + b }\nconst V: u32 = f()",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const fn f() -> u32 { let [a, b, c, d] = A; a }\nconst V: u32 = f()",
            "array pattern binds 4 elements but the array has 3",
        ),
        (
            "const fn f() -> u32 { let [a, b, c, d] = A; a }",
            "array pattern binds 4 elements but the array has 3",
        ),
        (
            "const fn f() -> u32 { let [a, b] = 5; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a, b] = T; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a, b] = P; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a] = E::X; 1 }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a, b] = b\"ab\"; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [(a, b), _, _] = A; a }",
            "tuple pattern requires a tuple",
        ),
        (
            "const fn f() -> u32 { let [x, x, _] = A; x }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f() -> u32 { let [mut _, a, b] = A; a }",
            "wildcard cannot be mutable",
        ),
        (
            "const fn f() -> u32 { let [a, _, _] = A; a += 1; a }",
            "assignment requires a mutable const fn local",
        ),
        (
            "const fn f() -> u32 { let mut t: u32 = 0; for [a, b] in [A] { t += a }; t }",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const V: [u32; 1] = [x for [mut x, _, _] in [A]]",
            "comprehension binding cannot be mut",
        ),
        (
            "const V: [u32; 1] = [x for [x, _] in [A]]",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const fn f(self: u32) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f(mut self: u32) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f((self, x): (u32, u32)) -> u32 { x }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f(Point { self }: Point) -> u32 { 1 }",
            "self is only valid as an impl receiver",
        ),
        (
            "const fn f([self, x]: [u32; 2]) -> u32 { x }",
            "self is only valid as an impl receiver",
        ),
        (
            "impl Point { const fn g(self, (self, a): (u32, u32)) -> u32 { a } }",
            "self is only valid as an impl receiver",
        ),
        (
            "impl Point { const fn g(self: Point) -> u32 { 1 } }",
            "use self or mut self for a const fn receiver",
        ),
        (
            "impl Point { const fn g([a, b]: [u32; 2], self) -> u32 { a } }",
            "self must be the first const fn parameter",
        ),
        (
            "impl Point { const fn g(self, [a, b]: [u32; 2]) -> u32 { let self = 1; a } }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f((a, b): (u32, u32), a: u32) -> u32 { a }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f([a, a]: [u32; 2]) -> u32 { a }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f<const N: u32>([N, a]: [u32; 2]) -> u32 { a }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { let a: u32 = 1; a }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { for a in 0..2 {}; b }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f(Point { x, y }: Point) -> u32 { match x { 0 => { let y = 1 }, _ => {} }; x }",
            "duplicate, shadowed, or reserved const fn binding",
        ),
        (
            "const fn f(x: u32) -> u32 { x += 1; x }",
            "assignment requires a mutable const fn local",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { a += 1; a }",
            "assignment requires a mutable const fn local",
        ),
        (
            "const fn f(Point { mut x, y }: Point) -> u32 { y += 1; x }",
            "assignment requires a mutable const fn local",
        ),
        (
            "const fn f(mut _: u32) -> u32 { 1 }",
            "wildcard cannot be mutable",
        ),
        (
            "const fn f([a, b]: [u32; 3]) -> u32 { a }",
            "array pattern binds 2 elements but the array has 3",
        ),
        (
            "const fn f([a, b]: u32) -> u32 { a }",
            "array pattern requires an array",
        ),
        (
            "const fn f((a, b): [u32; 2]) -> u32 { a }",
            "tuple pattern requires a tuple",
        ),
        (
            "const fn f(Point { x }: Point) -> u32 { x }",
            "missing struct pattern field; use .. to discard",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { a }\nconst V: u32 = f(A)",
            "constant array length mismatch",
        ),
    ] {
        let result = check(body);
        assert_eq!(result.code, Exit::Diagnostics, "{body}: {result:?}");
        assert!(
            result.err.contains("R-WF-017") && result.err.contains(message),
            "{body}: {result:?}"
        );
    }
}

#[test]
fn const_array_param_patterns_lint_unused_mut_bindings() {
    let source = "edition \"2027\"\n\nstruct Point { x: u32, y: u32 }\nconst V: u32 = a(1) + b((1, 2)) + c(Point { x: 1, y: 2 }) + d([1, 2]) + e([1, 2]) + f(1, [2, 3])\nout: u32\nconst fn a(mut x: u32) -> u32 {\n  x\n}\nconst fn b((mut p, q): (u32, u32)) -> u32 {\n  p + q\n}\nconst fn c(Point { mut x, y: mut z }: Point) -> u32 {\n  x + z\n}\nconst fn d([mut s, n]: [u32; 2]) -> u32 {\n  s + n\n}\nconst fn e(arr: [u32; 2]) -> u32 {\n  let [mut s, t] = arr\n  for [mut u, w] in [arr] {\n    s += u + w\n  }\n  s + t\n}\nconst fn f(mut used: u32, [mut g, h]: [u32; 2]) -> u32 {\n  used += 1\n  g += h\n  used + g\n}\nfn main() {\n  out += V\n}\n// run: [0] -> [23]\n";
    let file = Temp::with("const-array-param-patterns-lint.rc", source);
    let path = file.path().to_str().unwrap();
    let before = recant(&["run", path]);
    assert!(before.out.contains("[23]"), "{before:?}");
    let lint = recant(&["lint", path]);
    assert_ne!(lint.code, Exit::Ok, "{lint:?}");
    assert_eq!(
        lint.out.matches("LINT-009 unused-const-mut").count(),
        6,
        "{lint:?}"
    );
    for name in [
        "changes x.",
        "changes p.",
        "changes z.",
        "changes s.",
        "changes u.",
    ] {
        assert!(lint.out.contains(name), "{name}: {lint:?}");
    }
    for name in ["changes used.", "changes g."] {
        assert!(!lint.out.contains(name), "{name}: {lint:?}");
    }
    let fix = recant(&["lint", "--fix", path]);
    assert_eq!(fix.code, Exit::Ok, "{fix:?}");
    let fixed = std::fs::read_to_string(file.path()).unwrap();
    for text in [
        "const fn a(x: u32) -> u32 {",
        "const fn b((p, q): (u32, u32)) -> u32 {",
        "const fn c(Point { x, y: z }: Point) -> u32 {",
        "const fn d([s, n]: [u32; 2]) -> u32 {",
        "  let [mut s, t] = arr",
        "  for [u, w] in [arr] {",
        "const fn f(mut used: u32, [mut g, h]: [u32; 2]) -> u32 {",
    ] {
        assert!(fixed.contains(text), "{text}: {fixed}");
    }
    for args in [
        vec!["lint", path],
        vec!["fmt", "--check", path],
        vec!["test", path, "--opt"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let after = recant(&["run", path]);
    assert!(after.out.contains("[23]"), "{after:?}");
}
