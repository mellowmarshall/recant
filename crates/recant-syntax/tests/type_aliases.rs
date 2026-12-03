#![doc = "Type alias and qualified import regression coverage."]

use recant_syntax::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};
use std::path::Path;

#[test]
fn qualified_modules_and_aliases_check_from_real_files() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/qualified_aliases.rc");
    let source = std::fs::read_to_string(&file).unwrap();
    parse_file_checked(&file, &source).unwrap();
}

#[test]
fn alias_secrecy_and_scalar_payloads_share_existing_types() {
    let source = r#"edition "2027"
type Word = u32
type Next = Word
type Key = secret Word
type Block = [Next; 2]
enum Mode { Idle, Add(Word), Pair { a: Next, b: Word } }
type M = Mode
struct Frame { hdr: Block, mode: M }
secret key: Key
f: Frame
out: Word
fn take(k: &Key, w: &mut Word, blk: &mut Block, mode: &M) { w += declassify(k) }
fn main() {
  cant take(&key, &mut out, &mut f.hdr, &f.mode)
  local as: Word = 0 {} delocal as = 0
  with { let as: Word = 1 } { out += as }
}
"#;
    parse_checked(source).unwrap();
    for source in [
        "type as\nprocedure main type += as",
        "edition \"2026\"\ntype as\nprocedure main type += as",
        "edition \"2027\"\nas: u32\nfn main() { as += 1 }",
    ] {
        parse_checked(source).unwrap();
    }
}

#[test]
fn alias_errors_have_original_source_spans() {
    for (source, code, token) in [
        (
            "type A = Missing\nfn main() {}",
            Code::UnknownStruct,
            "Missing",
        ),
        (
            "type A = u32\ntype A = i32\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = u32\nconst A = 1\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = u32\nfn A() {}\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = B\ntype B = A\nfn main() {}",
            Code::UnknownStruct,
            "B",
        ),
        (
            "type A = [u32; 2]\nfn main() { local x: A = 0 {} delocal x = 0 }",
            Code::TypeMismatch,
            "A",
        ),
        (
            "type A = [u32; 2]\nfn main() { with { let x: A = 0 } {} }",
            Code::TypeMismatch,
            "A",
        ),
    ] {
        let source = format!("edition \"2027\"\n{source}");
        let diagnostics = parse_checked(&source).unwrap_err();
        let d = diagnostics.iter().find(|d| d.code == code).unwrap();
        assert_eq!(&source[d.span.start..d.span.end], token, "{diagnostics:?}");
    }
    assert!(parse_checked("edition \"2027\"\nsecret x: secret u32\nfn main() {}").is_err());
}

#[test]
fn qualified_names_do_not_leak_and_diagnostics_keep_original_spans() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/qualified_aliases.rc");
    for (tail, code, spelling) in [
        (
            "import \"modules/alias_b.rc\" as a\nfn main() {}",
            Code::Duplicate,
            "a",
        ),
        ("type a = u32\nfn main() {}", Code::Duplicate, "a"),
        ("fn a() {}\nfn main() {}", Code::Duplicate, "a"),
        ("fn main() { cant step() }", Code::UnknownProcedure, "step"),
        (
            "fn main() { cant a::missing() }",
            Code::UnknownProcedure,
            "a::missing",
        ),
        ("x: u32\nfn main() { x += N }", Code::Undeclared, "N"),
        (
            "type A = Missing\nfn main() {}",
            Code::UnknownStruct,
            "Missing",
        ),
    ] {
        let src = format!("edition \"2027\"\nimport \"modules/alias_a.rc\" as a\n{tail}");
        let errors = parse_file_checked(&file, &src).unwrap_err();
        let error = errors
            .iter()
            .find(|e| e.code == code)
            .unwrap_or_else(|| panic!("{errors:?}"));
        assert_eq!(
            &src[error.span.start..error.span.end],
            spelling,
            "{errors:?}"
        );
    }
}

#[test]
fn scalar_alias_secrecy_reaches_arrays_and_enum_payloads() {
    let source = include_str!("../../../spec/lang/ed2027/secret_aliases.rc");
    parse_checked(source).unwrap();
    for (from, to) in [
        ("local scratch: Key", "local scratch: u32"),
        ("out += declassify(value)", "out += value"),
        ("declassify(tmp)", "tmp"),
        ("dst += declassify(value)", "dst += value"),
    ] {
        let errors = parse_checked(&source.replace(from, to)).unwrap_err();
        assert!(
            errors.iter().any(|d| d.code == Code::SecretFlow),
            "{errors:?}"
        );
    }
}
