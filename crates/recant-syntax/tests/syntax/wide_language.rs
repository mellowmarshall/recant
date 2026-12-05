use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn refuse(source: &str, code: Code) {
    let ds = parse_checked(source).expect_err("program must be refused");
    assert!(ds.iter().any(|d| d.code == code), "{source}\n{ds:?}");
}

#[test]
fn invalid_byte_literals_indices_and_lengths_name_the_source_error() {
    for literal in ["''", "'ab'", "'é'", r"'\x0'", r"'\q'", "b\"é\"", "b\"\\q\""] {
        refuse(
            &format!("const X = {literal}\nprocedure main skip"),
            Code::Syntax,
        );
    }
    for literal in ["b\"a\"[1]", "b\"\"[0]", "len(8)", "b\"a\"[x]"] {
        let expected = if literal == "len(8)" {
            Code::Syntax
        } else {
            Code::InvalidConst
        };
        refuse(&format!("x\nprocedure main x += {literal}"), expected);
    }
    refuse(
        "array u8 a[1]\nprocedure main a ^= b\"AB\"",
        Code::ArraySize,
    );
    let source = r#"
const DATA = b"\0\n\r\t\\\"\xFF"
const LAST = DATA[len(DATA) - 1]
u8 v
procedure main
  v ^= LAST;
  v ^= '\'';
  v ^= '\xFF';
  for i = 'a' to 'b' do v ^= '\n' rof
"#;
    parse_checked(source).unwrap();
}

#[test]
fn match_checks_exhaustiveness_bindings_and_mutation() {
    for (decl, stmt, code) in [
        ("enum E {}", "skip", Code::EnumDefinition),
        ("enum E { A, A }", "skip", Code::Duplicate),
        (
            "enum E { A, B(u32) }\nenum E e",
            "match e { E::A => { skip } }",
            Code::MatchPattern,
        ),
        (
            "enum E { A }\nenum E e",
            "match e { E::B => { skip } }",
            Code::UnknownField,
        ),
        (
            "enum E { A }\nenum E e",
            "match e { E::A => { skip }, E::A => { skip } }",
            Code::MatchPattern,
        ),
        (
            "enum E { A }\nenum E e",
            "match e { _ => { skip }, E::A => { skip } }",
            Code::MatchPattern,
        ),
        (
            "enum E { A(u32) }\nenum E e",
            "match e { E::A => { skip } }",
            Code::MatchPattern,
        ),
        (
            "enum E { A { u32 f } }\nenum E e",
            "match e { E::A { g } => { skip } }",
            Code::MatchPattern,
        ),
        (
            "enum E { A }\nsecret enum E e",
            "match e { E::A => { skip } }",
            Code::SecretControl,
        ),
        (
            "enum E { A }\nenum E e",
            "match e { E::A => { e.tag ^= 1 } }",
            Code::IfConditionWrite,
        ),
        (
            "enum E { A(u32) }\nenum E e",
            "e.p0 ^= 1",
            Code::UnknownField,
        ),
        ("enum Missing e", "skip", Code::UnknownStruct),
    ] {
        refuse(&format!("{decl}\nprocedure main {stmt}"), code);
    }
    let source = r#"
enum E { A(u64) }
enum E e
procedure add(u64 x) x += 1
procedure step(enum E state)
  match state { E::A(value) => { call add(value) } }
procedure main
  call step(e)
"#;
    parse_checked(source).unwrap();
}

#[test]
fn wide_rejects_implicit_conversion_aliasing_secret_flows_and_io() {
    for (source, code) in [
        ("u64 x u32 y\nprocedure main x += y", Code::TypeMismatch),
        ("u64 x u32 y\nprocedure main y ^= x", Code::TypeMismatch),
        ("u64 x i64 y\nprocedure main x ^= y", Code::TypeMismatch),
        ("u64 x\nprocedure main x -= x & 1", Code::SelfUpdate),
        (
            "u64 x\nprocedure set(u64 a, u64 b) a += b\nprocedure main call set(x, x)",
            Code::AliasedArgument,
        ),
        (
            "secret u64 x u64 y\nprocedure main y ^= x",
            Code::SecretFlow,
        ),
        (
            "secret u64 x u64 y\nprocedure main y rotl= x",
            Code::SecretOperation,
        ),
        (
            "struct X { secret u64 v }\nstruct X x\nu64 y\nprocedure main y ^= x.v",
            Code::SecretFlow,
        ),
        ("u64 x\nprocedure main in_exch x", Code::TypeMismatch),
        ("u64 x\nprocedure main out_commit x", Code::TypeMismatch),
    ] {
        refuse(source, code);
    }
}
