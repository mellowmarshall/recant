#![doc = "I/O horizon syntax, formatting and source checks."]

use recant_ast::diag::Code;

use recant_syntax::parse;

use recant_syntax::print::print;

#[test]
fn io_horizons_parse_and_print_specialized_struct_fields() {
    let source = "struct Word { u32 value }\nstruct Word w\n\
                  procedure transfer(struct Word s)\n  in_exch s.value;\n  in_end s.value;\n  out_commit s.value\n\
                  procedure main\n  call transfer(w)\n";
    let program = parse(source).unwrap();
    let printed = print(&program);
    assert!(printed.contains("in_exch w__value"), "{printed}");
    assert!(printed.contains("in_end w__value"), "{printed}");
    assert!(printed.contains("out_commit w__value"), "{printed}");
    parse(&printed).unwrap();
    assert!(recant_ast::lower::lower(&program).is_err());
}

#[test]
fn io_horizons_check_secrecy_types_and_reversible_setups() {
    for (source, code) in [
        (
            "secret x\nprocedure main\n out_commit x\n",
            Code::SecretFlow,
        ),
        (
            "struct S { secret u32 x }\nstruct S s\nprocedure main\n out_commit s.x\n",
            Code::SecretFlow,
        ),
        ("u8 x\nprocedure main\n in_exch x\n", Code::TypeMismatch),
        ("u64 x\nprocedure main\n in_end x\n", Code::TypeMismatch),
        ("procedure main\n in_end missing\n", Code::Undeclared),
        (
            "x\nprocedure main\n with in_end x do skip end\n",
            Code::WithUncompute,
        ),
        ("procedure main\n in_exch missing\n", Code::Undeclared),
        ("procedure main\n out_commit missing\n", Code::Undeclared),
        (
            "x\nprocedure main\n with in_exch x do skip end\n",
            Code::WithUncompute,
        ),
        (
            "x\nprocedure main\n with out_commit x do skip end\n",
            Code::WithUncompute,
        ),
        (
            "x\nprocedure publish\n out_commit x\nprocedure main\n with call publish do skip end\n",
            Code::WithUncompute,
        ),
    ] {
        let errors = parse(source)
            .and_then(|p| recant_ast::check::check(&p).map(|_| ()))
            .expect_err(source);
        assert!(errors.iter().any(|d| d.code == code), "{source} {errors:?}");
    }
    parse("secret x\ny\nprocedure main\n y ^= declassify(x);\n out_commit y\n").unwrap();
    parse("procedure main\n for i = 0 to 1 do out_commit i rof\n").unwrap();
    parse("bool b\nu8 c\nprocedure main\n in_end b;\n in_end c\n").unwrap();
}
