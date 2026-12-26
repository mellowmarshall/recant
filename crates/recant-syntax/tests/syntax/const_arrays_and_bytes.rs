#![doc = "Typed constant arrays and byte-string row polish through the source compiler."]

use crate::check_harness::{check_ok, ed2027_decls, reject_msg};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

const AB: &str = "['a' as u8, 'b' as u8]";
const LENGTH: &str = "constant array length mismatch";
const STRUCTURE: &str = "constant structural type mismatch";

fn accepted(declarations: &str) {
    check_ok(&ed2027_decls(declarations));
}

fn holds(assertion: &str) {
    accepted(&format!("const assert {assertion}"));
    runs(&format!("  {assertion}"));
}

fn runs(body: &str) {
    accepted(&format!(
        "const fn probe(n: u32) -> bool {{\n{body}\n}}\nconst assert probe(1)"
    ));
}

fn rejected(declarations: &str, message: &str) {
    reject_msg(&ed2027_decls(declarations), Code::InvalidConst, message);
    assert_eq!(Code::InvalidConst.id(), "R-WF-017");
}

fn fails(body: &str, message: &str) {
    rejected(
        &format!("const fn probe(n: u32) -> bool {{\n{body}\n}}\nconst assert probe(1)"),
        message,
    );
}

fn invalid(expression: &str, message: &str) {
    rejected(&format!("const K = {expression}"), message);
    fails(&format!("  let value = {expression}\n  true"), message);
}

fn literal(expression: &str, message: &str) {
    rejected(&format!("const assert {expression}.len() == 2"), message);
    invalid(&format!("{expression}.len()"), message);
}

#[test]
fn const_arrays_declarations_and_lookups() {
    for (ty, values) in [
        ("u32", "1, 2, 3, 4"),
        ("word", "1, 2, 3, 4"),
        ("i32", "-4, -1, 0, 2147483647"),
        ("u8", "0xFF, 0b10, 0, 4"),
        ("i8", "-128, 127, -1, 0"),
        ("u16", "65535, 1, 2, 3"),
        ("i16", "-32768, 32767, 0, 1"),
        ("bool", "true, false, 0, 1"),
        ("u64", "18446744073709551615, 4294967296, 1, 0"),
        ("i64", "i64::MIN, -1, 0, 9223372036854775807"),
    ] {
        for operand in ["K[0]", "K[i]"] {
            let src = format!(
                "edition \"2027\"\nconst K: [{ty}; 4] = [{values},]\nout: {ty}\ni: u32\nfn main() {{ out ^= {operand} }}"
            );
            parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
        }
    }
    for decls in [
        "const BASE: u32 = 3\nconst OTHER: [u32; 2] = [0; 2]\nconst STEP: [u32; 4] = [BASE, BASE + 1, BASE * 2, len(OTHER)]\nconst N = len(STEP)\nconst X = STEP[1]",
        "type Vec4 = [u32; 4]\nconst IV: Vec4 = [1, 2, 3, 4]",
        "struct Aes { x: u32 }\nimpl Aes { const SBOX: [u8; 2] = [1, 2] fn read(&self, x: &mut u8, i: u32) { x ^= Self::SBOX[i] } }",
        "struct Ring<const N: u32> { buf: [u32; N] }\ntype Ring4 = Ring<4>\nimpl<const N: u32> Ring<N> { const INIT: [u32; N] = [0; N] }",
    ] {
        let src = format!("edition \"2027\"\n{decls}\nfn main() {{}}");
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
}

#[test]
fn const_arrays_invalid_declarations() {
    for (decl, code) in [
        ("const K: [u8; 2] = [1, 256]", Code::TypeMismatch),
        ("const K: [u32; 2] = [1, -1]", Code::TypeMismatch),
        ("const K: [i8; 2] = [1, -129]", Code::TypeMismatch),
        ("const K: [bool; 2] = [1, 2]", Code::TypeMismatch),
        ("const K: u32 = [1, 2]", Code::TypeMismatch),
        ("const K: [u32; 2] = 1", Code::TypeMismatch),
        ("const K: [u32; 0] = []", Code::ArraySize),
        ("const K: [u32; 2] = [1]", Code::ArraySize),
        ("const K: [u32; 2] = [1; 3]", Code::ArraySize),
        ("const K: [u32; 4097] = [0; 4097]", Code::ArraySize),
    ] {
        let src = format!("edition \"2027\"\n{decl}\nfn main() {{}}");
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
}

#[test]
fn const_arrays_runtime_safety() {
    for (stmt, code) in [
        ("i += K[i]", Code::SelfUpdate),
        ("i ^= K[i]", Code::SelfUpdate),
        ("for j in 0..K[i] { i += 1 }", Code::ForBounds),
        ("out ^= K[2]", Code::ArraySize),
        ("out += K[signed]", Code::TypeMismatch),
        ("out ^= K[flag]", Code::TypeMismatch),
        ("out ^= K[wide]", Code::TypeMismatch),
        ("out ^= K[secret_index]", Code::SecretControl),
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\ni: u32\nout: u32\nsigned: i32\nflag: bool\nwide: u64\nsecret secret_index: u32\nfn main() {{ {stmt} }}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    for stmt in [
        "K[0] += 1",
        "out <=> K[0]",
        "K[0] <=> K[1]",
        "cant f(&mut K)",
        "a rotl= K",
        "a <=> K",
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\nout: u32\na: [u32; 2]\nfn f(a: &mut [u32; 2]) {{ a[0] += 1 }}\nfn main() {{ {stmt} }}"
        );
        assert!(parse_checked(&src).is_err(), "{src}");
    }
}

#[test]
fn const_arrays_associated_generic_and_bulk_contracts() {
    for expr in ["Ring::<4>::INIT[i]", "Ring4::INIT[i]", "len(Ring4::INIT)"] {
        let src = format!(
            "edition \"2027\"\nstruct Ring<const N: u32> {{ buf: [u32; N] }}\ntype Ring4 = Ring<4>\ni: u32\nout: u32\nimpl<const N: u32> Ring<N> {{ const INIT: [u32; N] = [3; N] }}\nfn main() {{ out ^= {expr} }}"
        );
        parse_checked(&src).unwrap_or_else(|e| panic!("{src}\n{e:?}"));
    }
    for (dest, code) in [
        ("&[u32; 2]", Code::BorrowMutation),
        ("&mut [u32; 3]", Code::ArraySize),
        ("&mut [i32; 2]", Code::TypeMismatch),
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [u32; 2] = [1, 2]\nfn f(a: {dest}) {{ a ^= K }}\nfn main() {{}}"
        );
        let errors = parse_checked(&src).expect_err(&src);
        assert!(errors.iter().any(|d| d.code == code), "{src}\n{errors:?}");
    }
    for expr in ["K[0]", "K[i]"] {
        let src = format!(
            "edition \"2027\"\nconst K: [i32; 2] = [-1, 2]\nout: u32\ni: u32\nfn main() {{ out += {expr} }}"
        );
        assert!(
            parse_checked(&src)
                .unwrap_err()
                .iter()
                .any(|d| d.code == Code::TypeMismatch)
        );
    }
}

#[test]
fn const_arrays_constant_loops_fold_and_check_bounds() {
    let source = "edition \"2027\"\nconst K: [u32; 3] = [3, 5, 7]\nout: u32\nfn main() { for i in 0..3 { out ^= K[i] } }";
    let program = parse_checked(source).unwrap();
    assert!(
        !program
            .vars
            .iter()
            .any(|n| n.text.starts_with("$const_read"))
    );
    let errors = parse_checked(&source.replace("0..3", "0..4")).unwrap_err();
    assert!(
        errors.iter().any(|d| d.code == Code::ArraySize),
        "{errors:?}"
    );
}

#[test]
fn const_arrays_maximum_table_has_logarithmic_dispatch_depth() {
    use recant_ast::ast::{Stmt, StmtKind};
    fn depth(body: &[Stmt]) -> usize {
        body.iter()
            .map(|s| match &s.kind {
                StmtKind::If { t, f, .. } => 1 + depth(t).max(depth(f)),
                StmtKind::Loop { b, r, .. } => 1 + depth(b).max(depth(r)),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }
    let source = "edition \"2027\"\nconst K: [u64; 1024] = [4294967297; 1024]\nout: u64\ni: u32\nfn main() { out ^= K[i] }";
    let program = parse_checked(source).unwrap();
    assert_eq!(depth(&program.procs[0].body), 10);
    let errors = parse_checked(&source.replace("1024", "1025")).unwrap_err();
    assert!(errors.iter().any(|d| d.code == Code::ArraySize));
}

#[test]
fn const_arrays_reject_scalar_field_selectors() {
    for src in [
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out ^= K[i].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out += K[i].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\nfn main() { out ^= K[0].bogus }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nout: u32\ni: u32\nfn main() { out ^= K[i].a.b }",
        "edition \"2027\"\nconst K: [u32; 1] = [2]\nconst X = K[0].bogus\nfn main() {}",
    ] {
        let errors = parse_checked(src).expect_err(src);
        assert!(!errors.is_empty(), "{src}");
        if !src.contains("const X") {
            assert!(
                errors.iter().any(|d| d.code == Code::StructKind),
                "{src}: {errors:?}"
            );
        }
    }
}

#[test]
fn index_assignment_keeps_byte_string_rows_the_same_length() {
    for (statement, message) in [
        ("a[0] = b\"xyz\"", LENGTH),
        ("a[1] = b\"\"", LENGTH),
        ("a[0] = b\"x\"", LENGTH),
        ("a[1] = ['x' as u8]", LENGTH),
        ("a[1] = ['x' as u8, 'y' as u8, 'z' as u8]", LENGTH),
        ("a[0] = [1 as u32, 2 as u32]", STRUCTURE),
        ("a = [b\"xyz\", b\"cde\"]", LENGTH),
    ] {
        fails(
            &format!("  let mut a = [b\"ab\", b\"cd\"]\n  {statement}\n  true"),
            message,
        );
    }
    for statement in [
        "g[0][1] = b\"xyz\"",
        "g[0][0] = b\"\"",
        "g[0] = [b\"abc\", b\"def\"]",
        "g[0][1] = ['x' as u8]",
    ] {
        fails(
            &format!("  let mut g = [[b\"ab\", b\"cd\"]]\n  {statement}\n  true"),
            LENGTH,
        );
    }
    fails(
        "  let mut t = ([b\"ab\", b\"cd\"], 1)\n  t.0[1] = b\"xyz\"\n  true",
        LENGTH,
    );
    fails(
        "  let mut mix = [b\"ab\", ['c' as u8, 'd' as u8]]\n  mix[0] = b\"xyz\"\n  true",
        LENGTH,
    );
}

#[test]
fn same_length_byte_string_rows_are_reassigned() {
    runs(
        "  let mut a = [b\"ab\", b\"cd\"]\n  a[0] = b\"ef\"\n  a[1] = ['g' as u8, 'h' as u8]\n  a[0] == b\"ef\" && a[1] == b\"gh\" && a == [b\"ef\", b\"gh\"] && a[1][0] == 'g'",
    );
    runs(
        "  let mut g = [[b\"ab\", b\"cd\"]]\n  g[0][1] = b\"xy\"\n  g[0][0] = ['p' as u8, 'q' as u8]\n  g[0] == [b\"pq\", b\"xy\"] && g[0][1][1] == 'y'",
    );
    runs("  let mut a = [b\"ab\", b\"cd\"]\n  a = [b\"wx\", b\"yz\"]\n  a.flatten() == b\"wxyz\"");
    runs("  let mut s = b\"ab\"\n  s = b\"longer\"\n  s.len() == 6");
    runs("  let mut t = (b\"ab\", 1)\n  t.0 = b\"longer\"\n  t.0.len() == 6");
}

#[test]
fn byte_string_and_byte_array_rows_mix_in_either_order() {
    let (first, second) = (format!("[b\"ab\", {AB}]"), format!("[{AB}, b\"ab\"]"));
    for assertion in [
        format!("{first} == {second} && {second} == {first}"),
        format!("{first} == [b\"ab\", b\"ab\"] && {second} == [{AB}, {AB}]"),
        format!("{first} != [b\"ab\", b\"ac\"] && {second} != [b\"zb\", b\"ab\"]"),
        format!("{first}[0][1] == 'b' && {first}[1][0] == 'a'"),
        format!("{second}[0][1] == 'b' && {second}[1][0] == 'a'"),
        "[b\"ab\", [1 as u8, 2 as u8]][0][1] == 'b' && [b\"ab\", [1 as u8, 2 as u8]][1][0] == 1"
            .to_owned(),
        format!("{first}.len() == 2 && {second}.len() == 2 && {first}[0].len() == 2"),
        format!("{first}.flatten() == b\"abab\" && {second}.flatten() == b\"abab\""),
        format!(
            "{first}.transpose() == [b\"aa\", b\"bb\"] && {second}.transpose() == [b\"aa\", b\"bb\"]"
        ),
    ] {
        holds(&assertion);
    }
    for literal in [&first, &second] {
        runs(&format!(
            "  let rows = {literal}\n  rows[0] == b\"ab\" && rows[1] == b\"ab\" && rows.flatten().len() == 4 && rows.transpose()[1] == b\"bb\""
        ));
        accepted(&format!(
            "const fn rows() -> [[u8; 2]; 2] {{\n  {literal}\n}}\nconst assert rows() == [b\"ab\", b\"ab\"] && rows()[1][1] == 'b'"
        ));
    }
}

#[test]
fn mixed_rows_reject_other_lengths_and_element_types() {
    literal("[b\"ab\", [1 as u8, 2 as u8, 3 as u8]]", LENGTH);
    literal("[[1 as u8, 2 as u8, 3 as u8], b\"ab\"]", LENGTH);
    literal("[b\"ab\", [1 as u8]]", LENGTH);
    literal("[b\"\", [1 as u8]]", LENGTH);
    literal("[b\"ab\", b\"abc\"]", LENGTH);
    literal("[b\"ab\", [1 as u8, 2 as u8], b\"abc\"]", LENGTH);
    literal("[b\"ab\", [1 as u32, 2 as u32]]", STRUCTURE);
    literal("[[1 as u32, 2 as u32], b\"ab\"]", STRUCTURE);
    literal("[b\"ab\", 7 as u8]", STRUCTURE);
    literal("[b\"ab\", (1 as u8, 2 as u8)]", STRUCTURE);
}

#[test]
fn unannotated_byte_string_rows_flatten_and_transpose() {
    for assertion in [
        "[b\"hi\", b\"ho\"].flatten() == b\"hiho\"",
        "[b\"hi\", b\"ho\"].flatten() == ['h' as u8, 'i' as u8, 'h' as u8, 'o' as u8]",
        "[b\"hi\", b\"ho\"].flatten().len() == 4 && [b\"hi\", b\"ho\"].flatten()[3] == 'o'",
        "[b\"abc\"].flatten() == b\"abc\" && [b\"a\", b\"b\", b\"c\"].flatten() == b\"abc\"",
        "[b\"hi\", b\"ho\"].transpose() == [b\"hh\", b\"io\"]",
        "[b\"hi\", b\"ho\"].transpose() == [['h' as u8, 'h' as u8], ['i' as u8, 'o' as u8]]",
        "[b\"hi\", b\"ho\"].transpose().transpose() == [b\"hi\", b\"ho\"]",
        "[b\"abc\", b\"def\"].transpose() == [b\"ad\", b\"be\", b\"cf\"]",
        "[b\"abc\", b\"def\"].transpose().len() == 3 && [b\"abc\", b\"def\"].transpose()[2][1] == 'f'",
        "[b\"hi\", b\"ho\"].transpose().flatten() == b\"hhio\"",
    ] {
        holds(assertion);
    }
    runs(
        "  let a = [b\"hi\", b\"ho\"]\n  let typed: [[u8; 2]; 2] = [b\"hi\", b\"ho\"]\n  a.flatten() == b\"hiho\" && a.flatten() == typed.flatten() && a.transpose() == typed.transpose() && a.transpose() == [b\"hh\", b\"io\"]",
    );
    runs(
        "  let a = [b\"hi\", b\"ho\"]\n  let flat: [u8; 4] = a.flatten()\n  let turned: [[u8; 2]; 2] = a.transpose()\n  flat[1] == 'i' && turned[1] == b\"io\"",
    );
    accepted(
        "const fn flat() -> [u8; 4] {\n  let a = [b\"hi\", b\"ho\"]\n  a.flatten()\n}\nconst fn turned() -> [[u8; 2]; 2] {\n  [b\"hi\", b\"ho\"].transpose()\n}\nconst assert flat() == b\"hiho\" && turned() == [b\"hh\", b\"io\"]",
    );
}

#[test]
fn empty_byte_string_rows_are_rejected_without_panicking() {
    for method in ["flatten", "transpose"] {
        let empty = format!("`.{method}()` cannot take an empty byte string");
        invalid(&format!("[b\"\", b\"\"].{method}()"), &empty);
        invalid(&format!("[b\"\"].{method}()"), &empty);
        fails(
            &format!("  let a = [b\"\", b\"\"]\n  a.{method}().len() == 0"),
            &empty,
        );
        let grid = format!("`.{method}()` requires a two-dimensional array receiver");
        invalid(&format!("b\"hi\".{method}()"), &grid);
        invalid(&format!("[1 as u8, 2 as u8].{method}()"), &grid);
    }
}
