#![doc = "Initialized composite local source contracts."]
use recant_syntax::parse_checked;

fn source(head: &str, body: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nout: u32\nx: u32\n{head}\nfn main() {{ {body} }}"
    )
}

#[test]
fn composite_locals_literals_and_copies() {
    for (head, body) in [
        (
            "",
            "with { let p: Point = Point { y: 2, x: x, } } do { out += p.x + p.y }",
        ),
        (
            "",
            "with { let t: (u32, u64) = (x, 18446744073709551615,) } do { out += t.0 }",
        ),
        ("", "with { let a: [u32; 2] = [x, 2] } do { out += a[0] }"),
        (
            "",
            "with { let a: [[u32; 2]; 2] = [[x; 2]; 2] } do { out += a[1][0] }",
        ),
        (
            "",
            "with { let a: [Point; 2] = [Point { x: x, y: 1 }; 2] } do { out += a[1].x }",
        ),
        (
            "",
            "with { let a: [(u32, u64); 2] = [(x, 9); 2] } do { out += a[1].0 }",
        ),
        (
            "struct Nest { p: Point, t: (u32, (bool, i64)), a: [u32; 2] }",
            "with { let n: Nest = Nest { a: [x; 2], t: (3, (true, -9223372036854775808)), p: Point { x: 1, y: 2 } } } do { out += n.p.x }",
        ),
        (
            "const P: Point = Point { x: 2, y: 3 }",
            "with { let p: Point = P; let q: Point = p } do { out += q.y }",
        ),
        ("p: Point", "with { let q: Point = p } do { out += q.x }"),
        (
            "a: [u32; 2]",
            "with { let b: [u32; 2] = a } do { out += b[1] }",
        ),
        (
            "const A: [u32; 2] = [1, 2]",
            "with { let b: [u32; 2] = A } do { out += b[1] }",
        ),
        (
            "const A: [Point; 2] = [Point { x: 2, y: 3 }; 2]",
            "with { let p: Point = A[x] } do { out += p.y }",
        ),
        (
            "a: [Point; 2]",
            "with { let p: Point = a[x] } do { out += p.y }",
        ),
        (
            "",
            "local p: Point = Point { x: 1, y: 2 } { p.x += 1; out += p.x } delocal p = Point { x: 2, y: 2 }",
        ),
        (
            "",
            "local p: Point = Point { x: 1, y: 2 } { p.x ^= 1; p.y ^= 2 } delocal p",
        ),
        (
            "",
            "local p: Point { p.x ^= 1; p.y ^= 2 } delocal p = Point { x: 1, y: 2 }",
        ),
        (
            "secret key: u32",
            "with { let secret p: Point = Point { x: key, y: 0 } } do { skip }",
        ),
        (
            "impl Point { fn read(&self, dest: &mut u32) { with { let p: Self = Self { x: self.x, y: self.y } } do { dest += p.x } } }",
            "",
        ),
    ] {
        let src = source(head, body);
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
}

#[test]
fn composite_locals_reject_invalid() {
    for (head, body) in [
        ("", "with { let p: Point = Point { x: 1 } } do {}"),
        ("", "with { let p: Point = Point { x: 1, x: 2 } } do {}"),
        ("", "with { let p: Point = Point { x: 1, z: 2 } } do {}"),
        (
            "struct Other { x: u32, y: u32 }",
            "with { let p: Point = Other { x: 1, y: 2 } } do {}",
        ),
        ("", "with { let p: Point = Point { x: p.x, y: 0 } } do {}"),
        (
            "",
            "with { let p: Point = Point { x: x, y: 0 } } do { x += 1 }",
        ),
        (
            "",
            "with { let p: Point = Point { x: x, y: 0 }; x += 1 } do {}",
        ),
        (
            "secret key: u32",
            "with { let p: Point = Point { x: key, y: 0 } } do {}",
        ),
        ("", "with { let t: (u32, u64) = (1, 2, 3) } do {}"),
        ("", "with { let a: [u32; 2] = [1] } do {}"),
        ("", "with { let a: [u32; 2] = [1; 3] } do {}"),
        ("", "with { let t: (u8, u32) = (256, 1) } do {}"),
        ("", "with { let t: (u32, u32) = (true, 1) } do {}"),
        ("", "local p: Point { skip } delocal p = p"),
        (
            "",
            "local p: Point { skip } delocal p = Point { x: p.y, y: 0 }",
        ),
    ] {
        let src = source(head, body);
        assert!(parse_checked(&src).is_err(), "{src}");
    }
    assert!(
        parse_checked(
            "struct Point { var x } proc main with let p: Point = Point { x: 1 } do skip end end"
        )
        .is_err()
    );
}

#[test]
fn composite_locals_signed_ranges_and_types() {
    for (ty, low, high, below, above) in [
        ("i8", "-128", "127", "-129", "128"),
        ("i16", "-32768", "32767", "-32769", "32768"),
        (
            "i32",
            "-2147483648",
            "2147483647",
            "-2147483649",
            "2147483648",
        ),
        (
            "i64",
            "-9223372036854775808",
            "9223372036854775807",
            "-9223372036854775809",
            "9223372036854775808",
        ),
        (
            "u64",
            "0",
            "18446744073709551615",
            "-1",
            "18446744073709551616",
        ),
    ] {
        for value in [low, high] {
            let src = source(
                "",
                &format!("with {{ let t: ({ty}, bool) = ({value}, false) }} do {{}}"),
            );
            parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
        }
        for value in [below, above] {
            let src = source(
                "",
                &format!("with {{ let t: ({ty}, bool) = ({value}, false) }} do {{}}"),
            );
            assert!(parse_checked(&src).is_err(), "{src}");
        }
    }
    for body in [
        "with { let p: Point = Point { x: (1), y: 2 } } do {}",
        "with { let b: (bool, bool) = (!true, false || true) } do {}",
        "local t: (u32, u64) = (1, 4294967297) { t.0 += 1 } delocal t = (2, 4294967297)",
        "local a: [u32; 2] = [1, 2] { a[0] += 1 } delocal a = [2, 2]",
        "with { let t: (u32, u64) = (1, 2); let copy: (u32, u64) = t } do {}",
    ] {
        parse_checked(&source("", body)).unwrap();
    }
    for (head, body) in [
        ("a: [u32; 3]", "with { let b: [u32; 2] = a } do {}"),
        ("t: (u64, u32)", "with { let b: (u32, u64) = t } do {}"),
        ("secret a: [u32; 2]", "with { let b: [u32; 2] = a } do {}"),
        ("secret p: Point", "local q: Point {} delocal q = p"),
        (
            "v: u64",
            "with { let p: Point = Point { x: v, y: 0 } } do {}",
        ),
    ] {
        let src = source(head, body);
        assert!(parse_checked(&src).is_err(), "{src}");
    }
}

#[test]
fn composite_locals_qualified_and_imported() {
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "points.rc" {
            Ok("edition \"2027\"\nstruct Point { x: u32, y: u32 }\nfn read(dst: &mut u32) { local p: Point = Point { x: 1, y: 2 } { dst += p.x } delocal p = Point { x: 1, y: 2 } }".into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let source = "edition \"2027\"\nimport \"points.rc\" as lib\nout: u32\nfn main() { with { let p: lib::Point = lib::Point { y: 2, x: 1 } } do { out += p.y }; cant lib::read(&mut out) }";
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), source, &read)
        .unwrap();
}
