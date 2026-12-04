#![doc = "Composite swaps, array lengths, and associated constants."]
use recant_syntax::parse_checked;

#[test]
fn swaps_len_showcase() {
    parse_checked(include_str!(
        "../../../spec/lang/ed2027/swaps_len_assoc_consts.rc"
    ))
    .unwrap();
}

#[test]
fn swaps_len_composites_and_arrays() {
    for stmt in [
        "p <=> q",
        "p <=> pts[0]",
        "pts[0] <=> p",
        "pts[0] <=> pts[1]",
        "pts[0].x <=> pts[1].x",
        "a[0] <=> a[0]",
        "a[0] <=> b[1]",
        "a[0] <=> x",
        "x <=> a[0]",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct P {{ x: u32, y: u64 }}\np: P\nq: P\npts: [P; 2]\na: [u32; 2]\nb: [u32; 2]\nx: u32\nfn main() {{ {stmt} }}"
        );
        parse_checked(&src).unwrap_or_else(|e| panic!("{stmt}: {e:?}"));
    }
    parse_checked("edition \"2027\"\nstruct Inner { buf: [u32; 3] }\nstruct Outer { child: Inner, v: u64 }\na: Outer\nb: Outer\nfn main() { a <=> b }").unwrap();
}

#[test]
fn swaps_len_rejections() {
    for stmt in [
        "p <=> p",
        "p <=> pts[p.x]",
        "x <=> a[x]",
        "x <=> pts[0]",
        "p <=> x",
        "x += len(p)",
        "x += len(x)",
        "x += len(unknown)",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\np: P\npts: [P; 2]\na: [u32; 2]\nx: u32\nfn main() {{ {stmt} }}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(
            errors
                .iter()
                .all(|d| d.span.start <= d.span.end && d.span.end <= src.len()),
            "{errors:?}"
        );
    }
    for body in [
        "fn bad(a: &[u32; 2]) { a[0] <=> a[1] }",
        "fn bad(a: &mut [u32; 2], secret i: u32) { a[i] <=> a[0] }",
        "fn bad(secret a: &mut [u32; 2], b: &mut [u32; 2]) { a[0] <=> b[0] }",
        "fn bad(a: &P, b: &mut P) { a <=> b }",
    ] {
        let src = format!("edition \"2027\"\nstruct P {{ x: u32 }}\n{body}\nfn main() {{}}");
        assert!(parse_checked(&src).is_err(), "{src}");
    }
}

#[test]
fn associated_constants_and_aliases() {
    for expr in ["P::DIMS", "Alias::DIMS"] {
        let src = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\ntype Alias = P\nx: u32\nimpl P {{ const DIMS = 2 }}\nfn main() {{ x += {expr} }}"
        );
        parse_checked(&src).unwrap_or_else(|e| panic!("{expr}: {e:?}"));
    }
    for blocks in [
        "impl P { const BAD = missing }",
        "impl P { const X = 1 const X = 2 }",
        "impl P { const X = 1 fn X() {} }",
        "impl Missing { const X = 2 }",
        "impl P { const X = Self::X }",
    ] {
        let src = format!("edition \"2027\"\nstruct P {{ x: u32 }}\n{blocks}\nfn main() {{}}");
        assert!(parse_checked(&src).is_err(), "{src}");
    }
    parse_checked("edition \"2026\"\nSelf\nprocedure main\nSelf += 1\n").unwrap();
}

#[test]
fn associated_generic_coherence_and_unused_invalid() {
    let prefix = "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\ntype Ring4 = Ring<4>\nr: Ring4\nx: u32\n";
    for expr in ["Ring::<4>::SCALE", "Ring4::SCALE"] {
        let src = format!(
            "{prefix}impl Ring<4> {{ const SCALE = 1 }}\nimpl Ring<8> {{ const SCALE = 2 }}\nfn main() {{ x += {expr} }}"
        );
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    }
    for blocks in [
        "impl Ring<4> { const SCALE = 1 } impl Ring<2 * 2> { const SCALE = 2 }",
        "impl<const N: u32> Ring<N> { const SCALE = N } impl Ring<4> { const SCALE = 2 }",
        "impl<const N: u32> Ring<N> { const BAD = missing }",
        "impl Ring<8> { const BAD = missing }",
        "impl Ring<8> { const BAD = 1 / 0 }",
        "impl Ring<8> { const ZERO = 0 const BAD = 1 / Self::ZERO }",
        "impl<const N: u32> Ring<N> { const A = Self::B const B = Self::A }",
    ] {
        let src = format!("{prefix}{blocks}\nfn main() {{}}");
        assert!(parse_checked(&src).is_err(), "{src}");
    }
    let src = format!(
        "{prefix}impl<const N: u32> Ring<N> {{ const DOUBLE = N * 2 }}\nfn main() {{ x += Ring::<4>::DOUBLE }}"
    );
    parse_checked(&src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

#[test]
fn swaps_len_fields_and_generic_parameters() {
    let src = "edition \"2027\"\nstruct P { x: u32 }\nstruct Mesh { pts: [P; 3] }\nmesh: Mesh\na: [P; 3]\nfn swap<const N: u32>(v: &mut [P; N]) { v[0] <=> v[len(v) - 1] }\nfn main() { mesh.pts[0] <=> mesh.pts[2]; cant swap(&mut a) }";
    parse_checked(src).unwrap();
}

#[test]
fn swaps_len_global_constant_positions() {
    parse_checked("edition \"2027\"\na: [u32; 3]\nb: [u32; len(a)]\nx: u32\nfn main() { for i in 0..len(b) { x += 1 } }").unwrap();
}

#[test]
fn associated_constants_in_global_const_words() {
    parse_checked("edition \"2027\"\nconst COUNT = P::DIMS\nstruct P { x: u32 }\na: [u32; COUNT]\nimpl P { const DIMS = 2 }\nfn main() {}").unwrap();
    parse_checked("edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\nconst COUNT = Ring::<4>::CAPACITY\na: [u32; COUNT]\nimpl<const N: u32> Ring<N> { const CAPACITY = N }\nfn main() {}").unwrap();
}

#[test]
fn associated_alias_const_word_and_dependency_order() {
    parse_checked("edition \"2027\"\nconst BASE = 3\nstruct P { x: u32 }\ntype Alias = P\nconst COUNT = Alias::DIMS\na: [u32; Alias::DIMS]\nimpl P { const DIMS = Self::HALF * 2 const HALF = BASE }\nfn main() {}").unwrap();
}

#[test]
fn associated_enum_collisions_are_checked_without_instantiation() {
    for source in [
        "edition \"2027\"\nenum E { V }\nimpl E { const V = 2 }\nfn main() {}",
        "edition \"2027\"\nenum E<const N: u32> { V }\nimpl<const N: u32> E<N> { const V = N }\nfn main() {}",
    ] {
        assert!(parse_checked(source).is_err(), "{source}");
    }
}

#[test]
fn associated_constants_across_impl_blocks() {
    parse_checked("edition \"2027\"\nstruct P { x: u32 }\nstruct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4>\nx: u32\nimpl P { const DIMS = 2 }\nimpl<const N: u32> Ring<N> { const CAPACITY = N }\nimpl<const M: u32> Ring<M> { const DOUBLE = Self::CAPACITY * P::DIMS }\nfn main() { x += Ring::<4>::DOUBLE }").unwrap();
}

#[test]
fn array_length_as_generic_type_argument() {
    parse_checked("edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\na: [u32; 4]\nr: Ring<len(a)>\nfn main() { r.buf[0] <=> r.buf[3] }").unwrap();
}

#[test]
fn aliased_and_nested_associated_constants_in_const_words() {
    for src in [
        "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\ntype Ring4 = Ring<4>\na: [u32; Ring4::DOUBLE]\nr: Ring<Ring4::CAP>\nimpl<const N: u32> Ring<N> { const CAP = N\n const DOUBLE = Self::CAP * 2 }\nfn main() { a[0] <=> a[len(a) - 1] }",
        "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<Ring::<4>::CAP>\nimpl<const N: u32> Ring<N> { const CAP = N }\nfn main() { r.buf[0] <=> r.buf[3] }",
        "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\nstruct Point { x: u32 }\ntype P2 = Point\na: [u32; P2::DIMS]\nimpl Point { const DIMS = 2 }\nfn main() { a[0] += P2::DIMS }",
    ] {
        parse_checked(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    }
}
