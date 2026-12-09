#![doc = "Scoped record and indexed call integration tests."]

use recant_ast::diag::Code;

use recant_syntax::parse_checked;

fn program(body: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u64 }}\nstruct Line {{ origin: Point }}\nstruct Mesh {{ pts: [Point; 4] }}\nenum Mode {{ Off, On(u32) }}\ntype Alias = Point\npts: [Point; 4]\nlines: [Line; 4]\nmesh: Mesh\ni: u32\ndx: u32\nout: u32\nimpl Point {{ fn translate(&mut self, d: &u32) {{ self.x += d }} fn sum<const N: u32>(&self, dst: &mut u32) {{ dst += self.x + N }} fn bump(&mut self, idx: &mut u32) {{ idx += 1 }} }}\nfn pair(a: &mut Point, b: &Point) {{ a.x += b.x }}\nfn main() {{ {body} }}"
    )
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
