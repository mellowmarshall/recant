#![doc = "Scalar pattern acceptance and law diagnostics."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn program(decls: &str, target: &str, arms: &str) -> String {
    format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{ match {target} {{ {arms} }} }}")
}

fn accepts(src: &str) {
    parse_checked(src).unwrap_or_else(|errors| panic!("{src}\n{errors:?}"));
}

fn refuses(src: &str, codes: &[Code]) {
    let errors = parse_checked(src).expect_err(src);
    assert!(
        errors.iter().any(|e| codes.contains(&e.code)),
        "{src}\n{errors:?}"
    );
}

#[test]
fn scalar_match_domains_constants_ranges_and_places() {
    for (ty, arms) in [
        ("bool", "0 => {}, 1 => {}"),
        ("u8", "0..=u8::MAX => {}"),
        ("i8", "-128..=127 => {}"),
        ("u16", "u16::MIN..=u16::MAX => {}"),
        ("i16", "i16::MIN..=i16::MAX => {}"),
        ("u32", "0..=u32::MAX => {}"),
        ("i32", "i32::MIN..=i32::MAX => {}"),
        ("u64", "0..=u64::MAX => {}"),
        ("i64", "-9223372036854775808..=i64::MAX => {}"),
    ] {
        accepts(&program(&format!("x: {ty}"), "x", arms));
        accepts(&format!(
            "edition \"2027\"\nfn dispatch(x: &{ty}) {{ match x {{ {arms} }} }}\nfn main() {{}}"
        ));
        accepts(&format!(
            "edition \"2027\"\nfn dispatch(x: &mut {ty}) {{ match x {{ {arms} }} }}\nfn main() {{}}"
        ));
    }
    for (decls, target, arms) in [
        (
            "const K = 1\nconst L: u32 = 2\nx: u32",
            "x",
            "K | L => {}, 0x10..0x20 => {}, 'a'..='z' => {}, _ => {}",
        ),
        ("struct P { kind: u8 }\np: P", "p.kind", "0..=255 => {}"),
        (
            "ops: [u64; 2]\ni: u32",
            "ops[i]",
            "0x1_0000_0000..=0x1_0000_000f => {}, _ => {}",
        ),
        (
            "mat: [[i64; 3]; 2]\nr: u32\nc: u32",
            "mat[r][c]",
            "i64::MIN..=-1 => {}, 0..=i64::MAX => {}",
        ),
        (
            "struct P { ops: [u8; 2] }\np: P\ni: u32",
            "p.ops[i]",
            "0..=255 => {}",
        ),
    ] {
        accepts(&program(decls, target, arms));
    }
    accepts(
        "edition \"2027\"\nstruct P { x: u32 }\np: P\nimpl P { const LIMIT = 1 fn classify(&self) { match self.x { Self::LIMIT => {}, _ => {} } } }\nfn main() { match p.x { P::LIMIT => {}, _ => {} } }",
    );
    accepts(
        "edition \"2027\"\nfn main() { local x: u8 = 2 { match x { 0..=255 => {} } } delocal x = 2; local ops: [u64; 2] { match ops[1] { 1 => {}, _ => {} } } delocal ops }",
    );
    for borrow in ["&", "&mut "] {
        accepts(&format!(
            "edition \"2027\"\nfn f(ops: {borrow}[u64; 2], i: &u32) {{ match ops[i] {{ 0 => {{}}, _ => {{}} }} }}\nfn main() {{}}"
        ));
    }
}

#[test]
fn scalar_match_refuses_invalid_patterns() {
    for arms in [
        "1 => {}, 1 => {}, _ => {}",
        "1 | 1 => {}, _ => {}",
        "1..=5 | 3..=7 => {}, _ => {}",
        "1..=5 => {}, 5..=8 => {}, _ => {}",
        "5..5 => {}, _ => {}",
        "6..5 => {}, _ => {}",
        "5..=3 => {}, _ => {}",
        "_ => {}, 1 => {}",
        "1 => {}",
        "_ | 1 => {}",
        "NOPE => {}, _ => {}",
        "E::A => {}, _ => {}",
    ] {
        refuses(
            &program("enum E { A }\nx: u32", "x", arms),
            &[Code::MatchPattern],
        );
    }
    for (decls, arms) in [
        ("x: u32", "-1 => {}, _ => {}"),
        ("x: u8", "256 => {}, _ => {}"),
        ("x: bool", "2 => {}, _ => {}"),
        ("const K: i32 = 1\nx: u32", "K => {}, _ => {}"),
        ("x: i64", "9223372036854775808 => {}, _ => {}"),
        ("x: i8", "-129 => {}, _ => {}"),
        ("enum E { A }\nx: E", "1 => {}, _ => {}"),
        ("x: [u32; 2]", "_ => {}"),
        ("struct S { a: u32 }\nx: S", "_ => {}"),
    ] {
        refuses(&program(decls, "x", arms), &[Code::MatchPattern]);
    }
    refuses(
        &program("ops: [u32; 2]", "ops[0].bogus", "_ => {}"),
        &[Code::MatchPattern],
    );
    refuses(
        "edition \"2026\"\nu32 x\nprocedure main match x { _ => { skip } }",
        &[Code::MatchPattern],
    );
    refuses(
        "u32 x\nprocedure main match x { _ => { skip } }",
        &[Code::MatchPattern],
    );
}

#[test]
fn scalar_match_enforces_l2_and_l8() {
    for ty in ["u32", "u64", "i64"] {
        for arms in [
            "_ => { x += 1 }",
            "0 => {}, _ => { x += 1 }",
            "0 => { x += 1 }, _ => {}",
        ] {
            refuses(
                &program(&format!("x: {ty}"), "x", arms),
                &[Code::IfConditionWrite],
            );
        }
        refuses(
            &program(&format!("secret x: {ty}"), "x", "_ => {}"),
            &[Code::SecretControl],
        );
    }
    for (target, body) in [
        ("ops[i]", "ops[0] += 1"),
        ("ops[i]", "i += 1"),
        ("mat[i][j]", "j += 1"),
        ("mat[i][j]", "mat[0][0] += 1"),
    ] {
        refuses(
            &program(
                "ops: [u32; 2]\nmat: [[u32; 2]; 2]\ni: u32\nj: u32",
                target,
                &format!("_ => {{ {body} }}"),
            ),
            &[Code::BorrowConflict, Code::SelfUpdate],
        );
    }
    refuses(
        &program("secret ops: [u32; 2]", "ops[0]", "_ => {}"),
        &[Code::SecretControl],
    );
    refuses(
        &program("ops: [u32; 2]\nsecret i: u32", "ops[i]", "_ => {}"),
        &[Code::SecretAddress],
    );
}
