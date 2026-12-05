#![doc = "Expression and scope checks for reversible arithmetic."]

use recant_ast::ast::{ExprKind, StmtKind};

use recant_ast::diag::Code;

use recant_syntax::parse;

#[test]
fn constants_follow_arithmetic_precedence_and_trap_on_invalid_division() {
    let p = parse("const C = (60 / 3 % 7) << (1 + 2)\nout\nprocedure main\n out ^= C").unwrap();
    let StmtKind::Update { e, .. } = &p.procs[0].body[0].kind else {
        panic!()
    };
    assert_eq!(e.kind, ExprKind::Lit(48));
    for expression in ["1 / 0", "1 %$ 0", "0x80000000 /$ -1", "0x80000000 %$ -1"] {
        let src = format!("const D = {expression}\nout\nprocedure main\n out ^= D");
        assert_eq!(
            parse(&src).unwrap_err()[0].code,
            Code::InvalidConst,
            "{src}"
        );
    }
}

#[test]
fn mutable_if_pebbles_only_where_the_setup_can_uncompute_it() {
    for source in [
        "a out\nprocedure main\n with if a then a += 1 fi do out ^= a end",
        "a out\nprocedure main\n with if a then out += 1 fi do skip end",
        "u32 a\nu32 out\nprocedure f(u32 n)\n n += 1\nprocedure main\n with if a != 0 then call f(a) fi do out ^= a end",
    ] {
        let p = parse(source).unwrap();
        let tokens = p
            .vars
            .iter()
            .filter(|name| name.text.starts_with("$branch"))
            .count();
        assert_eq!(
            tokens,
            usize::from(!source.contains("out += 1")),
            "{source}"
        );
    }
    for (source, expected) in [
        (
            "a\nprocedure main\n if a then a += 1 fi",
            Code::IfConditionWrite,
        ),
        (
            "a\nprocedure main\n with if a then a += 1 fi do a += 1 end",
            Code::WithUncompute,
        ),
        (
            "secret u32 a\nprocedure main\n with if a then a += 1 fi do skip end",
            Code::SecretControl,
        ),
    ] {
        let errors = parse(source).unwrap_err();
        assert!(errors.iter().any(|d| d.code == expected), "{errors:?}");
    }
}

#[test]
fn extended_expression_types_follow_the_existing_signed_conventions() {
    for (decl, expression) in [
        ("i32 a\ni32 b\ni32 out", "a >> b"),
        ("i32 a\ni32 b\ni32 out", "a / b"),
        ("u32 a\nu32 b\nu32 out", "a %$ b"),
        ("u32 a\nbool b\nu32 out", "a << b"),
    ] {
        let src = format!("{decl}\nprocedure main\n out ^= {expression}");
        assert_eq!(
            parse(&src).unwrap_err()[0].code,
            Code::TypeMismatch,
            "{src}"
        );
    }
    parse("i32 a\ni32 b\ni32 out\nprocedure main\n out += (a /$ b) >>$ b").unwrap();
    for ok in [
        "u32 mask\nu32 n\nu32 out\nprocedure main\n out ^= mask & (1 << n)",
        "u32 n\nu32 out\nprocedure main\n out ^= 1 << n",
        "u32 n\nu32 out\nprocedure main\n out ^= 1 >> n",
        "i32 n\ni32 out\nprocedure main\n out ^= -1 >>$ n",
        "u32 out\nprocedure main\n out ^= 1 / 0",
        "i32 out\nprocedure main\n out ^= -2147483648 /$ -1",
    ] {
        parse(ok).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
    }
    for bad in [
        "u32 n\nu32 out\nprocedure main\n out ^= -1 >>$ n",
        "i32 n\ni32 out\nprocedure main\n out ^= 1 >> n",
        "i32 out\nprocedure main\n out ^= 1 / 0",
        "u32 out\nprocedure main\n out ^= -2147483648 /$ -1",
        "u32 n\nbool out\nprocedure main\n out ^= 1 << n",
    ] {
        let errs = parse(bad).unwrap_err();
        assert_eq!(errs[0].code, Code::TypeMismatch, "{bad}: {errs:?}");
    }
}

#[test]
fn printing_pebbled_code_chooses_a_fresh_public_spelling() {
    let p = parse(
        "a _branch_token0\nprocedure main\n with if a then a += 1 fi do _branch_token0 ^= a end",
    )
    .unwrap();
    let printed = recant_syntax::print::print(&p);
    assert!(printed.contains("_branch_token1"), "{printed}");
    let expanded = parse(&printed).unwrap();
    assert_eq!(recant_syntax::print::print(&expanded), printed);
}
