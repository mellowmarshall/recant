#![doc = "Compile-time assertion source and tool checks."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn source(decls: &str) -> String {
    format!("edition \"2027\"\n{decls}\nfn main() {{}}\n")
}

fn invalid(decls: &str, message: &str) {
    let source = source(decls);
    let errors = parse_checked(&source).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|d| d.code == Code::InvalidConst && d.message.contains(message)),
        "{source}\n{errors:?}"
    );
}

#[test]
fn top_level_order_types_and_erasure() {
    let decls = r#"
const assert N == twice(4), "forward reference"
const assert len(items) == 3
const assert len(TABLE) == 2
const assert State::Ready == 0
const assert true
const assert 1
const assert -1
const assert WORD
const N = 8
const WORD: word = 1
const TABLE: [u32; 2] = [2, 4]
const fn twice(n: u32) -> u32 { assert n > 0; n * 2 }
struct Item { value: u32 }
enum State { Ready, Busy }
items: [u32; 3]
const assert twice(TABLE[0]) == 4
"#;
    let actual = parse_checked(&source(decls)).unwrap();
    let expected = parse_checked(&source("items: [u32; 3]")).unwrap();
    assert_eq!(actual.unspanned(), expected.unspanned());
}

#[test]
fn function_live_and_untaken_assertions() {
    parse_checked(&source(
        r#"
const fn checked(n: word) -> word {
    assert n, "nonzero"
    assert 1
    assert true
    if false { assert false, "untaken if" }
    match n { 0 => { assert false }, _ => { assert true } }
    n
}
const assert checked(3) == 3
const fn unused() -> word { assert false; 1 }
"#,
    ))
    .unwrap();
}

#[test]
fn failures_have_the_assertion_span_and_message() {
    for (decls, message) in [
        ("const assert false", "const assert failed"),
        (
            "const assert 0, \"table broken\"",
            "const assert failed: table broken",
        ),
        (
            "const fn f() -> word { assert false; 1 }\nconst A = f()",
            "const fn assert failed",
        ),
        (
            "const fn f() -> word { assert 0, \"bad input\"; 1 }\nconst assert f()",
            "const fn assert failed: bad input",
        ),
    ] {
        let src = source(decls);
        let errors = parse_checked(&src).unwrap_err();
        let d = errors
            .iter()
            .find(|d| d.code == Code::InvalidConst && d.message == message)
            .unwrap_or_else(|| panic!("{errors:?}"));
        assert!(src[d.span.start..d.span.end].contains("assert"), "{d:?}");
    }
}

#[test]
fn condition_types_checked_in_all_contexts() {
    for ty in ["u32", "i32", "u64", "i64", "u8", "i8", "u16", "i16"] {
        invalid(
            &format!("const V: {ty} = 1\nconst assert V"),
            "condition requires bool or word",
        );
        for body in [
            "assert n",
            "if false { assert n }",
            "match 1 { 0 => { assert n }, _ => {} }",
        ] {
            let f = format!("const fn f(n: {ty}) -> word {{ {body}; 1 }}");
            invalid(&f, "condition requires bool or word");
            invalid(
                &format!("{f}\nconst A = f(1)"),
                "condition requires bool or word",
            );
        }
    }
    for (decl, value) in [
        ("const V: [u32; 2] = [1, 2]", "V"),
        ("struct S { x: u32 }\nconst V: S = S { x: 1 }", "V"),
        ("", "b\"bytes\""),
    ] {
        invalid(
            &format!("{decl}\nconst assert {value}"),
            "condition requires bool or word",
        );
        invalid(
            &format!("{decl}\nconst fn f() -> word {{ if false {{ assert {value} }}; 1 }}"),
            "condition requires bool or word",
        );
    }
}

#[test]
fn assertion_is_not_a_return_and_legacy_is_unchanged() {
    invalid("const fn f() -> word { assert true }", "without returning");
    assert!(parse_checked("const assert 1\nprocedure main\nskip").is_err());
    assert!(parse_checked("const A = 1\nx\nprocedure main\nx += A").is_ok());
}

#[test]
fn imports_are_checked_and_namespaced() {
    let dir = std::env::temp_dir().join(format!("recant-const-assert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let library = dir.join("library.rc");
    let src = "edition \"2027\"\nimport \"library.rc\" as lib\nconst assert lib::N == lib::size(), \"imported\"\nfn main() {}\n";
    for assertion in ["N == size()", "false, \"library invariant\""] {
        std::fs::write(&library, format!("edition \"2027\"\nconst assert {assertion}\nconst assert len(items) == N\nconst N = 4\nitems: [u32; N]\nconst fn size() -> u32 {{ assert true; 4 }}\n")).unwrap();
        let result = recant_syntax::parse_file_checked(&dir.join("main.rc"), src);
        if assertion.starts_with("false") {
            let errors = result.unwrap_err();
            assert!(
                errors.iter().any(
                    |d| d.message.contains("const assert failed: library invariant")
                        && d.message.contains("library.rc")
                ),
                "{errors:?}"
            );
        } else {
            assert_eq!(
                result.unwrap().unspanned(),
                parse_checked(&source("")).unwrap().unspanned()
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
