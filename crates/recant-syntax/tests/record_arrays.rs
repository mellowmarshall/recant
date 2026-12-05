#![doc = "Record array source examples through the language toolchain."]

use recant_syntax::contracts;

use recant_ast::diag::Code;

use recant_syntax::host_layout;

use recant_syntax::parse_checked;

const SOURCE: &str = include_str!("../../../spec/lang/ed2027/record_arrays.rc");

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
