#![doc = "Composite `with` locals: duplicate names and runtime-place initializers."]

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

fn program(body: &str) -> String {
    format!("{HEAD}fn main() {{ {body} }}\n")
}

fn refused(body: &str, code: Code) -> Vec<String> {
    let source = program(body);
    let errors = parse_checked(&source).expect_err(body);
    assert!(errors.iter().any(|d| d.code == code), "{body}: {errors:?}");
    for error in &errors {
        assert!(error.span.start <= error.span.end && error.span.end <= source.len());
        assert!(!error.message.contains('$'), "{body}: {errors:?}");
        assert!(!error.message.contains("__"), "{body}: {errors:?}");
    }
    errors.into_iter().map(|d| d.message).collect()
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
