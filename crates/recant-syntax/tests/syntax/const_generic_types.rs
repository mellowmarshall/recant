#![doc = "Const generic type language programs."]
use recant_syntax::parse_checked;

#[test]
fn generic_types_reject_invalid_programs() {
    for (header, body) in [
        (
            "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4, 8>",
            "fn main() {}",
        ),
        (
            "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring",
            "fn main() {}",
        ),
        ("struct Point { x: u32 }\np: Point<4>", "fn main() {}"),
        (
            "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<0>",
            "fn main() {}",
        ),
        (
            "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4 / 0>",
            "fn main() {}",
        ),
        (
            "struct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<UNKNOWN>",
            "fn main() {}",
        ),
        (
            "struct Ring<const N: u32, const N: u32> { x: u32 }",
            "fn main() {}",
        ),
        (
            "const N = 2\nstruct Ring<const N: u32> { x: u32 }",
            "fn main() {}",
        ),
        (
            "struct Bad<const N: u32> { next: Bad<N + 1> }\nb: Bad<1>",
            "fn main() {}",
        ),
        (
            "struct Bad<const N: u32> { next: Bad<N> }\nb: Bad<1>",
            "fn main() {}",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }\nr: Ring<4>",
            "impl<const N: u32> Ring<N> { fn go(&self) { self.x += N } }\nfn main() { cant r.go() }",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }\nr: Ring<4>",
            "impl<const N: u32> Ring<N> { fn go(&mut self) {} }\nimpl Ring<4> { fn go(&mut self) {} }\nfn main() {}",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }\nr: Ring<4>",
            "impl<const N: u32> Ring<N> { fn go<const N: u32>(&self) {} }\nfn main() {}",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }\nr: Ring<4>",
            "fn mix<const N: u32>(a: &mut Ring<N>, b: &Ring<N>) { a.x += b.x }\nfn main() { cant mix(&mut r, &r) }",
        ),
        (
            "struct Ring<const N: u32> { x: u32 }\nr: secret Ring<4>\nout: u32",
            "fn expose<const N: u32>(a: &Ring<N>, b: &mut u32) { b += a.x }\nfn main() { cant expose(&r, &mut out) }",
        ),
    ] {
        let source = format!("edition \"2027\"\n{header}\n{body}\n");
        let errors = parse_checked(&source).expect_err(&source);
        assert!(!errors.is_empty());
        for d in errors {
            assert!(
                d.span.start <= d.span.end && d.span.end <= source.len(),
                "{source}: {d:?}"
            );
        }
    }
}

#[test]
fn generic_types_constants_concrete_impl_and_payload() {
    let source = "edition \"2027\"\nconst W = 2\nstruct Point { x: u32 }\nstruct Grid<const X: u32, const Y: u32> { cells: [Point; X * Y] }\nstruct Pair<const N: u32> { x: u32 }\nenum Packet<const N: u32> { Empty, Data(Pair<N>) }\ntype Packet2 = Packet<2>\ng: Grid<W, 4>\np: Pair<2>\npacket: Packet2\nimpl Pair<2> { fn bump(&mut self) { self.x += 2 } }\nfn main() { cant p.bump(); recant p.bump() }\n";
    parse_checked(source).unwrap_or_else(|e| panic!("{e:#?}"));
}

#[test]
fn generic_types_record_payload_keeps_borrow_and_secrecy_checks() {
    let source = "edition \"2027\"\nstruct Pair<const N: u32> { x: u32 }\nenum Packet<const N: u32> { Empty, Data(Pair<N>) }\np: Packet<2>\nimpl<const N: u32> Packet<N> { fn bad(&self) { match self { Packet::Empty => {}, Packet::Data(value) => { value.x += N } } } }\nfn main() { cant p.bad() }\n";
    let errors = parse_checked(source).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("shared") || d.message.contains("read-only")),
        "{errors:?}"
    );
    let source = "edition \"2027\"\nstruct Pair<const N: u32> { x: secret u32 }\nenum Packet<const N: u32> { Empty, Data(Pair<N>) }\np: Packet<2>\nx: u32\nimpl<const N: u32> Packet<N> { fn bad(&self, out: &mut u32) { match self { Packet::Empty => {}, Packet::Data(value) => { out += value.x } } } }\nfn main() { cant p.bad(&mut x) }\n";
    let errors = parse_checked(source).unwrap_err();
    assert!(
        errors.iter().any(|d| d.message.contains("secret")),
        "{errors:?}"
    );
}

#[test]
fn generic_types_methods_and_inference() {
    let source = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N], head: u32 }
type Ring4 = Ring<4>
r: Ring4
x: u32
impl<const N: u32> Ring<N> {
    fn write_xor(&mut self, v: &u32) { self.buf[self.head] ^= v }
    fn repeat<const K: u32>(&mut self, v: &u32) {
        for i in 0..K { cant self.write_xor(v) }
    }
}
fn apply<const N: u32>(ring: &mut Ring<N>, v: &u32) { cant ring.write_xor(v) }
fn main() {
    cant apply(&mut r, &x)
    recant apply(&mut r, &x)
    cant Ring::<4>::repeat::<2>(&mut r, &x)
    recant r.repeat::<2>(&x)
}
"#;
    parse_checked(source).unwrap_or_else(|e| panic!("{e:#?}"));
}

#[test]
fn nested_generic_types_and_local_records() {
    let source = r#"edition "2027"
struct Pair<const N: u32> { x: u32, y: u32 }
struct Outer<const N: u32> { inner: Pair<N * 2> }
enum Choice<const N: u32> { Empty, Data(Pair<N>) }
pairs: [Pair<2>; 2]
outer: Outer<2>
choice: Choice<2>
i: u32
impl<const N: u32> Pair<N> { fn bump(&mut self) { self.x += N } }
fn main() {
    cant pairs[i].bump()
    recant pairs[i].bump()
    local tmp: Pair<2> { cant tmp.bump(); recant tmp.bump() } delocal tmp
    with { let tmp: Pair<2> } do { cant tmp.bump(); recant tmp.bump() }
}

"#;
    parse_checked(source).unwrap_or_else(|e| panic!("{e:#?}"));
}

#[test]
fn generic_types_imports_and_private_spans() {
    use recant_syntax::contracts::parse_file_with;
    use std::path::Path;
    let leaf = format!(
        "{}edition \"2027\"\nstruct Ring<const N: u32> {{ buf: [u32; N], head: u32 }}\nimpl<const N: u32> Ring<N> {{ fn bump(&mut self) {{ self.buf[self.head] += N }} }}\n",
        "\n".repeat(80)
    );
    for (mid, root) in [
        (
            "",
            "import \"leaf.rc\" as leaf\nr: leaf::Ring<4>\nfn main() { cant r.bump(); recant r.bump() }",
        ),
        (
            "",
            "import \"leaf.rc\"\nr: Ring<4>\nfn main() { cant r.bump(); recant r.bump() }",
        ),
        (
            "edition \"2027\"\nimport \"leaf.rc\" as leaf\ntype Small = leaf::Ring<4>\n",
            "import \"mid.rc\"\nr: Small\nfn main() { cant r.bump(); recant r.bump() }",
        ),
    ] {
        let source = format!("edition \"2027\"\n{root}\n");
        parse_file_with(Path::new("/virtual/main.rc"), &source, &|p| match p
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
        {
            "leaf.rc" => Ok(leaf.clone()),
            "mid.rc" => Ok(mid.to_owned()),
            _ => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        })
        .unwrap_or_else(|e| panic!("{root}: {e:#?}"));
    }
}

#[test]
fn generic_types_import_failures_are_anchored_and_private() {
    use recant_syntax::contracts::parse_file_with;
    use std::path::Path;
    for leaf_body in [
        "struct Ring<const N: u32> { buf: [u32; N] }\n",
        "struct Ring<const N: u32> { buf: [u32; N] }\nimpl<const N: u32> Ring<N> { fn broken(&self) { self.buf[0] += N } }\n",
    ] {
        let root = "edition \"2027\"\nimport \"mid.rc\"\nr: Small\nfn main() { cant r.broken() }\n";
        let leaf = format!("{}edition \"2027\"\n{leaf_body}", "\n".repeat(80));
        let mid = format!(
            "{}edition \"2027\"\nimport \"leaf.rc\" as leaf\ntype Small = leaf::Ring<0>\n",
            "\n".repeat(80)
        );
        let errors = parse_file_with(Path::new("/virtual/main.rc"), root, &|p| match p
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
        {
            "leaf.rc" => Ok(leaf.clone()),
            "mid.rc" => Ok(mid.clone()),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        })
        .expect_err("invalid imported instantiation");
        for d in errors {
            assert!(
                d.span.start <= d.span.end && d.span.end <= root.len(),
                "{d:?}"
            );
            assert!(!d.message.contains('$'), "{d:?}");
        }
    }
    let root = "edition \"2027\"\nimport \"leaf.rc\"\nimpl<const N: u32> Ring<N> { fn extra(&self) {} }\nfn main() {}\n";
    let errors = parse_file_with(Path::new("/virtual/main.rc"), root, &|_| {
        Ok("edition \"2027\"\nstruct Ring<const N: u32> { x: u32 }\n".into())
    })
    .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("defined in this module"))
    );
}

#[test]
fn generic_types_allow_disjoint_concrete_impls_and_reject_overlaps() {
    let ok = concat!(
        "edition \"2027\"\n",
        "struct Ring<const N: u32> { x: u32 }\n",
        "r4: Ring<4>\n",
        "r8: Ring<8>\n",
        "impl<const N: u32> Ring<N> { fn shared(&mut self) { self.x += N } }\n",
        "impl Ring<4> { fn bump(&mut self) { self.x += 4 } }\n",
        "impl Ring<8> { fn bump(&mut self) { self.x += 8 } }\n",
        "fn main() { cant r4.shared(); cant r4.bump(); cant r8.shared(); cant r8.bump() }\n",
    );
    parse_checked(ok).unwrap();

    for overlapping in [
        "impl Ring<4> { fn bump(&mut self) { self.x += 4 } }\nimpl Ring<2 * 2> { fn bump(&mut self) { self.x += 4 } }\n",
        "impl<const N: u32> Ring<N> { fn bump(&mut self) { self.x += N } }\nimpl Ring<4> { fn bump(&mut self) { self.x += 4 } }\n",
        "impl Ring<4> { fn bump(&mut self) { self.x += 4 } }\nimpl<const N: u32> Ring<N> { fn bump(&mut self) { self.x += N } }\n",
        "impl<const N: u32> Ring<N> { fn bump(&mut self) { self.x += N } }\nimpl<const M: u32> Ring<M> { fn bump(&mut self) { self.x += M } }\n",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct Ring<const N: u32> {{ x: u32 }}\nr: Ring<4>\n{overlapping}fn main() {{ cant r.bump() }}\n"
        );
        let errors = parse_checked(&src).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|d| d.code == recant_ast::diag::Code::Duplicate),
            "{overlapping}: {errors:?}"
        );
    }
}

#[test]
fn generic_impl_const_fns_coexist_with_payload_enums() {
    let header = "edition \"2027\"\ntype T = u32\nstruct P { x: T }\nstruct Ring<const N: u32> { buf: [u32; N] }\n";
    let tail = "r: Ring<4>\nx: u32\n";
    for (enums, methods) in [
        (
            "enum Op { Add { a: u32, b: u32 } }",
            "const fn cap() -> u32 { N }",
        ),
        (
            "enum Op { Nop, Add { a: T, b: u32, p: P, } }",
            "const fn cap(o: Op) -> u32 { match o { Op::Add { a, p, .. } => a + p.x + N, Op::Nop => N } }",
        ),
        (
            "enum Option { None, Some(u32) }",
            "const fn cap(o: Option) -> u32 { match o { Option::Some(v) => v + N, Option::None => N } }",
        ),
        (
            "enum Option { None, Some(P), Two(T, u64) }",
            "const fn cap(o: Option) -> u32 { match o { Option::Some(p) => p.x + N, Option::Two(a, _) => a, Option::None => N } }",
        ),
    ] {
        let source = format!(
            "{header}{enums}\n{tail}impl<const N: u32> Ring<N> {{ {methods}\n fn go(&mut self) {{ self.buf[0] += N }} }}\nfn main() {{ cant r.go() }}\n"
        );
        if let Err(errors) = parse_checked(&source) {
            panic!("{source}\n{errors:?}");
        }
    }
    for (enums, methods, message) in [
        (
            "enum Op { Nop, Add { a: u32, b: u32 } }",
            "const fn cap(o: Op) -> u32 { match o { Op::Add { a, z } => a, _ => N } }",
            "unknown variant field `z`",
        ),
        (
            "enum Option { None, Some(u32) }",
            "const fn cap(o: Option) -> u32 { match o { Option::Some(a, b) => a + b, _ => N } }",
            "has 1 payload values, the pattern has 2",
        ),
        (
            "enum Op { Nop, Add { a: Missing, b: u32 } }",
            "const fn cap() -> u32 { N }",
            "unknown type `Missing`",
        ),
    ] {
        let source = format!(
            "{header}{enums}\n{tail}impl<const N: u32> Ring<N> {{ {methods} }}\nfn main() {{ x += 1 }}\n"
        );
        let errors = parse_checked(&source).expect_err(&source);
        assert!(
            errors.iter().any(|e| e.message.contains(message)),
            "{source}\n{errors:?}"
        );
    }
}

#[test]
fn scoped_block_exits_restore_bindings_across_if_for_and_with() {
    let ok = concat!(
        "edition \"2027\"\n",
        "struct A { x: u32 }\n",
        "struct B { y: u32 }\n",
        "struct Ring<const N: u32> { buf: [u32; N] }\n",
        "c: u32\n",
        "out: u32\n",
        "impl A { fn inc_a(&mut self) { self.x += 1 } }\n",
        "impl B { fn inc_b(&mut self) { self.y += 1 } }\n",
        "impl<const N: u32> Ring<N> {\n",
        "    fn step(&mut self) { self.buf[0] += N }\n",
        "    fn add_k<const K: u32>(&self, dst: &mut u32) { dst += self.buf[0] + K }\n",
        "}\n",
        "fn sum<const K: u32>(arr: &[u32; K], dst: &mut u32) { dst += K }\n",
        "fn first(p: &mut A) { cant p.inc_a() }\n",
        "fn second(p: &mut B) { cant p.inc_b() }\n",
        "fn main() {\n",
        "    if c != 0 {\n",
        "        let tmp: A\n",
        "        cant first(&mut tmp)\n",
        "        recant first(&mut tmp)\n",
        "        let r: Ring<4>\n",
        "        cant r.step()\n",
        "        cant r.add_k::<1>(&mut out)\n",
        "        recant r.add_k::<1>(&mut out)\n",
        "        recant r.step()\n",
        "        let buf: [u32; 4]\n",
        "        cant sum(&buf, &mut out)\n",
        "        recant sum(&buf, &mut out)\n",
        "    } else {\n",
        "        let tmp: B\n",
        "        cant second(&mut tmp)\n",
        "        recant second(&mut tmp)\n",
        "        let r: Ring<8>\n",
        "        cant r.step()\n",
        "        cant r.add_k::<2>(&mut out)\n",
        "        recant r.add_k::<2>(&mut out)\n",
        "        recant r.step()\n",
        "        let buf: [u32; 8]\n",
        "        cant sum(&buf, &mut out)\n",
        "        recant sum(&buf, &mut out)\n",
        "    }\n",
        "    for i in 0..2 {\n",
        "        with { let tmp: Ring<4>; let buf: [u32; 4] } do {\n",
        "            cant tmp.add_k::<3>(&mut out)\n",
        "            cant sum(&buf, &mut out)\n",
        "        }\n",
        "        with { let tmp: Ring<8>; let buf: [u32; 8] } do {\n",
        "            cant tmp.add_k::<5>(&mut out)\n",
        "            cant sum(&buf, &mut out)\n",
        "        }\n",
        "    }\n",
        "    local tmp: B {\n",
        "        cant tmp.inc_b()\n",
        "        recant tmp.inc_b()\n",
        "    } delocal tmp\n",
        "    local buf: [u32; 6] {\n",
        "        cant sum(&buf, &mut out)\n",
        "        recant sum(&buf, &mut out)\n",
        "    } delocal buf\n",
        "}\n",
    );
    parse_checked(ok).unwrap_or_else(|e| panic!("{e:#?}"));

    for leaked in [
        "fn main() { if c != 0 { let tmp: A; cant tmp.inc_a(); recant tmp.inc_a() }\ncant tmp.inc_a() }",
        "fn main() { for i in 0..1 { let tmp: A; cant tmp.inc_a(); recant tmp.inc_a() }\ncant tmp.inc_a() }",
        "fn main() { with { let tmp: A } do {}\ncant tmp.inc_a() }",
        "fn main() { local tmp: A {} delocal tmp\ncant tmp.inc_a() }",
        "fn donor(tmp: &mut A) {}\nfn main() { cant tmp.inc_a() }",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct A {{ x: u32 }}\nc: u32\nimpl A {{ fn inc_a(&mut self) {{ self.x += 1 }} }}\n{leaked}\n"
        );
        let errors = parse_checked(&src).expect_err(leaked);
        assert!(
            errors
                .iter()
                .any(|d| d.code == recant_ast::diag::Code::UnknownStruct),
            "{leaked}: {errors:?}"
        );
    }

    let leaked_arr = concat!(
        "edition \"2027\"\n",
        "c: u32\n",
        "out: u32\n",
        "fn sum<const K: u32>(arr: &[u32; K], dst: &mut u32) { dst += K }\n",
        "fn main() {\n",
        "    if c != 0 { let buf: [u32; 4]; cant sum(&buf, &mut out) }\n",
        "    cant sum(&buf, &mut out)\n",
        "}\n",
    );
    let errors = parse_checked(leaked_arr).expect_err("leaked array binding");
    assert!(
        errors
            .iter()
            .any(|d| d.code == recant_ast::diag::Code::InvalidConst),
        "{errors:?}"
    );

    for leaked in [
        "fn main() { if c != 0 { let tmp: Ring<4>; cant take_ring(&tmp, &mut out) }\ncant take_ring(&tmp, &mut out) }",
        "fn main() { for i in 0..1 { let tmp: Ring<4>; cant take_ring(&tmp, &mut out) }\ncant take_ring(&tmp, &mut out) }",
        "fn main() { with { let tmp: Ring<4> } do { cant take_ring(&tmp, &mut out) }\ncant take_ring(&tmp, &mut out) }",
        "fn main() { local tmp: Ring<4> { cant take_ring(&tmp, &mut out) } delocal tmp\ncant take_ring(&tmp, &mut out) }",
        "fn donor(tmp: &Ring<4>) {}\nfn main() { cant take_ring(&tmp, &mut out) }",
    ] {
        let src = format!(
            "edition \"2027\"\nstruct Ring<const N: u32> {{ buf: [u32; N] }}\nc: u32\nout: u32\nfn take_ring<const N: u32>(r: &Ring<N>, dst: &mut u32) {{ dst += N }}\n{leaked}\n"
        );
        let errors = parse_checked(&src).expect_err(leaked);
        assert!(
            errors
                .iter()
                .any(|d| d.code == recant_ast::diag::Code::InvalidConst),
            "{leaked}: {errors:?}"
        );
    }
}

#[test]
fn incremental_consts_aliases_and_nested_fields_elaborate() {
    let source = concat!(
        "edition \"2027\"\n",
        "const BASE = 3\n",
        "const DERIVED = BASE * 2\n",
        "struct P { x: u32 }\n",
        "type AliasP = P\n",
        "struct Ring<const N: u32> { buf: [u32; N] }\n",
        "type Ring4 = Ring<4>\n",
        "struct Inner { ring: Ring4 }\n",
        "struct Outer { inner: Inner }\n",
        "const FROM_ASSOC = AliasP::DIMS + Ring4::DOUBLE\n",
        "a: [u32; FROM_ASSOC]\n",
        "b: [u32; len(a) + DERIVED]\n",
        "const TOTAL = len(b) + Ring::<4>::CAP\n",
        "outer: Outer\n",
        "r: Ring<TOTAL>\n",
        "out: u32\n",
        "impl P { const DIMS = Self::HALF * 2\n const HALF = BASE }\n",
        "impl<const N: u32> Ring<N> {\n",
        "    const CAP = N\n",
        "    fn add_k<const K: u32>(&self, dst: &mut u32) { dst += self.buf[0] + K }\n",
        "}\n",
        "impl<const M: u32> Ring<M> { const DOUBLE = Self::CAP * P::DIMS }\n",
        "fn read_buf<const K: u32>(arr: &[u32; K], dst: &mut u32) { dst += K }\n",
        "fn main() {\n",
        "    cant outer.inner.ring.add_k::<2>(&mut out)\n",
        "    cant read_buf(&outer.inner.ring.buf, &mut out)\n",
        "    cant read_buf(&r.buf, &mut out)\n",
        "    a[0] += TOTAL\n",
        "}\n",
    );
    parse_checked(source).unwrap_or_else(|e| panic!("{e:#?}"));
}
