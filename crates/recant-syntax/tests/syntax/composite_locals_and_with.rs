#![doc = "Initialized composite locals and composite `with` locals through source checking."]

use crate::check_harness::reject_code;
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const HEAD: &str = "edition \"2027\"
enum Mode { A, B }
enum Other { X, Y }
enum Tagged { Off, On(u32) }
struct Inner { w: u64, ok: bool }
struct Point { x: u32, y: u32, mode: Mode, inner: Inner, row: [u32; 2] }
struct Twin { x: u32, y: u32, mode: Mode, inner: Inner, row: [u32; 2] }
struct Cell { x: u32, y: u32 }
const M: (Mode, u8) = (Mode::B, 1)
const C: Cell = Cell { x: 1, y: 2 }
x: u32
i: u32
mv: Mode
smv: secret Mode
tv: Tagged
stv: secret Tagged
pt: Point
spt: secret Point
pair: (u32, bool)
arr: [u32; 2]
cells: [Cell; 2]
sout: secret u32
fn take(e: &Mode, p: &Point, out: &mut u32) {
  with { let f: Mode = e; let q: Point = p } do { if f == Mode::B { out += q.y } }
}
";

fn source(head: &str, body: &str) -> String {
    format!(
        "edition \"2027\"\nstruct Point {{ x: u32, y: u32 }}\nout: u32\nx: u32\n{head}\nfn main() {{ {body} }}"
    )
}

fn program(body: &str) -> String {
    format!("{HEAD}fn main() {{ {body} }}\n")
}

fn refused(body: &str, code: Code) -> Vec<String> {
    let source = program(body);
    let errors = reject_code(&source, code);
    for error in &errors {
        assert!(error.span.start <= error.span.end && error.span.end <= source.len());
        assert!(!error.message.contains('$'), "{body}: {errors:?}");
        assert!(!error.message.contains("__"), "{body}: {errors:?}");
    }
    errors.into_iter().map(|d| d.message).collect()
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

#[test]
fn runtime_places_initialize_typed_composite_locals() {
    for body in [
        "with { let e: Mode = mv } do { if e == Mode::B { x += 1 } }",
        "with { let e: secret Mode = smv } do { sout ^= e.tag }",
        "with { let e: secret Mode = mv } do { sout ^= e.tag }",
        "with { let t: Tagged = tv } do { if let Tagged::On(v) = t { x += v } }",
        "with { let p: Point = pt } do { x += p.x + p.row[1]; if p.mode == Mode::B { x += 1 }; if p.inner.ok { x += 2 } }",
        "with { let q: secret Point = spt } do { sout += q.x + q.row[0] }",
        "with { let e: Mode = pt.mode; let n: Inner = pt.inner } do { if e == Mode::B && n.ok { x += 1 } }",
        "with { let p: Point = pt } do { with { let d: Mode = p.mode; let n: Inner = p.inner } do { if d == Mode::B && n.ok { x += 1 } } }",
        "with { let c: (u32, bool) = pair } do { if c.1 { x += c.0 } }",
        "with { let r: [u32; 2] = arr } do { x += r[1] }",
        "with { let q: Cell = cells[i] } do { x += q.y }",
        "cant take(&mv, &pt, &mut x)",
        "local p: Point = pt { x += p.y } delocal p = pt",
        "local e: Mode = mv { if e == Mode::B { x += 1 } } delocal e = mv",
        "with { let e: Mode = M.0 } do { if e == Mode::B { x += 1 } }",
        "with { let e: secret Mode = M.0 } do { sout ^= e.tag }",
        "with { let c: Cell = C } do { x += c.y }",
        "with { let c: Cell = Cell { x: 1, y: 2 } } do { x += c.x }",
        "with { let a: Cell = C } do { x += a.x }; with { let a = M.0 } do { if a == Mode::B { x += 1 } }",
    ] {
        parse_checked(&program(body)).unwrap_or_else(|errors| panic!("{body}: {errors:?}"));
    }
}

#[test]
fn duplicate_and_shadowed_composite_locals_are_refused() {
    for body in [
        "with { let e = M.0; let e = M.0 } do { x += 1 }",
        "with { let e: Mode = mv; let e: Mode = mv } do { x += 1 }",
        "with { let c: Cell = C; let c: Cell = C } do { x += 1 }",
        "with { let r: [u32; 2] = arr; let r: [u32; 2] = arr } do { x += 1 }",
        "with { let a = 1; let a: Cell = C } do { x += 1 }",
        "with { let a: Cell = C; let a = 1 } do { x += 1 }",
        "with { let a = 1; let a = M.0 } do { x += 1 }",
        "with { let a = M.0; let a = 1 } do { x += 1 }",
        "with { let r: [u32; 2] = arr; let r: Cell = C } do { x += 1 }",
        "with { let r: Cell = C; let r: [u32; 2] = arr } do { x += 1 }",
        "with { let a = 1 } do { with { let a: Cell = C } do { x += 1 } }",
        "with { let a: Cell = C } do { with { let a: Cell = C } do { x += 1 } }",
        "with { let a: Cell = C } do { with { let a = M.0 } do { x += 1 } }",
        "with { let a = M.0 } do { with { let a: [u32; 2] = arr } do { x += 1 } }",
        "local a: Cell = C { local a: Cell = C { x += 1 } delocal a = C } delocal a = C",
        "local a = 1 { local a: Cell = C { x += 1 } delocal a = C } delocal a = 1",
        "local a: [u32; 2] = arr { local a = 1 { x += 1 } delocal a = 1 } delocal a = arr",
        "local a: Cell = C { with { let a: Mode = mv } do { x += 1 } } delocal a = C",
    ] {
        refused(body, Code::Shadow);
    }
}

#[test]
fn runtime_initializers_require_the_exact_nominal_type() {
    for body in [
        "with { let e: Other = mv } do { x += 1 }",
        "with { let p: Twin = pt } do { x += 1 }",
        "with { let e: Mode = 1 } do { x += 1 }",
        "with { let e: Mode = x } do { x += 1 }",
        "with { let e: Mode = tv } do { x += 1 }",
        "with { let e: Tagged = mv } do { x += 1 }",
        "with { let e: Other = pt.mode } do { x += 1 }",
        "with { let p: Point = cells[i] } do { x += 1 }",
        "with { let c: (u32, u32) = pair } do { x += 1 }",
        "with { let r: [u32; 3] = arr } do { x += 1 }",
        "local e: Other = mv { x += 1 } delocal e = mv",
    ] {
        refused(body, Code::TypeMismatch);
    }
    for body in [
        "with { let p: Point = p } do { x += 1 }",
        "with { let e: Mode = e } do { x += 1 }",
    ] {
        refused(body, Code::SelfUpdate);
    }
}

#[test]
fn secret_sources_name_the_user_local() {
    for (body, code, text) in [
        (
            "with { let e: Mode = smv } do { x += 1 }",
            Code::SecretFlow,
            "public `e` from secret `smv.tag`",
        ),
        (
            "with { let e = smv } do { x += 1 }",
            Code::SecretFlow,
            "public `e` from secret `smv`",
        ),
        (
            "with { let p: Point = spt } do { x += 1 }",
            Code::SecretFlow,
            "public `p.inner.w` from secret `spt.inner.w`",
        ),
        (
            "with { let c: secret Cell = C } do { with { let d: Cell = c } do { x += 1 } }",
            Code::SecretFlow,
            "public `d.y` from secret `c.y`",
        ),
        (
            "with { let e: secret Mode = mv } do { with { let d: Mode = e } do { x += 1 } }",
            Code::SecretFlow,
            "public `d` from secret `e`",
        ),
        (
            "with { let e: secret Mode = smv } do { if e == Mode::B { x += 1 } }",
            Code::SecretControl,
            "reads secret `e`",
        ),
        (
            "with { let p: secret Point = spt } do { if p.mode == Mode::B { x += 1 } }",
            Code::SecretControl,
            "reads secret `p.mode`",
        ),
        (
            "with { let p: secret Point = spt } do { x += p.x }",
            Code::SecretFlow,
            "public `x` from secret `p.x`",
        ),
        (
            "with { let p: secret Point = pt } do { x += p.row[1] }",
            Code::SecretFlow,
            "public `x`",
        ),
    ] {
        let messages = refused(body, code);
        assert!(
            messages.iter().any(|m| m.contains(text)),
            "{body}: {messages:?}"
        );
    }
}

#[test]
fn body_writes_to_a_copied_source_or_local_are_refused() {
    for (body, text) in [
        (
            "with { let e: Mode = mv } do { mv.tag += 1 }",
            "writes `mv.tag`, which its setup reads",
        ),
        (
            "with { let e: Mode = mv } do { e.tag += 1 }",
            "writes local `e.tag`, which its setup writes",
        ),
        (
            "with { let p: Point = pt } do { pt.x += 1 }",
            "writes `pt.x`, which its setup reads",
        ),
        (
            "with { let p: Point = pt } do { p.x += 1 }",
            "writes local `p.x`, which its setup writes",
        ),
        (
            "with { let p: Point = pt } do { p.row[0] += 1 }",
            "writes local `p.row`, which its setup writes",
        ),
        (
            "with { let r: [u32; 2] = arr } do { arr[1] += 1 }",
            "writes `arr`, which its setup reads",
        ),
        (
            "with { let r: [u32; 2] = arr } do { r[0] += 1 }",
            "writes local `r`, which its setup writes",
        ),
        (
            "with { let q: Cell = cells[i] } do { cells[0].x += 1 }",
            "writes `cells.x`, which its setup reads",
        ),
        (
            "with { let q: Cell = cells[i] } do { i += 1 }",
            "writes `i`, which its setup reads",
        ),
        (
            "with { let p: Point = pt } do { p.inner.w += 1 }",
            "writes local `p.inner.w`, which its setup writes",
        ),
        (
            "with { let p: Point = pt } do { pt.inner.w += 1 }",
            "writes `pt.inner.w`, which its setup reads",
        ),
    ] {
        let messages = refused(body, Code::WithUncompute);
        assert_eq!(messages.len(), 1, "{body}: {messages:?}");
        assert!(
            messages.iter().any(|m| m.contains(text)),
            "{body}: {messages:?}"
        );
    }
    for (body, text) in [
        (
            "with { let t: secret Tagged = stv } do { match t { Tagged::Off => {}, Tagged::On(v) => { sout += v } } }",
            "secret `t.tag`",
        ),
        (
            "with { let t: secret Tagged = stv } do { if let Tagged::On(v) = t { sout += v } }",
            "secret `t.tag`",
        ),
        (
            "match stv { Tagged::Off => {}, Tagged::On(v) => { sout += v } }",
            "secret `stv.tag`",
        ),
    ] {
        let messages = refused(body, Code::SecretControl);
        assert!(
            messages.iter().any(|m| m.contains(text)),
            "{body}: {messages:?}"
        );
    }
}
