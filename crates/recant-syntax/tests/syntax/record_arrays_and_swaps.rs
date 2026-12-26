#![doc = "Record arrays, composite swaps, array lengths, and associated constants."]

use recant_ast::diag::Code;
use recant_syntax::{contracts, host_layout, parse_checked};

const SOURCE: &str = include_str!("../../../../spec/lang/ed2027/record_arrays.rc");

#[test]
fn record_array_fields_keep_secrecy_and_canonical_lengths() {
    let source = SOURCE
        .replace("x: u32, y:", "x: secret u32, y:")
        .replace("out: u32", "secret out: u32")
        .replace("dst: &mut u32", "dst: &mut secret u32")
        .replace("points: &[Point; N]", "points: &[Point; 2]");
    parse_checked(&source).unwrap();
    let errors = parse_checked(&source.replace("secret out: u32", "out: u32")).unwrap_err();
    assert!(errors.iter().any(|d| d.code == Code::SecretFlow));
    assert!(
        errors
            .iter()
            .filter(|d| d.code == Code::SecretFlow)
            .all(|d| !d.message.contains("pts__x")),
        "{errors:?}"
    );
}

#[test]
fn record_arrays_preserve_source_shapes_and_soa_offsets() {
    parse_checked(SOURCE).unwrap();
    let layout = host_layout::read(SOURCE).unwrap();
    assert!(
        matches!(&layout.globals[0].kind, host_layout::Kind::RecordArray(2, name) if name == "Point")
    );
    let slices: Vec<_> = layout
        .arrays
        .iter()
        .map(|(key, base, len)| (key.as_str(), *base, *len))
        .collect();
    assert_eq!(
        slices,
        [
            ("pts__x", 0, 2),
            ("pts__y", 2, 2),
            ("pts__wide", 4, 4),
            ("segs__a__x", 8, 2),
            ("segs__a__y", 10, 2),
            ("segs__a__wide", 12, 4),
            ("segs__b__x", 16, 2),
            ("segs__b__y", 18, 2),
            ("segs__b__wide", 20, 4),
            ("scene__pts__x", 24, 2),
            ("scene__pts__y", 26, 2),
            ("scene__pts__wide", 28, 4),
            ("modes__tag", 32, 2),
            ("modes__p0", 34, 2),
        ]
    );
    for path in ["pts[].wide", "segs[].a.y", "scene.pts[].x", "modes[].tag"] {
        assert!(
            layout.array_leaves.iter().any(|(_, p, _)| p == path),
            "{path}"
        );
    }
}

#[test]
fn record_array_operations_enforce_source_laws() {
    for (before, after, code) in [
        ("pt <=> pts[index]", "pt ^= pts[index]", Code::StructKind),
        ("pt <=> pts[index]", "pt <=> pts[pt.y]", Code::SelfUpdate),
        ("pt <=> pts[index]", "md <=> pts[index]", Code::TypeMismatch),
        ("index: u32", "secret index: u32", Code::SecretAddress),
        ("pts: Points", "secret pts: Points", Code::SecretFlow),
        (
            "points: &mut [Point; N]",
            "points: &[Point; N]",
            Code::BorrowMutation,
        ),
        (
            "struct Point { x: u32, y: u32, wide: u64 }",
            "struct Point { x: u32, y: [u32; 2], wide: u64 }",
            Code::ArrayKind,
        ),
        ("const N = 2", "const N = 0", Code::ArraySize),
        ("const N = 2", "const N = 4294967295", Code::ArraySize),
        ("out += amount", "md.tag ^= 1", Code::WithUncompute),
    ] {
        assert!(SOURCE.contains(before), "{before}");
        let source = SOURCE.replace(before, after);
        let errors = parse_checked(&source).expect_err(after);
        assert!(errors.iter().any(|d| d.code == code), "{after}: {errors:?}");
    }
}

#[test]
fn record_array_contracts_keep_wide_and_old_field_terms() {
    let source = SOURCE.replace("fn adjust(points: &mut [Point; N]) {", "fn adjust(points: &mut [Point; N])\n requires points[0].wide == 0\n ensures points[0].x == old(points[0].x) + 3 {");
    let checked = contracts::parse(&source).unwrap();
    assert!(!checked.contracts.is_empty());
}

#[test]
fn record_arrays_protect_all_leaf_resources_during_calls_and_reads() {
    for (head, body, code) in [
        (
            "fn alias(a: &mut [Point; N], b: &[Point; N]) {}",
            "cant alias(&mut pts, &pts)",
            Code::BorrowConflict,
        ),
        (
            "fn raw(a: &[Point; N], x: &mut u32) { x ^= m[0] }",
            "cant raw(&pts, &mut out)",
            Code::RawMemoryMix,
        ),
        ("", "index ^= pts[index].x", Code::SelfUpdate),
        ("", "if out == 0 { pt <=> pts[0] }", Code::IfConditionWrite),
    ] {
        let body = if code == Code::IfConditionWrite {
            "if pt.x == 0 { pt <=> pts[0] }"
        } else {
            body
        };
        let source = SOURCE.replace("fn main() {", &format!("{head}\nfn main() {{\n{body}"));
        let errors = parse_checked(&source).expect_err(body);
        assert!(errors.iter().any(|d| d.code == code), "{body}: {errors:?}");
    }
}

#[test]
fn record_array_reads_stage_per_let_local_and_fi_but_refuse_loop_guards() {
    let ok = concat!(
        "edition \"2027\"\n",
        "struct Point { x: u32, w: u64 }\n",
        "pts: [Point; 2]\n",
        "idx: u32\n",
        "out: u32\n",
        "wout: u64\n",
        "fn main() {\n",
        "  pts[0].x += 111\n",
        "  pts[1].x += 222\n",
        "  pts[1].w += 4294967297\n",
        "  with { let i: u32 = idx + 1; let k: u32 = pts[i].x; let kw: u64 = pts[i].w } { out += k; wout += kw }\n",
        "  with { pts[0].x += 42; let k: u32 = pts[0].x } { out += k }\n",
        "  local k: u32 = pts[0].x { out += k; pts[0].x += 5 } delocal k = pts[0].x - 5\n",
        "  local kw: u64 = pts[0].w { wout += kw; pts[0].w += 5 } delocal kw = pts[0].w - 5\n",
        "}\n",
    );
    parse_checked(ok).unwrap();

    let base = "edition \"2027\"\nstruct Point { x: u32 }\npts: [Point; 2]\nflag: u32\ni: u32\nfn main() {\n";
    parse_checked(&format!(
        "{base} if flag == 1 {{ pts[0].x += 5 }} else {{ pts[0].x += 2 }} fi pts[0].x == 5 }}"
    ))
    .unwrap();
    for (stmt, code) in [
        (
            "  from pts[i].x == 0 { i += 1 } loop { skip } until i == 2",
            Code::ArrayKind,
        ),
        (
            "  from i == 0 { i += 1 } loop { skip } until pts[i].x == 222",
            Code::ArrayKind,
        ),
        (
            "  with { let k: u32 = pts[0].x } { pts[0].x += 1 }",
            Code::WithUncompute,
        ),
        (
            "  local k: u32 = pts[0].x { skip } delocal k = pts[k].x",
            Code::WithUncompute,
        ),
    ] {
        let src = format!("{base}{stmt}\n}}\n");
        let errors = parse_checked(&src).expect_err(stmt);
        assert!(errors.iter().any(|d| d.code == code), "{stmt}: {errors:?}");
    }

    let sec = concat!(
        "edition \"2027\"\n",
        "struct Keyed { pub_id: u32, secret key: u32 }\n",
        "ks: [Keyed; 2]\n",
        "out: u32\n",
        "fn main() { out += ks[0].key }\n",
    );
    let errors = parse_checked(sec).unwrap_err();
    let d = errors.iter().find(|d| d.code == Code::SecretFlow).unwrap();
    assert!(
        d.message.contains("ks.key") && !d.message.contains("ks__key"),
        "{d:?}"
    );
}

#[test]
fn swaps_len_showcase() {
    parse_checked(include_str!(
        "../../../../spec/lang/ed2027/swaps_len_assoc_consts.rc"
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
