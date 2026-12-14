#![doc = "Const generic compilation and diagnostic cases."]

use recant_ast::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};
use std::path::Path;

#[test]
fn const_generics_showcase_and_inference() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generics.rc");
    parse_file_checked(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    for source in [
        "type Word = u64\na4: [Word; 4]\nresult: u64\nfn sum<const N: u32>(a: &[Word; N], out: &mut u64) { for i in 0..N { local v: Word = 0 { v ^= a[i]; out += v; v ^= a[i] } delocal v = 0 } }\nfn main() { cant sum(&a4, &mut result); recant sum::<4>(&a4, &mut result) }",
        "struct S { buf: [u32; 4] }\ns: S\nresult: u32\nfn sum<const N: u32>(a: &[u32; N], out: &mut u32) { out += N }\nfn pass(a: &S, out: &mut u32) { cant sum(&a.buf, out) }\nfn main() { cant pass(&s, &mut result) }",
        "const K = 4\nresult: u32\nfn add<const N: u32>(x: &mut u32) { x += N }\nfn add__const_4_0() {}\nfn main() { cant add::<K>(&mut result); recant add::<4>(&mut result); cant add::<'A'>(&mut result) }",
        "fn unused<const N: u32>(a: &[u32; N]) { for i in 0..N {} }\nfn main() {}",
        "result: u32\nfn f<const N: u32>(x: &mut u32) requires x < N ensures x == old(x) + N { if N > 0 { x += N } fi N > 0 }\nfn main() { cant f::<4>(&mut result) }",
        "result: u32\nfn f<const N: u32>(x: &mut u32) { for i in 1..=N { x += 1 }; x ^= 1 << N }\nfn main() { cant f::<4>(&mut result) }",
    ] {
        parse_checked(&format!("edition \"2027\"\n{source}")).unwrap();
    }
}

#[test]
fn const_generics_rejections_and_spans() {
    for (source, code, spelling) in [
        (
            "import \"unused.rc\" as N\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "const f = 2\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "f",
        ),
        (
            "fn f<const N: u32>(a: &u32, a: &u32) {}\nfn main() {}",
            Code::Duplicate,
            "a",
        ),
        (
            "fn f<const N: u32>(a: &u32) { local a: u32 = 0 {} delocal a = 0 }\nfn main() {}",
            Code::Shadow,
            "a",
        ),
        (
            "fn f<const N: u32>() { with { let a: u32 = 0; let a: u32 = 0 } {} }\nfn main() {}",
            Code::Shadow,
            "a",
        ),
        ("fn main<const N: u32>() {}", Code::InvalidConst, "main"),
        (
            "fn f<const N: u32, const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "const N = 2\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "type N = u32\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "struct N { x: u32 }\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "enum N { A }\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "fn N() {}\nfn f<const N: u32>() {}\nfn main() {}",
            Code::Duplicate,
            "N",
        ),
        (
            "fn f<const N: u32>(N: &u32) {}\nfn main() {}",
            Code::Shadow,
            "N",
        ),
        (
            "fn f<const N: u32>() { local N: u32 = 0 {} delocal N = 0 }\nfn main() {}",
            Code::Shadow,
            "N",
        ),
        (
            "fn f<const N: u32>() { with { let N: u32 = 0 } {} }\nfn main() {}",
            Code::Shadow,
            "N",
        ),
        (
            "fn f<const N: u32>() { for N in 0..4 {} }\nfn main() {}",
            Code::Shadow,
            "N",
        ),
        (
            "fn plain() {}\nfn main() { cant plain::<4>() }",
            Code::InvalidConst,
            "::<4>",
        ),
        (
            "fn f<const N: u32>() {}\nfn main() { cant f::<4, 5>() }",
            Code::InvalidConst,
            "::<4, 5>",
        ),
        (
            "fn f<const N: u32>() {}\nfn main() { cant f() }",
            Code::InvalidConst,
            "cant f()",
        ),
        (
            "fn f<const N: u32>() {}\nfn main() { cant f::<unknown>() }",
            Code::InvalidConst,
            "unknown",
        ),
        (
            "x: u32\nfn f<const N: u32>() {}\nfn main() { cant f::<x>() }",
            Code::InvalidConst,
            "x",
        ),
        (
            "fn f<const N: u32>() {}\nfn main() { cant f::<4294967296>() }",
            Code::TypeMismatch,
            "4294967296",
        ),
        (
            "a: [u32; 4]\nfn f<const N: u32>(a: &[u32; N]) {}\nfn main() { cant f::<8>(&a) }",
            Code::ArraySize,
            "a",
        ),
        (
            "a: [u32; 4]\nb: [u32; 8]\nfn f<const N: u32>(a: &[u32; N], b: &[u32; N]) {}\nfn main() { cant f(&a, &b) }",
            Code::ArraySize,
            "b",
        ),
        (
            "struct W<const N: u32> { a: [u32; N] }\nx: u32\nfn f<const N: u32>(v: &mut u32) {\n  local w: W<N> {\n    v += 1\n    v -= 1\n  } delocal w\n}\nfn main() { cant f::<0>(&mut x) }",
            Code::ArraySize,
            "N",
        ),
        (
            "fn f<const N: u32>() { cant f::<N>() }\nfn main() { cant f::<4>() }",
            Code::InvalidConst,
            "f",
        ),
        (
            "fn f<const N: u32>() { cant g::<N>() }\nfn g<const N: u32>() { cant f::<N>() }\nfn main() { cant f::<4>() }",
            Code::InvalidConst,
            "f",
        ),
    ] {
        let source = format!("edition \"2027\"\n{source}");
        let errors = parse_checked(&source).unwrap_err();
        let error = errors
            .iter()
            .find(|e| e.code == code)
            .unwrap_or_else(|| panic!("{source}: {errors:?}"));
        assert_eq!(
            &source[error.span.start..error.span.end],
            spelling,
            "{source}: {errors:?}"
        );
    }
}

#[test]
fn const_generics_keep_edition_and_raw_memory_rules() {
    for source in [
        "edition \"2026\"\nfn f<const N: u32>() {}\nfn main() {}",
        "edition \"2026\"\nprocedure f\nprocedure main call f::<4>()",
    ] {
        assert!(parse_checked(source).is_err());
    }
    let source = "edition \"2027\"\nx: u32\nfn f<const N: u32>(a: &[u32; N]) {}\na";
    assert!(parse_checked(source).is_err());
    let source = "edition \"2027\"\nx: u32\na: [u32; 4]\nfn f<const N: u32>(a: &[u32; N]) { x ^= m[0] }\nfn main() { cant f(&a) }";
    assert!(
        parse_checked(source)
            .unwrap_err()
            .iter()
            .any(|e| e.code == Code::RawMemoryMix)
    );
}

#[test]
fn const_generics_expansion_is_bounded() {
    let mut source = String::from("edition \"2027\"\nfn f<const N: u32>() {}\nfn main() {\n");
    for n in 0..1025 {
        source.push_str(&format!("cant f::<{n}>()\n"));
    }
    source.push('}');
    assert!(
        parse_checked(&source)
            .unwrap_err()
            .iter()
            .any(|e| e.code == Code::TooDeep)
    );
}

#[test]
fn const_generics_names_avoid_lowered_record_fields() {
    let source = "edition \"2027\"\nstruct Box { const_4_0: u32 }\nf: Box\nfn f<const N: u32>() {}\nfn main() { cant f::<4>() }";
    let program = parse_checked(source).unwrap();
    assert!(
        program
            .procs
            .iter()
            .all(|p| program.vars.iter().all(|v| p.name.text != v.text))
    );
}

#[test]
fn const_generics_reject_const_param_as_place_and_isolate_branches() {
    for source in [
        "edition \"2027\"\nfn bad<const N: u32>() { N += 1 }\nfn main() { cant bad::<4>() }",
        "edition \"2027\"\nfn bad<const N: u32>(x: &mut u32) { N <=> x }\nfn main() {}",
        "edition \"2027\"\nfn bad<const N: u32>() { park N }\nfn main() {}",
        "edition \"2027\"\nfn take(x: &mut u32) {}\nfn bad<const N: u32>() { cant take(&mut N) }\nfn main() { cant bad::<4>() }",
        "edition \"2027\"\nfn bad<const N: u32>(x: &mut u32) { x += N[0] }\nfn main() {}",
        "edition \"2027\"\nfn bad<const N: u32>(x: &mut u32) ensures x == old(N) { x += 1 }\nfn main() {}",
        "edition \"2027\"\nfn bad<const N: u32>(x: &mut u32) { x += N.len }\nfn main() {}",
    ] {
        let errs = parse_checked(source).unwrap_err();
        assert!(
            errs.iter().any(|e| e.code == Code::InvalidConst),
            "expected InvalidConst for {source}, got {errs:?}"
        );
    }
    let branches = "edition \"2027\"\ngx: u32\ngc: u32\nfn f<const N: u32>(x: &mut u32, c: &u32) {\n  if c != 0 {\n    with { let t: u32 = N } { x += t }\n  } else {\n    with { let t: u32 = N + 1 } { x += t }\n  }\n}\nfn main() { cant f::<4>(&mut gx, &gc) }";
    parse_checked(branches).expect("sibling if/else with-let bindings should not shadow");
}

#[test]
fn const_generics_reject_record_enum_and_aliased_global_collisions() {
    for source in [
        "edition \"2027\"\nstruct Point { x: u32 }\nN: Point\nfn f<const N: u32>() {}\nfn main() {}",
        "edition \"2027\"\nenum Mode { A, B }\nN: Mode\nfn f<const N: u32>() {}\nfn main() {}",
        "edition \"2027\"\nstruct Point { x: u32 }\ntype Pts = [Point; 2]\nN: Pts\nfn f<const N: u32>() {}\nfn main() {}",
        "edition \"2027\"\nstruct Point { x: u32 }\nN: [Point; 2]\nfn f<const N: u32>() {}\nfn main() {}",
    ] {
        let errs = parse_checked(source).unwrap_err();
        assert!(
            errs.iter().any(|e| e.code == Code::Duplicate),
            "expected Duplicate for {source}, got {errs:?}"
        );
    }
}

#[test]
fn const_generics_bare_method_receivers_specialize_like_parenthesized() {
    for expr in [
        "N.ilog2()",
        "N.trailing_zeros()",
        "N.next_power_of_two().ilog2()",
    ] {
        for source in [
            format!(
                "i: u32\nj: u32\nfn f<const N: u32>(v: &u32, z: &mut u32) {{\n  for b in 0..{expr} {{ z ^= ((v >> (b as u32)) & 1) << (2 - (b as u32)) }}\n}}\nfn main() {{ cant f::<8>(&i, &mut j) }}"
            ),
            format!(
                "i: u32\nj: u32\nfn f<const N: u32>(v: &u32, z: &mut u32) {{\n  for b in 0..3 {{ z ^= ((v >> (b as u32)) & 1) << ({expr} - 1 - (b as u32)) }}\n}}\nfn main() {{ cant f::<8>(&i, &mut j) }}"
            ),
            format!(
                "i: u32\nj: u32\n#[budget(erased_bits <= 0)]\nfn perm<const N: u32>(v: &u32, z: &mut u32) {{\n  assert v < N\n  for b in 0..{expr} {{\n    z ^= ((v >> (b as u32)) & 1) << ({expr} - 1 - (b as u32))\n  }}\n}}\n#[budget(erased_bits <= 0)]\nfn main() {{ cant perm::<8>(&i, &mut j) }}"
            ),
            format!(
                "ga: [u32; 8]\ngb: [u32; 3]\nkey: u32\ngout: u32\nfn f<const N: u32>(a: &[u32; N], b: &[u32; {expr}], k: &u32, out: &mut u32) requires out < {expr} ensures out == old(out) + {expr} {{\n  match k {{ 0..{expr} => {{ out += {expr} }}, _ => {{}} }}\n}}\nfn main() {{ cant f(&ga, &gb, &key, &mut gout) }}"
            ),
        ] {
            parse_checked(&format!("edition \"2027\"\n{source}"))
                .unwrap_or_else(|e| panic!("{source}: {e:?}"));
        }
    }
    let multi = "edition \"2027\"\na4: [u32; 4]\na8: [u32; 8]\ngout: u32\nconst C: [u32; 4] = [2, 4, 8, 16]\nstruct Boxed { N: u32 }\nconst S: Boxed = Boxed { N: 16 }\nimpl Boxed { const fn N(self) -> u32 { self.N } }\nfn bits<const N: u32>(a: &[u32; N], out: &mut u32) {\n  out += N.ilog2() + N.next_power_of_two().min(N.trailing_zeros()) + C[N.ilog2()].ilog2() + S.N.ilog2() + S.N()\n}\nfn main() {\n  cant bits(&a4, &mut gout)\n  cant bits(&a8, &mut gout)\n}";
    parse_checked(multi).unwrap();
    let tup = "edition \"2027\"\ngp: (u32, u32)\ngout: u32\nfn g<const N: u32>(p: &(u32, u32), out: &mut u32) {\n  for b in 0..N.next_power_of_two().ilog2() { out += p.0 + N.ilog2() }\n}\nfn main() { cant g::<6>(&gp, &mut gout) }";
    parse_checked(tup).unwrap();
}

#[test]
fn const_generics_bare_method_receivers_preserve_checks_and_reject_invalid() {
    for (source, code, fragment) in [
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.ilog2() }\nfn main() { cant f::<0>(&mut gx) }",
            Code::InvalidConst,
            "`.ilog2()` of zero is undefined",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.abs() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "requires a signed",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.nope() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "unknown built-in const method `.nope`",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.ilog2(1) }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "expects 0 argument(s), found 1",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.ilog2::<1>() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "takes no const arguments",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.a.ilog2() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "field selection requires a constant record or tuple",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N.0.ilog2() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "field selection requires a constant record or tuple",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += N[0].ilog2() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "cannot be used as a place",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { x += x.ilog2() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::InvalidConst,
            "not constant",
        ),
        (
            "gx: u32\nfn f<const N: u32>(x: &mut u32) { cant N.foo() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::UnknownStruct,
            "method receiver must be a known struct or enum place",
        ),
        (
            "gx: u8\nfn f<const N: u32>(x: &mut u8) { x += N.ilog2() }\nfn main() { cant f::<8>(&mut gx) }",
            Code::TypeMismatch,
            "u8",
        ),
        (
            "struct S { x: u32 }\ngs: S\nimpl S { fn N(&mut self) { self.x += 1 } }\nfn f<const N: u32>(s: &mut S) { cant s.N() }\nfn main() { cant f::<8>(&mut gs) }",
            Code::InvalidConst,
            "",
        ),
    ] {
        let full = format!("edition \"2027\"\n{source}");
        if fragment.is_empty() {
            parse_checked(&full).unwrap_or_else(|e| panic!("{full}: {e:?}"));
            continue;
        }
        let errs = parse_checked(&full).expect_err(&full);
        assert!(
            errs.iter()
                .any(|e| e.code == code && e.message.contains(fragment)),
            "{full}: {errs:?}"
        );
    }
}
