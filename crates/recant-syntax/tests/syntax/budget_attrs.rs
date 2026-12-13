//! `#[budget(CLASS <= N, ...)]` (#1104, Law L5) on the real examples
//! `scoped/chacha_qr_proc.rc`, `scoped/ekf_1d_q16.rc` and
//! `scoped/with_feistel.rc`: the reader resolves each limit (a number or a
//! declared `const`) on `Contracted::budgets`, at its exact span; several
//! attributes on one procedure add up in source order, beside `deny`, and
//! across an `import`; the attribute is erased (the program, its print and
//! its core terms are those of the source without it). An unknown class,
//! a limit that is not a const word and an attribute that is neither of
//! the two forms are diagnostics at the exact place.

use recant_ast::contracts::BUDGET_CLASSES;

use recant_syntax::attrs::BUDGET_FORM;

use recant_syntax::attrs::DENY_LOSS;

use recant_ast::contracts::ProcBudget;
use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_ast::span::Lines;
use recant_syntax::contracts;
use recant_syntax::print::print;
use recant_syntax::{parse, parse_checked};

fn example(rel: &str) -> String {
    let path = format!(
        "{}/../../spec/lang/examples/scoped/{rel}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).expect(rel)
}

/// `src` with each `#[budget(...)]` line blank: the same line numbers.
fn stripped(src: &str) -> String {
    let lines: Vec<&str> = (src.lines())
        .map(|l| match l.starts_with("#[budget(") {
            true => "",
            false => l,
        })
        .collect();
    lines.join("\n") + "\n"
}

/// Each budget as `proc: class<=n, ...`, with the limits' texts.
fn shown(src: &str, bs: &[ProcBudget]) -> Vec<String> {
    (bs.iter())
        .map(|b| {
            let ls: Vec<String> = (b.limits.iter())
                .map(|l| {
                    let text = &src[l.span.start..l.span.end];
                    format!("{}<={} `{text}`", l.class, l.limit)
                })
                .collect();
            format!("{}: {}", b.proc.text, ls.join(", "))
        })
        .collect()
}

#[test]
fn the_classes_are_the_cost_inference_classes() {
    assert_eq!(
        BUDGET_CLASSES,
        [
            "data",
            "erased_bits",
            "fanouts",
            "parks",
            "memory",
            "control",
            "io"
        ]
    );
}

#[test]
fn the_examples_budgets_are_read_at_their_limits() {
    let cases: [(&str, &[&str]); 3] = [
        (
            "chacha_qr_proc.rc",
            &[
                "qr: erased_bits<=0 `erased_bits <= 0`, data<=12 `data <= 12`, control<=1 `control <= 1`",
                "main: erased_bits<=0 `erased_bits <= 0`, data<=37 `data <= 37`, memory<=0 `memory <= 0`",
            ],
        ),
        (
            "ekf_1d_q16.rc",
            &[
                "kf_estimate: erased_bits<=0 `erased_bits <= 0`, data<=4 `data <= 4`",
                "kf_variance: erased_bits<=0 `erased_bits <= 0`, data<=5 `data <= 5`",
                "ekf_step: erased_bits<=0 `erased_bits <= 0`, data<=12 `data <= STEPS`, control<=17 `control <= 17`",
                "main: erased_bits<=0 `erased_bits <= 0`, memory<=120 `memory <= 120`",
            ],
        ),
        (
            "with_feistel.rc",
            &[
                "round: erased_bits<=0 `erased_bits <= 0`, data<=38 `data <= 38`, control<=45 `control <= 45`",
                "encrypt: erased_bits<=0 `erased_bits <= 0`, parks<=0 `parks <= 0`, memory<=8 `memory <= 8`",
                "main: data<=173 `data <= 173`",
            ],
        ),
    ];
    for (rel, want) in cases {
        let src = example(rel);
        let c = contracts::parse(&src).unwrap_or_else(|d| panic!("{rel}: {d:?}"));
        assert_eq!(shown(&src, &c.budgets), want, "{rel}");
        for b in &c.budgets {
            assert_eq!(&src[b.proc.span.start..b.proc.span.end], b.proc.text);
            // the attribute is on the line before its procedure
            let attr = Lines::new(&src).pos(b.limits[0].span.start).line;
            assert_eq!(Lines::new(&src).pos(b.proc.span.start).line, attr + 1);
        }
        assert!(c.denied.is_empty(), "{rel}");
    }
}

#[test]
fn the_budget_attribute_is_erased() {
    for rel in ["chacha_qr_proc.rc", "ekf_1d_q16.rc", "with_feistel.rc"] {
        let src = example(rel);
        let plain = stripped(&src);
        assert_ne!(plain, src, "{rel}");
        assert_eq!(plain.lines().count(), src.lines().count(), "{rel}");
        let c = contracts::parse(&src).expect(rel);
        let p = parse_checked(&plain).expect(rel);
        assert_eq!(c.program.unspanned(), p.unspanned(), "{rel}");
        assert_eq!(lower(&c.program), lower(&p), "{rel}: the core terms");
        assert!(contracts::parse(&plain).expect(rel).budgets.is_empty());
        // the contracts and the origins are those of the plain program
        let k = contracts::parse(&plain).expect(rel);
        assert_eq!(c.contracts.len(), k.contracts.len(), "{rel}");
        assert_eq!(c.origins, k.origins, "{rel}");
        // the printer writes it without the attribute, and it reads back
        let printed = print(&c.program);
        assert!(!printed.contains("#["), "{rel}: {printed}");
        assert_eq!(
            parse(&printed).expect(rel).unspanned(),
            p.unspanned(),
            "{rel}"
        );
    }
}

const TWO: &str = "a b\n\nconst MAX = 9\n\n#[budget(data <= 3)]\n#[deny(thermodynamic_loss)]\n#[budget(control <= MAX, data <= 0x10)]\nprocedure p(x, y)\n  x += y\n\nprocedure main\n  call p(a, b)\n";

#[test]
fn several_attributes_add_up_in_source_order() {
    let c = contracts::parse(TWO).expect("checks");
    assert_eq!(
        shown(TWO, &c.budgets),
        ["p: data<=3 `data <= 3`, control<=9 `control <= MAX`, data<=16 `data <= 0x10`"]
    );
    let denied: Vec<&str> = c.denied.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(denied, ["p"]);
    // `p` is specialized at its one call site; the budget names the source
    assert_eq!(c.origins.get("p__a_b").map(String::as_str), Some("p"));
    let plain = TWO
        .replace("#[budget(data <= 3)]\n", "")
        .replace("#[budget(control <= MAX, data <= 0x10)]\n", "");
    let k = contracts::parse(&plain).expect("plain");
    assert_eq!(c.program.unspanned(), k.program.unspanned());
    assert_eq!(k.denied.len(), 1);
}

/// The one diagnostic of `src`.
fn one(src: &str) -> recant_ast::diag::Diagnostic {
    let ds = parse(src).expect_err(src);
    assert_eq!(ds.len(), 1, "{src}: {ds:?}");
    ds.into_iter().next().expect("one")
}

#[test]
fn an_unknown_class_is_a_syntax_error_at_the_class() {
    let src = TWO.replace("control <= MAX", "cycles <= MAX");
    let d = one(&src);
    assert_eq!(d.code, Code::Syntax);
    assert_eq!(&src[d.span.start..d.span.end], "cycles");
    assert!(d.message.contains("unknown budget class `cycles`"), "{d:?}");
    assert!(
        d.message
            .contains("data, erased_bits, fanouts, parks, memory, control, io"),
        "{d:?}"
    );
    assert_eq!(d.expected, BUDGET_CLASSES);
}

#[test]
fn a_limit_that_is_not_a_const_word_is_invalid_const() {
    // a variable, and a name declared nowhere
    for (with, name) in [("data <= a", "a"), ("data <= LIMIT", "LIMIT")] {
        let src = TWO.replace("data <= 3", with);
        let d = one(&src);
        assert_eq!(d.code, Code::InvalidConst, "{with}");
        assert_eq!(d.code.id(), "R-WF-017");
        assert_eq!(&src[d.span.start..d.span.end], name, "{with}");
        assert!(d.message.contains("is not a declared const"), "{d:?}");
    }
    let src = TWO.replace("data <= 3", "data <= 1 + 2");
    assert_eq!(
        parse(&src).unwrap().unspanned(),
        parse(TWO).unwrap().unspanned()
    );
}

#[test]
fn neither_form_is_a_syntax_error_naming_both() {
    for (bad, inner) in [
        ("#[warn(data <= 3)]", "#[warn(data <= 3)]"),
        (
            "#[deny(data <= 3, control <= 1)]",
            "#[deny(data <= 3, control <= 1)]",
        ),
        (
            "#[budget(thermodynamic_loss)]",
            "#[budget(thermodynamic_loss)]",
        ),
        ("#[budget(data)]", "#[budget(data)]"),
        ("#[allow(dead_code)]", "#[allow(dead_code)]"),
    ] {
        let src = TWO.replace("#[budget(data <= 3)]", bad);
        let d = one(&src);
        assert_eq!(d.code, Code::Syntax, "{bad}");
        assert_eq!(&src[d.span.start..d.span.end], bad);
        assert!(d.message.contains(&format!("`{inner}`")), "{d:?}");
        assert!(
            d.message.contains(DENY_LOSS) && d.message.contains(BUDGET_FORM),
            "{d:?}"
        );
        assert_eq!(d.expected, [DENY_LOSS, BUDGET_FORM]);
    }
}

#[test]
fn a_malformed_budget_is_a_syntax_error() {
    for (bad, found) in [
        ("#[budget(data < 3)]", "`<`"),
        ("#[budget(data <= )]", "`)`"),
        ("#[budget(data <= 3,)]", "`)`"),
        ("#[budget(data <= 3 control <= 1)]", "`control`"),
        ("#[budget()]", "`)`"),
    ] {
        let src = TWO.replace("#[budget(data <= 3)]", bad);
        let ds = parse(&src).expect_err(bad);
        assert_eq!(ds[0].code, Code::Syntax, "{bad}: {ds:?}");
        assert!(
            ds[0].message.contains(&format!("found {found}")),
            "{bad}: {ds:?}"
        );
    }
}

#[test]
fn an_imported_procedure_keeps_its_budget_at_the_import() {
    let dir = std::env::temp_dir().join(format!("recant-budget-attrs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let lib = "const CAP = 4\n\n#[budget(erased_bits <= 0)]\n#[budget(data <= CAP)]\nprocedure step(x, y)\n  x += y\n\nprocedure unused(x)\n  x += 1\n";
    std::fs::write(dir.join("lib.rc"), lib).expect("lib");
    let src = "import \"lib.rc\"\nv w\n\n#[budget(data <= 2)]\nprocedure main\n  call step(v, w)\n";
    let app = dir.join("app.rc");
    std::fs::write(&app, src).expect("app");
    let c = contracts::parse_file(&app, src);
    let _ = std::fs::remove_dir_all(&dir);
    let c = c.unwrap_or_else(|d| panic!("{d:?}"));
    // the imported limits are at the `import`, the root's at their text
    assert_eq!(
        shown(src, &c.budgets),
        [
            "step: erased_bits<=0 `import \"lib.rc\"`, data<=4 `import \"lib.rc\"`",
            "main: data<=2 `data <= 2`",
        ]
    );
    assert_eq!(c.origins.get("step__v_w").map(String::as_str), Some("step"));
}
