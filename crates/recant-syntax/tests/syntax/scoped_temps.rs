use recant_ast::diag::Code;
use recant_syntax::parse_checked;

#[test]
fn duplicate_procedure_declaration_keeps_first_arity() {
    let matching_first = "x\n\
                          procedure p(u)\n  u += 1\n\
                          procedure p\n  x += 1\n\
                          procedure main\n  call p(x)";
    let ds = parse_checked(matching_first).expect_err("duplicate procedure refused");
    let codes: Vec<Code> = ds.iter().map(|d| d.code).collect();
    assert_eq!(codes, [Code::Duplicate], "{ds:?}");

    let matching_second = "x\n\
                           procedure p(u)\n  u += 1\n\
                           procedure p\n  x += 1\n\
                           procedure main\n  call p";
    let ds = parse_checked(matching_second).expect_err("duplicate + wrong arity refused");
    let codes: Vec<Code> = ds.iter().map(|d| d.code).collect();
    assert_eq!(codes, [Code::Duplicate, Code::WrongArity], "{ds:?}");
    assert!(
        ds[1].message.contains("takes 1 argument, found none"),
        "{ds:?}"
    );
}

#[test]
fn fresh_temp_matches_linear_scan_across_many_same_stem_locals_and_params() {
    let mut src = String::from("a t_2 t_15 t_40\nprocedure p(t_5)\n");
    for _ in 0..10 {
        src.push_str("  local t = 1 do t_5 += t delocal t = 1;\n");
    }
    src.push_str("  skip\nprocedure main\n");
    for _ in 0..60 {
        src.push_str("  local t = 1 do a += t delocal t = 1;\n");
    }
    src.push_str("  call p(a)\n");

    let p = parse_checked(&src).expect("valid many-local program");
    let got: Vec<&str> = p.vars.iter().map(|v| v.text.as_str()).collect();

    let mut expected: Vec<String> = vec![
        "a".to_string(),
        "t_2".to_string(),
        "t_15".to_string(),
        "t_40".to_string(),
    ];
    let mut taken: std::collections::HashSet<String> = expected.iter().cloned().collect();
    let mut alloc = |param: Option<&str>| {
        let mut k = 0usize;
        let mut slot = "t".to_string();
        while taken.contains(&slot) || param == Some(slot.as_str()) {
            k += 1;
            slot = format!("t_{k}");
        }
        taken.insert(slot.clone());
        expected.push(slot);
    };
    for _ in 0..10 {
        alloc(Some("t_5"));
    }
    for _ in 0..60 {
        alloc(None);
    }
    let expected_refs: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(got, expected_refs);
}
