#![doc = "Edition 2027 syntax spans and structural tuple source programs."]

use recant_ast::diag::Code;
use recant_syntax::edition::{EDITIONS, MODERN_EDITION, is_supported};
use recant_syntax::{contracts, host_layout, parse_checked};

const HEADER: &str = "edition \"2027\"; // résumé\r\n";

fn program(head: &str, body: &str) -> String {
    format!("edition \"2027\"\n{head}\nfn main() {{ {body} }}")
}

#[test]
fn modern_control_flow_and_typed_parameter_forms_share_legacy_lowering() {
    let modern = r#"edition "2027";
const N = 2
struct Packet { count: u32, values: [u32; N], }
packet: Packet
array u8 data[N]
secret private: u32
out: u32
fn take(src: &[u32; N], dest: &mut [u32; N], q: &Packet, w: &mut Packet,
        secret k: &u32, k2: &secret u32, u32 n, &u32 bias, &mut u32 score) {
  score ^= src[0]
  dest[0] += n
  w.count += q.count +
      bias
  if n == 3 { score ^= 'a' } else if n == 4 {} else { score -= 1 }
  from n == 0 invariant n <= 2 { skip } loop { n += 1 } until n == 2
}
fn main() {
  with { let n: u32 = 1 } do { out += n }
  local v: u32 = 7 { out ^= v; } delocal v = 7
  for i in 0..=N { out += 1 }
  data ^= b"ab"
}
"#;
    let legacy = r#"edition "2026"
const N = 2
struct Packet { u32 count, array u32 values[N] }
struct Packet packet
array u8 data[N]
secret u32 private
u32 out
procedure take(&array u32 src[N], &mut array u32 dest[N], &struct Packet q, &mut struct Packet w,
               secret &u32 k, &secret u32 k2, u32 n, &u32 bias, &mut u32 score)
  score ^= src[0];
  dest[0] += n;
  w.count += q.count + bias;
  if n == 3 then score ^= 'a' else
    if n == 4 then skip else score -= 1 fi
  fi;
  from n == 0 invariant n <= 2 do skip loop n += 1 until n == 2
procedure main
  with let u32 n = 1 do out += n end;
  local u32 v = 7 do out ^= v delocal v = 7;
  for i = 0 to N do out += 1 rof;
  data ^= b"ab"
"#;
    assert!(is_supported(MODERN_EDITION));
    assert_eq!(EDITIONS[1].name, MODERN_EDITION);
    assert_eq!(contracts::parse(modern).unwrap().edition, MODERN_EDITION);
    assert_eq!(
        parse_checked(modern).unwrap().unspanned(),
        parse_checked(legacy).unwrap().unspanned()
    );
}

#[test]
fn diagnostics_cover_the_original_token_bytes() {
    for (body, code, before, token) in [
        ("x: u32\nfn main() { x += }", Code::Syntax, "x += ", "}"),
        (
            "fn main() { local b: bool = 3 {} delocal b = 0 }",
            Code::TypeMismatch,
            "bool = ",
            "3",
        ),
        (
            "fn change(p: &u32) { p += 1 }\nfn main() {}",
            Code::BorrowMutation,
            "{ ",
            "p",
        ),
        (
            "x: u32\nfn mix(p: &u32, q: &mut u32) { q += p }\nfn main() { cant mix(&x, &mut x) }",
            Code::BorrowConflict,
            "&mut ",
            "x",
        ),
        (
            "secret hidden: u32\nfn main() { if hidden == 3 {} }",
            Code::SecretControl,
            "if ",
            "hidden",
        ),
        (
            "fn main() { for i in 0..0 {} }",
            Code::ForBounds,
            " in ",
            "0..0",
        ),
    ] {
        let src = format!("{HEADER}{body}");
        let start = src.rfind(before).unwrap() + before.len();
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == code)
            .unwrap_or_else(|| panic!("{errors:#?}"));
        assert_eq!(d.span.start, start, "{src}: {d:?}");
        assert_eq!(&src[d.span.start..d.span.end], token, "{src}: {d:?}");
    }
}

#[test]
fn only_line_breaks_and_semicolons_separate_statements() {
    let good = format!("{HEADER}x: u32; fn main() {{ x +=\n (2 +\n 3); x -= 5\r\n skip; }}");
    parse_checked(&good).unwrap();
    let bad = format!("{HEADER}x: u32\nfn main() {{ x += 1 x -= 1 }}");
    let err = parse_checked(&bad).unwrap_err();
    let offending = bad.find("x -=").unwrap();
    assert_eq!(err[0].span.start, offending);
}

#[test]
fn duplicate_secret_qualifiers_are_rejected_everywhere() {
    for body in [
        "secret x: secret u32\nfn main() {}",
        "struct S { secret x: secret u32 }\nfn main() {}",
        "fn f(secret k: secret u32) {}\nfn main() {}",
        "fn f(secret k: &secret u32) {}\nfn main() {}",
    ] {
        let src = format!("{HEADER}{body}");
        let errs = parse_checked(&src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::Syntax),
            "{body}: {errs:#?}"
        );
    }
}

#[test]
fn tuples_source_operations() {
    let head = "type Pair = (u32, u32)\np: Pair\nq: (u32, u32,)\nnested: ((u32, u32), u64)\nstruct Node { pos: Pair }\nnode: Node\npairs: [Pair; 4]\nother: [(u32, u32); 4]\ni: u32\nj: u32\nout: u32";
    for body in [
        "p.0 += 1; out += p.1; p.0 += p.1; nested.0.1 += 2; node.pos.1 += 4",
        "pairs[i].0 += 2; pairs[i].0 <=> pairs[j].1",
        "p.0 <=> p.1; p <=> q; pairs[i] <=> pairs[j]; pairs <=> other; pairs[0] <=> p",
        "p += q; p -= q; p ^= q",
        "local t: (u32, u32) { t.0 += 1; t.0 -= 1 } delocal t",
        "with { let t: (u32, u32); t.0 += 1 } { out += t.0 }",
    ] {
        parse_checked(&program(head, body)).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
}

#[test]
fn tuples_parameters_and_const_arrays() {
    for head in [
        "p: (u32, u64)\nfn bump(value: &mut (u32, u64)) { value.0 += 1 }",
        "p: ([u32; 2], u32)\nfn bump<const N: u32>(value: &mut ([u32; N], u32)) { value.0[0] += 1 }",
    ] {
        let call = if head.contains("const N") {
            "cant bump::<2>(&mut p)"
        } else {
            "cant bump(&mut p)"
        };
        parse_checked(&program(head, call)).unwrap_or_else(|e| panic!("{head}: {e:?}"));
    }
}

#[test]
fn tuples_reject_invalid_access_and_types() {
    for (head, body, code) in [
        ("p: (u32, u32)", "p.2 += 1", Code::UnknownField),
        ("p: (u32, u32)", "p.x += 1", Code::UnknownField),
        ("p: (u32, u32)", "p.01 += 1", Code::UnknownField),
        ("p: (u32, u32)", "p.0x1 += 1", Code::UnknownField),
        ("p: (u32, u32)", "p.1_0 += 1", Code::UnknownField),
        (
            "p: (u32, u32)\nq: (u32, u32, u32)",
            "p <=> q",
            Code::TypeMismatch,
        ),
        (
            "p: (u32, u64)\nq: (u64, u32)",
            "p <=> q",
            Code::TypeMismatch,
        ),
        ("p: (u32, u32)", "p += p", Code::SelfUpdate),
        ("p: (u32, u32)", "p <=> p", Code::SelfUpdate),
        ("p: (u32, u32)", "p.0 <=> p.0", Code::SelfUpdate),
        (
            "nested: ((u32, u32), u64)",
            "nested.0 += nested.0",
            Code::SelfUpdate,
        ),
        ("p: (u32, u32)", "p.0 += p.0", Code::SelfUpdate),
        (
            "p: (bool, u32)\nq: (bool, u32)",
            "p += q",
            Code::TypeMismatch,
        ),
        (
            "enum Phase { Off, On }\np: (Phase, u32)\nq: (Phase, u32)",
            "p ^= q",
            Code::StructKind,
        ),
        (
            "p: secret (u32, u32)\nout: u32",
            "out += p.1",
            Code::SecretFlow,
        ),
        (
            "p: (u32, u32)\nfn bump(value: &(u32, u32)) { value.0 += 1 }",
            "cant bump(&p)",
            Code::BorrowMutation,
        ),
    ] {
        let errors = parse_checked(&program(head, body)).expect_err(body);
        assert!(errors.iter().any(|d| d.code == code), "{body}: {errors:?}");
    }
    for source in [
        "edition \"2027\"\np: ()\nfn main() {}",
        "edition \"2027\"\np: (u32)\nfn main() {}",
        "edition \"2027\"\np: (u32,)\nfn main() {}",
        "word p\nprocedure main p.0 += 1",
        "edition \"2026\"\np: (u32, u32)\nprocedure main skip",
        "edition \"2027\"\nx: u32\nfn main() { x.0 += 1 }",
        "edition \"2027\"\nstruct Point { x: u32 }\np: Point\nfn main() { p.0 += 1 }",
    ] {
        assert!(parse_checked(source).is_err(), "{source}");
    }
}

#[test]
fn tuples_host_layout() {
    let source = program(
        "p: ((u32, u64), i64)\npairs: [(u32, u64); 2]\nstruct Node { pos: (u32, u32) }\nn: Node",
        "p.0.0 += 1",
    );
    let layout = host_layout::read(&source).unwrap();
    assert!(layout.records.iter().any(|r| r.name.starts_with("Tuple")));
    assert!(
        layout
            .scalar_leaves
            .iter()
            .any(|(_, path)| path == "p.f0.f0")
    );
    assert!(layout.wide_scalars.iter().any(|f| f.path == "p.f0.f1"));
    assert!(
        layout
            .array_leaves
            .iter()
            .any(|(_, path, _)| path == "pairs[].f1")
    );
}

#[test]
fn tuples_canonical_array_lengths_and_nested_arrays() {
    parse_checked(&program(
        "const N = 2\na: ([u32; N], u32)\nb: ([u32; 2], u32)",
        "a <=> b",
    ))
    .unwrap();
    parse_checked(&program(
        "a: ([u32; 2], u32)\nb: ([u32; 1 + 1], u32)",
        "a <=> b",
    ))
    .unwrap();
    parse_checked(&program("p: ([(u32, u64); 2], u32)", "p.0[1].0 += 2")).unwrap();
    parse_checked(&program(
        "p: [((u32, u64), i64); 2]",
        "p[1].0.0 += 2; p[0].0.1 += 4294967297; p[1].1 -= 3",
    ))
    .unwrap();
}

#[test]
fn tuples_limits_and_leaf_secrecy() {
    let many = std::iter::repeat_n("u32", 1025)
        .collect::<Vec<_>>()
        .join(",");
    let mut nested = "(u32,u32)".to_owned();
    for _ in 0..33 {
        nested = format!("({nested},u32)");
    }
    for ty in [format!("({many})"), nested] {
        let errors = parse_checked(&program(&format!("p: {ty}"), "")).unwrap_err();
        assert!(errors.iter().any(|d| d.code == Code::TooDeep), "{errors:?}");
    }
    let mut aliases = "type T0 = (u32, u32)\n".to_owned();
    for i in 1..20 {
        aliases += &format!("type T{i} = ([T{}; 1], [T{}; 1])\n", i - 1, i - 1);
    }
    let errors = parse_checked(&program(&aliases, "")).unwrap_err();
    assert!(errors.iter().any(|d| d.code == Code::TooDeep), "{errors:?}");
    for (head, body, code) in [
        (
            "p: (secret u32, u32)\nout: u32",
            "out += p.0",
            Code::SecretFlow,
        ),
        (
            "p: secret (u32, u32)\na: [u32; 4]\nout: u32",
            "out += a[p.0]",
            Code::SecretAddress,
        ),
        (
            "p: secret (u32, u32)",
            "if p.0 == 0 { p.1 += 1 }",
            Code::SecretControl,
        ),
    ] {
        let errors = parse_checked(&program(head, body)).unwrap_err();
        assert!(errors.iter().any(|d| d.code == code), "{errors:?}");
    }
    parse_checked(&program("p: (secret u32, u32)\nout: u32", "out += p.1")).unwrap();
}

#[test]
fn constant_tuple_aliases_export_the_expanded_shape() {
    use recant_syntax::const_typed::{ConstShape, ConstType};
    let source = "edition \"2027\"\nstruct Point { x: u8, y: u8 }\nenum Mode { A, B }\ntype Byte = u8\ntype Pair = (Point, bool)\ntype Row = [Byte; 2]\ntype Kind = Mode\nconst P: (Pair, Byte) = ((Point { x: 1, y: 2 }, true), 5)\nconst Q: ((Point, bool), u8) = P\nconst R: (Row, Kind) = ([1, 2], Mode::B)\nconst S: ([u8; 2], Mode) = R\nx: u8\nfn main() { x += P.1 + Q.1 }\n";
    let typed = recant_syntax::parse::with_concrete(source, |_, _| {
        recant_syntax::const_values::typed(None, source, &|path| std::fs::read_to_string(path))
    })
    .unwrap()
    .unwrap();
    let shape = |name: &str| &typed.iter().find(|c| c.name == name).unwrap().shape;
    let data = |name: &str| &typed.iter().find(|c| c.name == name).unwrap().data;
    let byte = || ConstShape::Scalar(ConstType::U8);
    let point = ConstShape::Struct(
        "Point".into(),
        vec![("x".into(), byte()), ("y".into(), byte())],
    );
    let pair = ConstShape::Tuple(vec![point, ConstShape::Scalar(ConstType::Bool)]);
    assert_eq!(shape("P"), &ConstShape::Tuple(vec![pair, byte()]));
    assert_eq!(shape("P"), shape("Q"));
    assert_eq!(data("P"), data("Q"));
    let row = ConstShape::Array(Box::new(byte()), 2);
    assert_eq!(
        shape("R"),
        &ConstShape::Tuple(vec![row, ConstShape::Enum("Mode".into())])
    );
    assert_eq!(shape("R"), shape("S"));
    assert_eq!(data("R"), data("S"));
}
