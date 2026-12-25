use super::{
    ARRAY_LOGIC, DMUL_HEAD, EXACT_LOGIC, MUL_WIDTHS, Script, Sort, abstract_products, div,
    dmul_exact, mul, mul_decl, mul_exact,
};

fn reference_abstract_products(query: &str) -> Option<String> {
    let divides = query.contains(crate::rmir_div::MARK);
    if !query.contains("(mul") && !query.contains(DMUL_HEAD) && !divides {
        return None;
    }
    let mut q = query
        .replace(EXACT_LOGIC, "(set-logic QF_UFBV)")
        .replace(ARRAY_LOGIC, "(set-logic QF_AUFBV)");
    for w in MUL_WIDTHS {
        q = q.replace(&mul_exact(w), &mul_decl(w));
    }
    if q.contains("(mul128 ") {
        q = q.replace(&mul_exact(128), &mul_decl(128));
    }
    if q.contains(DMUL_HEAD) {
        let lines: Vec<String> = q
            .lines()
            .map(|l| match l.starts_with(DMUL_HEAD) {
                true => "(declare-fun dmul ((_ BitVec 128)) (_ BitVec 128))".to_string(),
                false => l.to_string(),
            })
            .collect();
        q = lines.join("\n") + "\n";
    }
    if divides {
        q = div::abstract_divisions(&q);
    }
    Some(q)
}

#[test]
fn declare_fun_deduplicates_and_updates_logic() {
    let mut s = Script::new();
    let f = "(declare-fun f ((_ BitVec 32)) (_ BitVec 32))";
    let g = "(declare-fun g ((_ BitVec 8)) (_ BitVec 8))";
    s.declare_fun(f);
    s.declare_fun(f);
    s.declare_fun(g);
    s.declare_fun(f);
    assert!(s.text().starts_with("(set-logic QF_UFBV)\n"));
    assert_eq!(s.text().matches(f).count(), 1);
    assert_eq!(s.text().matches(g).count(), 1);

    let mut cloned = s.clone();
    cloned.declare_fun(f);
    cloned.declare_fun(g);
    let h = "(declare-fun h ((_ BitVec 16)) (_ BitVec 16))";
    cloned.declare_fun(h);
    assert_eq!(cloned.text().matches(f).count(), 1);
    assert_eq!(cloned.text().matches(g).count(), 1);
    assert_eq!(cloned.text().matches(h).count(), 1);

    cloned.declare("m", Sort::Mem);
    assert!(cloned.text().starts_with("(set-logic QF_AUFBV)\n"));

    let mut arr = Script::new();
    arr.declare("m", Sort::Mem);
    assert!(arr.text().starts_with("(set-logic QF_ABV)\n"));
    arr.declare_fun(f);
    arr.declare_fun(f);
    assert!(arr.text().starts_with("(set-logic QF_AUFBV)\n"));
    assert_eq!(arr.text().matches(f).count(), 1);

    let mut from_raw = Script::new();
    let r = "(declare-fun r ((_ BitVec 32)) (_ BitVec 32))";
    from_raw.raw(&format!("; note\n{r}\n"));
    from_raw.declare_fun(r);
    assert_eq!(from_raw.text().matches(r).count(), 1);
}

#[test]
fn sort_display_and_mul_consts_match_constructors() {
    let mem = "(Array (_ BitVec 32) (_ BitVec 32))";
    assert_eq!(Sort::Bool.to_string(), "Bool");
    assert_eq!(Sort::Bv(32).to_string(), "(_ BitVec 32)");
    assert_eq!(Sort::Mem.to_string(), mem);
    assert_eq!(Sort::Flags.to_string(), "(Array (_ BitVec 32) Bool)");
    for (w, (exact, decl)) in MUL_WIDTHS.into_iter().zip(super::MUL_REWRITES) {
        assert_eq!(exact, mul_exact(w));
        assert_eq!(decl, mul_decl(w));
    }
    assert_eq!(super::MUL128_REWRITE.0, mul_exact(128));
    assert_eq!(super::MUL128_REWRITE.1, mul_decl(128));
}

#[test]
fn abstract_products_matches_reference_nine_pass_rewrite() {
    let mut no_prod = Script::new();
    let x = no_prod.declare("x", Sort::Bv(32));
    no_prod.assert(&format!("(= {x} {x})"));

    let mut exact = Script::new();
    let a = exact.declare("a", Sort::Bv(32));
    let b = exact.declare("b", Sort::Bv(32));
    exact.assert(&format!("(= {} {a})", mul(32, &a, &b)));

    let mut array = Script::new();
    array.declare("mem", Sort::Mem);
    let c = array.declare("c", Sort::Bv(64));
    let d = array.declare("d", Sort::Bv(64));
    array.assert(&format!("(= {} {c})", mul(64, &c, &d)));

    let mut multi_width = Script::new();
    for w in MUL_WIDTHS {
        let lhs = multi_width.declare(&format!("u{w}"), Sort::Bv(w));
        let rhs = multi_width.declare(&format!("v{w}"), Sort::Bv(w));
        multi_width.assert(&format!("(= {} {lhs})", mul(w, &lhs, &rhs)));
    }
    multi_width.raw(&mul_exact(128));
    let w128a = multi_width.declare("w128a", Sort::Bv(128));
    let w128b = multi_width.declare("w128b", Sort::Bv(128));
    multi_width.assert(&format!("(= (mul128 {w128a} {w128b}) {w128a})"));

    let mut unused_mul128 = Script::new();
    unused_mul128.raw(&mul_exact(128));
    let p = unused_mul128.declare("p", Sort::Bv(16));
    unused_mul128.assert(&format!("(= {} {p})", mul(16, &p, &p)));

    let mut dmul_q = Script::new();
    dmul_q.raw(&dmul_exact(17));
    let z = dmul_q.declare("z", Sort::Bv(128));
    dmul_q.assert(&format!("(= (dmul {z}) {z})"));

    let multi_section = format!(
        "{}(check-sat)\n(reset)\n{}{}(check-sat)\n",
        exact.text(),
        array.text(),
        dmul_q.text()
    );

    let mul32 = mul_exact(32);
    let custom_def = "(define-fun mul32 () (_ BitVec 32) (_ bv0 32))\n";
    let custom_use = "(assert (= (mul32 a b) a))\n";
    let custom_mul = format!("{EXACT_LOGIC}\n{mul32}\n{custom_def}{custom_use}");

    let no_trailing_nl = exact.text().trim_end_matches('\n').to_string();
    let dmul_no_trailing_nl = dmul_q.text().trim_end_matches('\n').to_string();

    let mark = crate::rmir_div::MARK;
    let div_decls = "(declare-const x (_ BitVec 32))\n(declare-const y (_ BitVec 32))\n";
    let div_assert = "(assert (= (bvudiv x y) (bvurem x y)))\n(check-sat)\n";
    let div_q = format!("{EXACT_LOGIC}\n{mark}\n{mul32}\n{div_decls}{div_assert}");

    let use32 = "(assert (= (mul32 a b) a))";
    let crlf_exact = format!("{EXACT_LOGIC}\r\n{mul32}\r\n{use32}\r\n");
    let dmul17 = dmul_exact(17);
    let crlf_dmul = format!("{ARRAY_LOGIC}\r\n{dmul17}\r\n(assert (= (dmul z) z))\r\n");
    let mul128 = mul_exact(128);
    let mid_a = format!("{EXACT_LOGIC} {mul32}\n  {ARRAY_LOGIC}\n");
    let mid_b = format!("{EXACT_LOGIC} ; note\n; {EXACT_LOGIC}\n");
    let mid_c = format!("{mul128} ; def\n(assert (= (mul128 a b) a))\n");
    let midline_cmds = format!("{mid_a}{mid_b}{mid_c}");
    let custom_head = custom_def.trim_end();
    let midline_unused128 = format!("{mul128} ; def\n{custom_head} {EXACT_LOGIC}\n{use32}\n");
    let eof_cr_dmul = format!("{EXACT_LOGIC}\n{dmul17}\n(assert (= (dmul z) z))\r");
    let eof_cr_on_dmul = format!("{EXACT_LOGIC}\n{dmul17}\r");
    let eof_cr_logic = format!("{mul32}\n{custom_use}{EXACT_LOGIC}\r");

    let cases: [(&str, &str); 19] = [
        ("non-matching", no_prod.text()),
        ("empty", ""),
        ("exact-logic", exact.text()),
        ("array-logic", array.text()),
        ("multi-width-and-mul128", multi_width.text()),
        ("unused-mul128", unused_mul128.text()),
        ("dmul", dmul_q.text()),
        ("multi-section", &multi_section),
        ("custom-mul-def", &custom_mul),
        ("no-trailing-nl", &no_trailing_nl),
        ("dmul-no-trailing-nl", &dmul_no_trailing_nl),
        ("div-marked", &div_q),
        ("crlf-exact", &crlf_exact),
        ("crlf-dmul", &crlf_dmul),
        ("midline-cmds", &midline_cmds),
        ("midline-unused-mul128", &midline_unused128),
        ("eof-cr-dmul", &eof_cr_dmul),
        ("eof-cr-on-dmul", &eof_cr_on_dmul),
        ("eof-cr-logic", &eof_cr_logic),
    ];
    for (name, query) in cases {
        assert_eq!(
            abstract_products(query),
            reference_abstract_products(query),
            "case {name}"
        );
    }
    assert!(abstract_products(no_prod.text()).is_none());
    assert!(abstract_products("").is_none());
}
