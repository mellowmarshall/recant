#![doc = "Explicit scalar cast coverage."]

use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn program(body: &str) -> String {
    format!("edition \"2027\"; x: i32; a: u32; b: u32; out: u32; fn main() {{ {body} }}")
}

#[test]
fn precedence_and_left_associativity() {
    for (a, b) in [
        ("~x as u32", "(~x) as u32"),
        ("-1 as u32", "(-1) as u32"),
        ("a as u32 * b as u32", "(a as u32) * (b as u32)"),
        ("a + b as u32", "a + (b as u32)"),
        ("a as u32 << 8", "(a as u32) << 8"),
        ("x as i8 as i32 as u32", "((x as i8) as i32) as u32"),
    ] {
        let parse = |expr| {
            parse_checked(&program(&format!("out ^= {expr}")))
                .unwrap()
                .unspanned()
        };
        assert_eq!(parse(a), parse(b), "{a}");
    }
}

#[test]
fn literals_constants_and_aliases_accept_explicit_conversion() {
    for (ty, expr) in [
        ("u32", "-1 as u32"),
        ("u64", "-1 as u64"),
        ("i8", "255 as i8"),
        ("u32", "0x1_0000_0005 as u32"),
        ("bool", "0 as bool"),
        ("bool", "5 as bool"),
        ("i32", "255 as i8 as i32"),
        ("u64", "-1 as i8 as u64"),
    ] {
        for value in [expr.to_owned(), "C".into()] {
            let source = format!(
                "edition \"2027\"; type Target = {ty}; const C = {expr}; out: Target; fn main() {{ out ^= {value} }}"
            );
            parse_checked(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        }
    }
    parse_checked("edition \"2027\"; type Byte = u8; out: u8; fn main() { out ^= 256 as Byte }")
        .unwrap();
    assert!(parse_checked(&program("out += -1")).is_err());
}

#[test]
fn non_scalar_and_unknown_targets_report_errors() {
    for target in [
        "Record",
        "Mode",
        "Bytes",
        "Missing",
        "[u8; 4]",
        "struct Record",
        "enum Mode",
    ] {
        let source = format!(
            "edition \"2027\"; struct Record {{ x: u32 }} enum Mode {{ A, B }} type Bytes = [u8; 4]; out: u32; fn main() {{ out ^= 1 as {target} }}"
        );
        assert!(parse_checked(&source).is_err(), "{target}");
    }
}

#[test]
fn legacy_casts_are_refused_without_breaking_as_identifiers() {
    for header in ["", "edition \"2026\"\n"] {
        let errors =
            parse_checked(&format!("{header}u32 x\nprocedure main\n x ^= 1 as u32")).unwrap_err();
        assert!(
            errors.iter().any(|e| e.message.contains("2027")),
            "{errors:?}"
        );
    }
    parse_checked("as x\nprocedure main\n x += as").unwrap();
}

#[test]
fn casts_preserve_secrecy_and_declassification() {
    let declarations = "edition \"2027\"; secret sec: u8; secret flag: bool; secret hidden: u32; out: u32; wide: u64; bytes: [u32; 4];";
    for statement in ["hidden ^= flag as u32", "wide ^= declassify(sec) as u64"] {
        parse_checked(&format!("{declarations} fn main() {{ {statement} }}")).unwrap();
    }
    for (statement, code) in [
        ("out ^= sec as u32", Code::SecretFlow),
        ("if sec as bool { out += 1 }", Code::SecretControl),
        ("assert(sec as bool)", Code::SecretControl),
        ("out ^= bytes[sec as u32]", Code::SecretAddress),
    ] {
        let errors =
            parse_checked(&format!("{declarations} fn main() {{ {statement} }}")).unwrap_err();
        assert!(
            errors.iter().any(|e| e.code == code),
            "{statement}: {errors:?}"
        );
    }
}

#[test]
fn contract_casts_have_a_clear_diagnostic() {
    let errors =
        parse_checked("edition \"2027\"; fn f(x: &u8) requires (x as u32) == 1 {} fn main() {}")
            .unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("casts are not supported in contracts")),
        "{errors:?}"
    );
}

#[test]
fn cast_expansion_uses_the_existing_depth_and_size_limits() {
    let chain = " as i32 as i64 as bool".repeat(300);
    let source = format!("edition \"2027\"; x: i32; out: bool; fn main() {{ out ^= x{chain} }}");
    let errors = parse_checked(&source).unwrap_err();
    assert!(errors.iter().any(|e| e.code == Code::TooDeep), "{errors:?}");
    let identity = " as u32".repeat(recant_syntax::engine::MAX_DEPTH + 1);
    for source in [
        format!("edition \"2027\"; x: u32; out: u32; fn main() {{ out ^= x{identity} }}"),
        format!("edition \"2027\"; const X: u32 = 1{identity}; fn main() {{}}"),
    ] {
        let errors = parse_checked(&source).unwrap_err();
        assert!(errors.iter().any(|e| e.code == Code::TooDeep), "{errors:?}");
    }
    for expr in ["-1", "(-1)", "((-1))"] {
        assert!(parse_checked(&program(&format!("out += {expr}"))).is_err());
    }
    assert!(parse_checked("edition \"2027\"; out: u64; fn main() { out ^= 1 as u32 }").is_err());
}

#[test]
fn const_casts_work_in_array_lengths_aliases_and_generic_arguments() {
    let source = r#"edition "2027";
type Count = u32;
type Bytes = [u8; 4 as Count];
a: Bytes;
b: [u8; 4 as u32];
fn step<const N: u32>(out: &mut [u8; N]) { out[0] ^= 1 as u8 }
fn main() {
  for i in 0..(2 as u32) { a[i] ^= 1 as u8 }
  cant step::<4 as Count>(&mut b)
}
"#;
    parse_checked(source).unwrap();
}
