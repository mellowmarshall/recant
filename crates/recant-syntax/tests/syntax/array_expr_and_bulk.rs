#![doc = "Runtime scalar array expressions, whole-array swaps, and bulk composite operations."]

use crate::check_harness::{check_ok, reject_code};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const HEADER: &str = r#"edition "2027"
struct Buffer { a: [u32; 2] }
struct Point { x: u32 }
enum State { A, B }
a: [u32; 2]
b: [u32; 2]
dst: [u32; 2]
s: Buffer
pts: [Point; 2]
states: [State; 2]
mat: [[u32; 2]; 2]
wide_a: [u64; 2]
wide_b: [u64; 2]
wide_dst: [u64; 2]
wide_out: u64
i: u32
j: u32
k: u32
out: u32
secret sec: [u32; 2]
secret sec_out: u32
secret sec_idx: u32
fn bump(p: &mut [u32; 2]) { p[0] += 1 }
fn touch() { cant bump(&mut a) }
fn shared(d: &mut [u32; 2], aa: &[u32; 2], bb: &[u32; 2], ix: &u32) {
  d[ix] += aa[ix] * bb[ix]
}
"#;

fn check(body: &str) {
    let source = format!("{HEADER}\nfn main() {{ {body} }}");
    check_ok(&source);
}

fn reject(body: &str, code: Code) {
    let source = format!("{HEADER}\nfn main() {{ {body} }}");
    reject_code(&source, code);
}

fn source(decls: &str, body: &str) -> String {
    format!("edition \"2027\"\n{decls}\nfn main() {{ {body} }}")
}

fn rejects(decls: &str, body: &str, code: Code) {
    reject_code(&source(decls, body), code);
}

#[test]
fn scalar_expression_reads_accept_all_places_and_wide_lifetimes() {
    for body in [
        "out += a[i] * b[j]",
        "dst[i] += a[i] * b[j]",
        "out += s.a[i] + pts[j].x + mat[i][j]",
        "out += b[a[i]]",
        "out += a[i + b[j]]",
        "wide_out += wide_a[i] + wide_b[j]",
        "wide_dst[i] += wide_a[i]",
        "local w: u64 = wide_a[i] { wide_out += w } delocal w = wide_a[i]",
        "local t: u32 = a[i] + 1 { out += t } delocal t = a[i] + 1",
        "local v: [u32; 2] { out += v[i] } delocal v",
        "cant shared(&mut dst, &a, &b, &i)",
        "assert(a[i] == 0)",
        "if a[i] { out += 1 }",
        "if a[i] { a[i] += 1 } fi a[i]",
        "if a[i] > a[j] { a[i] <=> a[j] } fi a[i] < a[j]",
        "if mat[i][j] { out += 1 } fi pts[i].x",
        "if out { out += 1 } fi a[i]",
        "if a[i] { out += 1 } fi out",
        "for n in a[i]..b[j] { out += n }",
        "sec_out += sec[i]",
    ] {
        check(body);
    }
}

#[test]
fn expression_reads_reject_self_updates() {
    for body in [
        "i += a[i]",
        "a[k] += a[i]",
        "a[i] += a[i]",
        "s.a[k] += s.a[i]",
        "wide_a[k] += wide_a[i]",
        "a[k] += b[a[k]]",
    ] {
        reject(body, Code::SelfUpdate);
    }
}

#[test]
fn omitted_fi_uses_transitive_effects() {
    for body in [
        "if a[i] { a[i] += 1 }",
        "if a[i] { i += 1 }",
        "if a[i] { a[i] <=> out }",
        "if a[i] { cant bump(&mut a) }",
        "if a[i] { cant touch() }",
        "if a[i] { skip } else { j <=> i }",
        "if out + a[i] { out += 1 }",
        "if b[a[i]] { a[j] += 1 }",
    ] {
        reject(body, Code::IfConditionWrite);
    }
}

#[test]
fn scalar_reads_reject_invalid_element_kinds() {
    for body in ["out += a[i].bogus", "out += out[0]", "out += pts[0]"] {
        reject(body, Code::ArrayKind);
    }
    reject("out += states[0]", Code::TypeMismatch);
}

#[test]
fn expression_reads_enforce_secrecy() {
    reject("out += sec[i]", Code::SecretFlow);
    for body in [
        "assert(sec[i] == 0)",
        "if sec[i] == 0 { skip }",
        "if a[i] { skip } fi sec[i] == 0",
    ] {
        reject(body, Code::SecretControl);
    }
    for body in ["out += a[sec_idx]", "out += b[sec[i]]"] {
        reject(body, Code::SecretAddress);
    }
}

#[test]
fn array_loop_bounds_are_immutable() {
    for body in [
        "for n in a[i]..b[j] { a[0] += 1 }",
        "for n in a[i]..b[j] { i += 1 }",
        "for n in a[i]..b[j] { cant bump(&mut b) }",
    ] {
        reject(body, Code::ForBounds);
    }
}

#[test]
fn legacy_reads_stay_rejected_and_xor_keeps_its_layout() {
    for edition in ["", "edition \"2026\"\n"] {
        let errors = parse_checked(&format!(
            "{edition}array a[2]\nout\nprocedure main\nout += a[0]"
        ))
        .unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == Code::MemoryRead),
            "{errors:?}"
        );
    }
    let program = parse_checked(
        "edition \"2027\"\na: [u32; 2]\nx: u32\ni: u32\nfn main() { x ^= a[i]; if i != 0 { x += 1 } }",
    )
    .unwrap();
    assert_eq!(program.vars.len(), 2);
}

#[test]
fn bulk_composite_scalar_types_shapes_and_borrows() {
    for ty in ["u32", "i32", "u8", "i8", "u16", "i16", "u64", "i64", "bool"] {
        for shape in [
            format!("[{ty}; 2]"),
            format!("[[{ty}; 2]; 3]"),
            format!("[[[{ty}; 2]; 2]; 2]"),
        ] {
            for op in ["<=>", "+=", "-=", "^="] {
                if ty == "bool" && matches!(op, "+=" | "-=") {
                    continue;
                }
                let decls = format!("a: {shape}\nb: {shape}");
                let src = source(&decls, &format!("a {op} b"));
                parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
                let mode = if op == "<=>" { "&mut" } else { "&" };
                let decls = format!(
                    "{decls}\nfn step(dst: &mut {shape}, src: {mode} {shape}) {{ dst {op} src }}"
                );
                let src = source(&decls, &format!("cant step(&mut a, {mode} b)"));
                parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
            }
        }
    }
}

#[test]
fn bulk_composite_records_locals_fields_and_generics() {
    let declarations = "struct Point { x: u32, w: u64 }\nstruct Grid<const N: u32> { origin: Point, a: [[i64; N]; 2], b: [u32; N], points: [Point; N] }\ng: Grid<2>\nh: Grid<2>\npts: [Point; 2]\nother: [Point; 2]\nimpl<const N: u32> Grid<N> { fn add(&mut self, rhs: &Self) { self += rhs } fn exchange(&mut self, rhs: &mut Self) { self <=> rhs } }\nfn mat<const R: u32, const C: u32>(dst: &mut [[i64; C]; R], src: &[[i64; C]; R]) { dst += src }";
    for body in [
        "g += h; g -= h; g ^= h; g <=> h",
        "pts += other; pts -= other; pts ^= other; pts <=> other",
        "g.origin += h.origin; g.a <=> h.a; g.b ^= h.b; g.points += h.points",
        "cant g.add(&h); cant g.exchange(&mut h); cant mat(&mut g.a, &h.a)",
        "local tmp: Grid<2> { tmp += h; tmp -= h; tmp <=> g; tmp <=> g } delocal tmp",
        "local tmp: [[i64; 2]; 2] { tmp += g.a; tmp -= g.a; tmp <=> h.a; tmp <=> h.a } delocal tmp",
        "with { g += h } do { h.origin.x ^= 0 }",
    ] {
        let src = source(declarations, body);
        if body.starts_with("with") {
            let errors = parse_checked(&src).unwrap_err();
            assert!(
                errors.iter().any(|e| e.code == Code::WithUncompute),
                "{errors:?}"
            );
        } else {
            parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
        }
    }
    parse_checked(&source(declarations, "with { g += h } do { skip }")).unwrap();
    parse_checked(&source(
        "struct Pair { a: [u32; 2], b: [u32; 2] }\ns: Pair",
        "s.a <=> s.b; s.a += s.b",
    ))
    .unwrap();
    parse_checked(&source(
        "enum Phase { Idle, Active(u64) }\na: [Phase; 2]\nb: [Phase; 2]",
        "a <=> b",
    ))
    .unwrap();
}

#[test]
fn bulk_composite_shape_type_operator_and_expression_errors() {
    for op in ["<=>", "+=", "-=", "^="] {
        for right in ["[[u32; 3]; 2]", "[u32; 6]", "[[u32; 2]; 2]"] {
            rejects(
                &format!("a: [[u32; 2]; 3]\nb: {right}"),
                &format!("a {op} b"),
                Code::ArraySize,
            );
        }
        rejects(
            "a: [u32; 2]\nb: [i32; 2]",
            &format!("a {op} b"),
            Code::TypeMismatch,
        );
        rejects(
            "struct Point { x: u32 }\nstruct Other { x: u32 }\na: [Point; 2]\nb: [Other; 2]",
            &format!("a {op} b"),
            Code::TypeMismatch,
        );
        rejects(
            "struct Point { x: u32 }\na: [Point; 2]\nb: [Point; 3]",
            &format!("a {op} b"),
            Code::ArraySize,
        );
    }
    for decls in [
        "a: [u32; 2]\nb: [u32; 2]",
        "struct P { x: u32 }\na: P\nb: P",
    ] {
        for body in [
            "a rotl= b",
            "a rotr= b",
            "a += b + 1",
            "a ^= b + 1",
            "a += 1",
            "a += (b)",
        ] {
            rejects(decls, body, Code::TypeMismatch);
        }
    }
    for ty in ["[bool; 2]", "P"] {
        for op in ["+=", "-="] {
            rejects(
                &format!("struct P {{ x: bool }}\na: {ty}\nb: {ty}"),
                &format!("a {op} b"),
                Code::TypeMismatch,
            );
        }
    }
    rejects(
        "struct P { x: u32 }\nstruct Q { x: u32 }\na: P\nb: Q",
        "a += b",
        Code::TypeMismatch,
    );
    rejects("a: [u32; 4097]\nb: [u32; 4097]", "a += b", Code::TooDeep);
    rejects("a: [u32; 4097]\nb: [u32; 4097]", "a <=> b", Code::TooDeep);
}

#[test]
fn bulk_composite_self_and_overlapping_paths() {
    for op in ["<=>", "+=", "-=", "^="] {
        rejects("a: [u64; 2]", &format!("a {op} a"), Code::SelfUpdate);
        rejects(
            "struct P { a: [u32; 2] }\ns: P",
            &format!("s.a {op} s.a"),
            Code::SelfUpdate,
        );
        rejects(
            "struct P { x: u32 }\na: [P; 2]",
            &format!("a {op} a"),
            Code::SelfUpdate,
        );
    }
    for body in [
        "p += p",
        "outer.inner ^= outer.inner",
        "outer += outer.inner",
        "outer.inner -= outer",
    ] {
        rejects(
            "struct P { x: u32, w: u64 }\nstruct Outer { inner: P }\np: P\nouter: Outer",
            body,
            Code::SelfUpdate,
        );
    }
}

#[test]
fn bulk_composite_enum_updates_are_refused_at_any_depth() {
    for ty in [
        "Phase",
        "[Phase; 2]",
        "Direct",
        "Nested",
        "ArrayField",
        "[Direct; 2]",
    ] {
        for op in ["+=", "-=", "^="] {
            rejects(
                &format!(
                    "enum Phase {{ Idle, Active(u32) }}\nstruct Direct {{ phase: Phase }}\nstruct Nested {{ inner: Direct }}\nstruct ArrayField {{ phases: [Phase; 2] }}\na: {ty}\nb: {ty}"
                ),
                &format!("a {op} b"),
                Code::StructKind,
            );
        }
    }
}

#[test]
fn bulk_composite_shared_destinations_and_swaps_are_refused() {
    for ty in ["[u64; 2]", "[[u32; 2]; 2]", "P", "[P; 2]"] {
        for op in ["<=>", "+=", "-=", "^="] {
            rejects(
                &format!(
                    "struct P {{ x: u32, w: u64 }}\na: {ty}\nb: {ty}\nfn step(dst: &{ty}, src: &mut {ty}) {{ dst {op} src }}"
                ),
                "cant step(&a, &mut b)",
                Code::BorrowMutation,
            );
        }
        rejects(
            &format!(
                "struct P {{ x: u32, w: u64 }}\na: {ty}\nb: {ty}\nfn step(dst: &mut {ty}, src: &{ty}) {{ dst <=> src }}"
            ),
            "cant step(&mut a, &b)",
            Code::BorrowMutation,
        );
    }
}

#[test]
fn bulk_composite_secrecy_is_checked_per_leaf() {
    for ty in ["[u64; 2]", "P", "[P; 2]", "Container"] {
        let defs = "struct P { x: u32, secret key: u64 }\nstruct Container { p: P, a: [u32; 2] }";
        for op in ["<=>", "+=", "-=", "^="] {
            rejects(
                &format!("{defs}\na: {ty}\nsecret b: {ty}"),
                &format!("a {op} b"),
                Code::SecretFlow,
            );
            parse_checked(&source(
                &format!("{defs}\nsecret a: {ty}\nsecret b: {ty}"),
                &format!("a {op} b"),
            ))
            .unwrap();
            if op != "<=>" {
                parse_checked(&source(
                    &format!("{defs}\nsecret a: {ty}\nb: {ty}"),
                    &format!("a {op} b"),
                ))
                .unwrap();
            } else {
                rejects(
                    &format!("{defs}\nsecret a: {ty}\nb: {ty}"),
                    "a <=> b",
                    Code::SecretFlow,
                );
            }
        }
        parse_checked(&source(
            &format!("{defs}\na: {ty}\nb: {ty}"),
            "a <=> b; a ^= b",
        ))
        .unwrap();
    }
}

#[test]
fn bulk_composite_legacy_and_constant_operations_are_unchanged() {
    for body in ["a <=> b", "a += b", "a -= b", "a ^= b"] {
        assert!(parse_checked(&format!("array a[2]\narray b[2]\nprocedure main\n{body}")).is_err());
    }
    parse_checked(&source(
        "const K: [u32; 2] = [1, 2]\na: [u32; 2]\nb: [u8; 2]",
        "a += K; a -= K; b ^= b\"hi\"",
    ))
    .unwrap();
}
