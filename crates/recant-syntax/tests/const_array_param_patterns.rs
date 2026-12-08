#![doc = "Const array patterns and pattern parameters source checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(items: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nconst A: [u32; 3] = [1, 2, 3]\nconst P: Point = Point {{ x: 1, y: 2 }}\n{items}\nfn main() {{}}"
    )
}

#[test]
fn array_patterns_and_pattern_parameters_bind_copies() {
    for items in [
        "const fn f() -> u32 { let [a, mut b, _,] = A; b += a; b }\nconst assert f() == 3 && A[1] == 2",
        "const fn f() -> u32 { let [[a, b], [c, d]] = [[1, 2], [3, 4]]; let [(e, _), (_, Point { y, .. })] = [(P.x, P), (5, P)]; a + b + c + d + e + y }\nconst assert f() == 13",
        "const fn f() -> u32 { let mut t: u32 = 0; for [mut a, b] in [[1, 2], [3, 4]] { a += b; t += a }; t }\nconst assert f() == 10",
        "const V: [u32; 2] = [a + b for [a, b] in [[1, 2], [3, 4]]]\nconst assert V[0] == 3 && V[1] == 7",
        "const fn f(mut x: u32, _: u32, (a, mut b): (u32, u32), Point { x: px, .. }: Point, [c, mut d, _]: [u32; 3]) -> u32 { x += 1; b += a; d += c; x + b + px + d }\nconst assert f(A[0], 9, (1, 2), P, A) == 2 + 3 + 1 + 3 && A[1] == 2",
        "const fn g<const N: u32>(arr: [u32; N], [a, b]: [u32; N]) -> u32 { let [c, d] = arr; a + b + c + d }\nconst assert g([1, 2], [3, 4]) == 10 && g::<2>([1, 1], [1, 1]) == 4",
        "const assert P.plain() == 3 && P.add([1, 2], 3) == 9 && P.x == 1\nimpl Point { const fn plain(self) -> u32 { self.x + self.y } const fn add(mut self, [a, b]: [u32; 2], mut k: u32) -> u32 { k += a + b; self.x += k; self.x + self.y } }",
    ] {
        let source = source(items);
        parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
}

#[test]
fn invalid_array_patterns_and_parameters_are_invalid_const() {
    for (items, diagnostic) in [
        (
            "const fn f() -> u32 { let [a, b] = A; a }",
            "binds 2 elements but the array has 3",
        ),
        (
            "const fn f() -> u32 { let [a] = P; a }",
            "array pattern requires an array",
        ),
        (
            "const fn f() -> u32 { let [a] = 1; a }",
            "array pattern requires an array",
        ),
        ("const fn f() -> u32 { let [a, a, _] = A; a }", "duplicate"),
        (
            "const fn f() -> u32 { let [mut _, a, _] = A; a }",
            "wildcard",
        ),
        (
            "const V: [u32; 1] = [a for [mut a, _, _] in [A]]",
            "cannot be mut",
        ),
        (
            "const fn g<const N: u32>(arr: [u32; N]) -> u32 { let [a, b] = arr; a + b }\nconst V: u32 = g(A)",
            "binds 2 elements but the array has 3",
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
            "const fn f(self) -> u32 { 1 }",
            "self is only valid in impl const fn",
        ),
        (
            "const fn f((a, b): (u32, u32), a: u32) -> u32 { a }",
            "duplicate",
        ),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { let a = 1; a }",
            "shadowed",
        ),
        ("const fn f(x: u32) -> u32 { x += 1; x }", "mutable"),
        (
            "const fn f([a, b]: [u32; 2]) -> u32 { a += 1; a }",
            "mutable",
        ),
        ("const fn f(mut _: u32) -> u32 { 1 }", "wildcard"),
        (
            "const fn f([a, b]: [u32; 3]) -> u32 { a }",
            "binds 2 elements but the array has 3",
        ),
        (
            "const fn f([a, b]: u32) -> u32 { a }",
            "array pattern requires an array",
        ),
    ] {
        let source = source(items);
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors
                .iter()
                .any(|e| e.code == Code::InvalidConst && e.message.contains(diagnostic)),
            "{source}\n{errors:?}"
        );
    }
}
