#![doc = "Scoped array source integration."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(body: &str) -> String {
    format!(
        "edition \"2027\"\nconst N = 4\ntype Buf = [u32; N]\nstruct Ring<const K: u32> {{ buf: [u32; K], head: u32 }}\nstruct Nested {{ ring: Ring<4> }}\na: [u32; 4]\nx: u32\nother: Ring<4>\nimpl<const K: u32> Ring<K> {{ const CAPACITY = K\n fn advance(&mut self) {{ self.buf[0] += 1 }} fn scratch(&mut self) {{ local tmp: Self {{ tmp.buf[0] += 1; self.head ^= tmp.buf[0]; tmp.buf[0] -= 1 }} delocal tmp; local b: [u32; Self::CAPACITY] {{ b[0] += 1; b[0] -= 1 }} delocal b }} }}\nfn mutate<const K: u32>(b: &mut [u32; K]) {{ b[0] += 1 }}\nfn read<const K: u32>(b: &[u32; K], dst: &mut u32) {{ dst ^= b[0] }}\nfn main() {{ {body} }}"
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
    let errors = parse_checked("edition \"2027\"\nstruct Point { x: u32 }\nfn main() { local pts: [Point; 4] {} delocal pts }").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.code == Code::StructKind && e.message.contains("local arrays of records")),
        "{errors:?}"
    );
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
