#![doc = "Constant record and tuple source validation."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(head: &str, body: &str) -> String {
    format!("edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\n{head}\nfn main() {{ {body} }}")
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
        let source = source(head, body);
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
        let source = source(head, "");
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
    assert!(parse_checked(&source("p: Point", "p ^= Point { x: 1, y: 2 }")).is_err());
    parse_checked(&source("const N: u32 = (1)\nx: u32", "x += N")).unwrap();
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
        let source = source(head, body);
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
        let source = source(head, body);
        assert!(parse_checked(&source).is_err(), "{source}");
    }
}

#[test]
fn const_records_lookup_cannot_modify_its_index() {
    let head = "const PS: [Point; 4] = [Point { x: i, y: i } for i in 0..4]\np: Point\nx: u32";
    for body in ["p ^= PS[p.x]", "x += PS[x].x"] {
        let source = source(head, body);
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::SelfUpdate),
            "{source}\n{errors:?}"
        );
    }
}
