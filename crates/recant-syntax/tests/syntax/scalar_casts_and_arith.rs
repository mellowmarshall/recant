#![doc = "Explicit scalar casts, extended reversible arithmetic, and 64-bit shift folding."]

use recant_ast::ast::{ExprKind, StmtKind};
use recant_ast::diag::Code;
use recant_syntax::print::print;
use recant_syntax::{parse, parse_checked};

fn program(body: &str) -> String {
    format!("edition \"2027\"; x: i32; a: u32; b: u32; out: u32; fn main() {{ {body} }}")
}

const AMOUNTS: [(&str, u32); 12] = [
    ("64 - A", 45),
    ("A + B", 32),
    ("32 + A", 51),
    ("A - A", 0),
    ("64 - 0", 64),
    ("A * 2", 38),
    ("A & 63", 19),
    ("(A + B) - 1", 31),
    ("A + B + 1", 33),
    ("B / B", 1),
    ("(64 - A) + A - 1", 63),
    ("A * B / B + 46", 65),
];

const SHIFTS: [(&str, &str); 3] = [("u64", "<<"), ("u64", ">>"), ("i64", ">>$")];

fn source(ty: &str, op: &str, amount: &str) -> String {
    format!(
        "edition \"2027\"\na: {ty}\nout: {ty}\nfn f<const A: u32, const B: u32>(x: &{ty}, y: &mut {ty}) {{ y ^= x {op} ({amount}) }}\nfn main() {{ cant f::<19, 13>(&a, &mut out) }}\n"
    )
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

#[test]
fn compound_constant_amounts_lower_as_their_literal() {
    for (ty, op) in SHIFTS {
        for (amount, value) in AMOUNTS {
            let text = source(ty, op, amount);
            let tree = parse_checked(&text).unwrap_or_else(|d| panic!("{text}\n{d:?}"));
            let literal = parse_checked(&source(ty, op, &value.to_string())).unwrap();
            assert_eq!(tree.unspanned(), literal.unspanned(), "{text}");
            assert_eq!(print(&tree), print(&literal), "{text}");
        }
    }
}

#[test]
fn compound_constant_amounts_print_stably() {
    for (ty, op) in SHIFTS {
        for (amount, _) in AMOUNTS {
            let text = source(ty, op, amount);
            let tree = parse_checked(&text).unwrap();
            let printed = print(&tree);
            let again = parse(&printed).unwrap_or_else(|d| panic!("{printed}\n{d:?}"));
            assert_eq!(print(&again), printed, "{text}");
            assert_eq!(tree.unspanned(), again.unspanned(), "{text}");
        }
    }
}

#[test]
fn runtime_amounts_keep_the_variable_shift_network() {
    for (ty, op) in SHIFTS {
        let text = format!(
            "edition \"2027\"\na: {ty}\nn: u32\nout: {ty}\nfn main() {{ out ^= a {op} (n + 1) }}\n"
        );
        let tree = parse_checked(&text).unwrap();
        let printed = print(&tree);
        assert!(printed.contains("n + 1 & 31"), "{printed}");
        assert_eq!(print(&parse(&printed).unwrap()), printed, "{text}");
    }
}
