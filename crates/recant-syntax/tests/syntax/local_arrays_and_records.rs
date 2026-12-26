#![doc = "Scoped local arrays, records, and indexed call integration tests."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(body: &str) -> String {
    format!(
        "edition \"2027\"\nconst N = 4\ntype Buf = [u32; N]\nstruct Ring<const K: u32> {{ buf: [u32; K], head: u32 }}\nstruct Nested {{ ring: Ring<4> }}\na: [u32; 4]\nx: u32\nother: Ring<4>\nimpl<const K: u32> Ring<K> {{ const CAPACITY = K\n fn advance(&mut self) {{ self.buf[0] += 1 }} fn scratch(&mut self) {{ local tmp: Self {{ tmp.buf[0] += 1; self.head ^= tmp.buf[0]; tmp.buf[0] -= 1 }} delocal tmp; local b: [u32; Self::CAPACITY] {{ b[0] += 1; b[0] -= 1 }} delocal b }} }}\nfn mutate<const K: u32>(b: &mut [u32; K]) {{ b[0] += 1 }}\nfn read<const K: u32>(b: &[u32; K], dst: &mut u32) {{ dst ^= b[0] }}\nfn main() {{ {body} }}"
    )
}

fn program(body: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u64 }}\nstruct Line {{ origin: Point }}\nstruct Mesh {{ pts: [Point; 4] }}\nenum Mode {{ Off, On(u32) }}\ntype Alias = Point\npts: [Point; 4]\nlines: [Line; 4]\nmesh: Mesh\ni: u32\ndx: u32\nout: u32\nimpl Point {{ fn translate(&mut self, d: &u32) {{ self.x += d }} fn sum<const N: u32>(&self, dst: &mut u32) {{ dst += self.x + N }} fn bump(&mut self, idx: &mut u32) {{ idx += 1 }} }}\nfn pair(a: &mut Point, b: &Point) {{ a.x += b.x }}\nfn main() {{ {body} }}"
    )
}

#[test]
fn local_arrays_shapes_and_language_integration() {
    for body in [
        "local b: [u32; N * 2] { b[0] += 1; b[0] <=> b[1]; x ^= b[1]; b[1] -= 1; x ^= len(b) } delocal b",
        "let b: Buf; cant mutate(&mut b); cant read(&b, &mut x); recant mutate(&mut b)",
        "local b: [u32; len(a)] { x <=> b[0]; x <=> b[0] } delocal b",
        "with { let b: [u32; 4]; b[0] += 1 } do { x ^= b[0]; cant read(&b, &mut x); x ^= len(b) }",
        "local r: Ring<4> { cant r.advance(); cant read(&r.buf, &mut x); recant r.advance(); cant mutate(&mut r.buf); recant mutate(&mut r.buf); r <=> other; r <=> other } delocal r",
        "with { let r: Ring<4>; cant r.advance() } do { x ^= r.buf[0] }",
        "local r: Nested { r.ring.buf[3] += 1; r.ring.buf[3] -= 1 } delocal r",
        "cant other.scratch()",
        "with { let b: [u32; 4]; let c: [u32; len(b)]; cant mutate(&mut c) } do { cant read(&c, &mut x) }",
    ] {
        parse_checked(&source(body)).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
    for ty in [
        "word", "u32", "i32", "u16", "i16", "u8", "i8", "bool", "u64", "i64",
    ] {
        let body =
            format!("local b: [{ty}; 4] {{ b[0] ^= 1; b[0] <=> b[3]; b[3] ^= 1 }} delocal b");
        parse_checked(&source(&body)).unwrap_or_else(|e| panic!("{ty}: {e:?}"));
    }
}

#[test]
fn local_arrays_l6_and_l8_refusals() {
    for mutation in [
        "b[0] += 1",
        "b[0] <=> x",
        "b[0] <=> b[1]",
        "cant mutate(&mut b)",
    ] {
        let body = format!("with {{ let b: [u32; 4]; b[0] += 1 }} do {{ {mutation} }}");
        let errors = parse_checked(&source(&body)).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::WithUncompute),
            "{mutation}: {errors:?}"
        );
    }
    for mutation in [
        "r.buf[0] += 1",
        "r <=> other",
        "cant r.advance()",
        "cant mutate(&mut r.buf)",
    ] {
        let body = format!("with {{ let r: Ring<4>; cant r.advance() }} do {{ {mutation} }}");
        let errors = parse_checked(&source(&body)).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::WithUncompute),
            "{mutation}: {errors:?}"
        );
    }
    for declaration in ["secret b: [u32; 4]", "b: secret [u32; 4]", "b: SecretBuf"] {
        for body in [
            format!("local {declaration} {{ x ^= b[0] }} delocal b"),
            format!("with {{ let {declaration} }} do {{ x ^= b[0] }}"),
        ] {
            let src =
                source(&body).replace("type Buf", "type SecretBuf = secret [u32; 4]\ntype Buf");
            let errors = parse_checked(&src).unwrap_err();
            assert!(
                errors.iter().any(|e| e.code == Code::SecretFlow),
                "{declaration}: {errors:?}"
            );
        }
    }
    let errors = parse_checked(&source(
        "local secret r: Ring<4> { x ^= r.buf[0] } delocal r",
    ))
    .unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == Code::SecretFlow),
        "{errors:?}"
    );
}

#[test]
fn local_arrays_invalid_declarations_are_diagnostics() {
    for body in [
        "local b {} delocal b",
        "local b: [u32; 0] {} delocal b",
        "local b: [u32; 4] = 0 {} delocal b = 0",
        "let b: [u32; 4] = 0",
        "local b: [Ring<4>; 4] {} delocal b",
        "local b: [u64; 4294967295] {} delocal b",
    ] {
        let src = source(body);
        let errors = parse_checked(&src).expect_err(body);
        assert!(errors.iter().all(|e| e.span.end <= src.len()), "{errors:?}");
    }
    let records = recant_syntax::contracts::parse("edition \"2027\"\nstruct Point { x: u32 }\nfn main() { local pts: [Point; 4] {} delocal pts }").unwrap();
    assert_eq!(records.arrays.len(), 1);
    assert_eq!(records.arrays[0].len, 4);
    let errors = parse_checked(
        "edition \"2027\"\nx: u32\nfn main() { x ^= m[0]; local b: [u32; 4] {} delocal b }",
    )
    .unwrap_err();
    assert!(
        errors.iter().any(|e| e.code == Code::RawMemoryMix),
        "{errors:?}"
    );
}

#[test]
fn local_arrays_reject_enclosing_local_shadowing() {
    for body in [
        "local buf: [u32; 4] { local buf: [u32; 4] {} delocal buf } delocal buf",
        "let buf: [u32; 4]; let buf: [u32; 4];",
        "local x: u32 = 0 { local x: [u32; 4] {} delocal x } delocal x = 0",
        "for i in 0..4 { local i: [u32; 4] {} delocal i }",
        "local r: Ring<4> { local r: [u32; 4] {} delocal r } delocal r",
    ] {
        let errors = parse_checked(&source(body)).expect_err(body);
        assert!(
            errors.iter().any(|e| e.code == Code::Shadow),
            "{body}: {errors:?}"
        );
    }
    parse_checked(&source(
        "local buf: [u32; 4] {} delocal buf; local buf: [u32; 4] {} delocal buf",
    ))
    .unwrap();
}

#[test]
fn local_records_and_indexed_calls() {
    for body in [
        "local tmp: Point { tmp.x += dx; cant tmp.translate(&dx); recant tmp.translate(&dx); tmp.x -= dx } delocal tmp",
        "local tmp: Alias { tmp.y += 1; tmp.y -= 1 } delocal tmp",
        "local tmp: Line { tmp.origin.x += 1; tmp.origin.x -= 1 } delocal tmp",
        "local tmp: Mode { match tmp { Mode::Off => {}, Mode::On(value) => { out += value } } } delocal tmp",
        "with { let tmp: Point; tmp.x += dx } do { out += tmp.x; cant tmp.sum::<2>(&mut out) }",
        "cant pts[i].translate(&dx); recant pts[i].translate(&dx)",
        "cant mesh.pts[i].sum::<2 * 2>(&mut out)",
        "cant lines[i].origin.translate(&dx)",
        "cant Point::translate(&mut pts[i], &dx)",
        "let tmp: Point; tmp.x += dx; out += tmp.x; tmp.x -= dx",
        "local tmp: Point { local line: Line { line.origin.x += 1; line.origin.x -= 1 } delocal line; cant tmp.translate(&dx); recant tmp.translate(&dx) } delocal tmp",
    ] {
        parse_checked(&program(body)).unwrap_or_else(|errors| panic!("{body}: {errors:?}"));
    }
}

#[test]
fn local_records_and_indexed_calls_refuse_conflicts() {
    for (body, code) in [
        ("local tmp: Point {} delocal other", Code::UnmatchedDelocal),
        ("local tmp: u32 {} delocal tmp", Code::StructKind),
        ("cant pts[i].bump(&mut i)", Code::BorrowConflict),
        ("cant pair(&mut pts[i], &pts[0])", Code::BorrowConflict),
        ("cant pts[i].translate(&pts[0].x)", Code::BorrowConflict),
        (
            "local tmp = 0 { local rec: Point { out += rec } delocal rec } delocal tmp = 0",
            Code::StructKind,
        ),
        (
            "local tmp = 0 { local tmp: Point { out += tmp.x } delocal tmp } delocal tmp = 0",
            Code::Shadow,
        ),
        (
            "local tmp: Point { local tmp: Line { tmp.origin.x += 1; tmp.origin.x -= 1 } delocal tmp } delocal tmp",
            Code::Shadow,
        ),
        (
            "local tmp: Point { local tmp = 0 { out += tmp } delocal tmp = 0 } delocal tmp",
            Code::Shadow,
        ),
        (
            "local secret tmp: Point { out += tmp.x } delocal tmp",
            Code::SecretFlow,
        ),
    ] {
        let source = program(body);
        let errors = parse_checked(&source).expect_err(body);
        assert!(errors.iter().any(|d| d.code == code), "{body}: {errors:?}");
        assert!(
            errors
                .iter()
                .all(|d| d.span.start <= d.span.end && d.span.end <= source.len())
        );
    }
}

#[test]
fn local_records_indexed_generics_and_secret_types() {
    let generic = program("cant process::<2>(&mut pts, &i, &dx)").replace("fn main()", "fn process<const N: u32>(values: &mut [Point; N * 2], index: &u32, delta: &u32) { cant values[index].translate(&delta); recant values[index].translate(&delta) }\nfn main()");
    parse_checked(&generic).unwrap();
    for source in [
        program("local tmp: Alias { out += tmp.x } delocal tmp")
            .replace("type Alias = Point", "type Alias = secret Point"),
        program("cant pts[i].translate(&dx)").replace("i: u32", "secret i: u32"),
        program("cant pts[i].sum::<1>(&mut out)")
            .replace("pts: [Point; 4]", "secret pts: [Point; 4]"),
        program("local tmp: Point { out += tmp.x } delocal tmp").replace("x: u32", "x: secret u32"),
    ] {
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|d| matches!(d.code, Code::SecretFlow | Code::SecretAddress)),
            "{errors:?}"
        );
    }
}

#[test]
fn local_records_reject_invalid_types_and_global_index_mutation() {
    for source in [
        program("local tmp: Point = 0 {} delocal tmp = 0"),
        program("local tmp: Missing {} delocal tmp"),
        program("cant dx[0].translate(&dx)"),
        program("cant missing[0].translate(&dx)"),
        program("cant pts[0].absent()"),
    ] {
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().all(|d| d.span.end <= source.len()),
            "{errors:?}"
        );
    }
    for (body, extra) in [
        (
            "cant pts[i].change()",
            "impl Point { fn change(&mut self) { i += 1 } }",
        ),
        (
            "cant pts[i + dx].change()",
            "impl Point { fn change(&mut self) { cant mutate() } }\nfn mutate() { dx += 1 }",
        ),
        (
            "cant pts[i].peek()",
            "impl Point { fn peek(&self) { out += pts[0].x } }",
        ),
    ] {
        let source = program(body).replace("fn main()", &format!("{extra}\nfn main()"));
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|d| d.code == Code::BorrowConflict),
            "{source}: {errors:?}"
        );
    }
}

#[test]
fn local_records_shared_array_calls() {
    for (method, expected) in [
        ("sum::<2>(&mut n)", None),
        ("translate(&n)", Some(Code::BorrowMutation)),
    ] {
        let source = program("").replace(
            "fn main()",
            &format!("fn pass(p: &[Point; 4], n: &mut u32) {{ cant p[0].{method} }}\nfn main()"),
        );
        let result = parse_checked(&source);
        if let Some(code) = expected {
            assert!(result.unwrap_err().iter().any(|d| d.code == code));
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn local_records_indexed_argument_modes_and_secret_storage() {
    for call in [
        "cant Point::translate(&mut values[0], &delta)",
        "cant take(values[0])",
    ] {
        let source = program("").replace("fn main()", &format!("fn take(p: Point) {{ p.x += 1 }}\nfn shared(values: &[Point; 4], delta: &u32) {{ {call} }}\nfn main()"));
        let errors = parse_checked(&source).unwrap_err();
        assert!(
            errors.iter().any(|d| d.code == Code::BorrowMutation),
            "{errors:?}"
        );
    }
    for call in [
        "cant inspect(&scalars[0])",
        "cant scalars[0].read(&out)",
        "cant pts[0].associated()",
    ] {
        let source = program(call).replace("fn main()", "fn inspect(p: &Point) {}\nimpl Point { fn associated(p: &mut Point) {} }\nfn main()").replace("i: u32", "scalars: [u32; 4]\ni: u32");
        assert!(parse_checked(&source).is_err(), "{source}");
    }
    let source = "edition \"2027\"\nstruct Point { x: secret u32, y: u64 }\ntype SecretP = secret Point\nsecret pts: [Point; 2]\nsecret out: u64\nimpl Point { fn read(secret &self, dst: &mut secret u64) { dst += self.y } }\nfn main() { local tmp: SecretP { tmp.y += 1; cant tmp.read(&mut out); tmp.y -= 1 } delocal tmp; cant pts[0].read(&mut out) }\n";
    parse_checked(source).unwrap();
}
