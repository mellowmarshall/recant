//! In-source budgets `#[budget(CLASS <= N, ...)]` (#1104, Law L5) through
//! the real `recant` binary, with no run:
//! - the annotated examples `scoped/chacha_qr_proc.rc` (a parameterized
//!   procedure, two call sites), `scoped/ekf_1d_q16.rc` (a `const` limit)
//!   and `scoped/with_feistel.rc` pass `recant check`, `cost` and `build`,
//!   and lower to the same R-MIR, PISA-T and worst cases with the
//!   attributes stripped;
//! - a limit one below the worst case is refused with R-NRG-003 at the
//!   statement that takes the count over, at every specialization, by
//!   `check`, `cost` and `build`; recursion under a budget is R-NRG-002,
//!   once per procedure however many attributes it has; an imported
//!   procedure's budget is judged at its `import`;
//! - `check`'s gate names `recant_mir::cost` and `recant_cli::energy_budget`
//!   among its passes when the program states a budget;
//! - `recant harness` refuses a candidate over its own budget even when
//!   the task's budget file passes it;
//! - `recant_ast::contracts::BUDGET_CLASSES` is `recant_mir::cost::CLASSES`.

use crate::support::{Ran, Temp, example, examples_dir, no_tools, recant, recant_tools};
use recant_ast::diag::Code;
use recant_cli::exit::Exit;

const EXAMPLES: [&str; 3] = [
    "scoped/chacha_qr_proc.rc",
    "scoped/ekf_1d_q16.rc",
    "scoped/with_feistel.rc",
];

/// `src` with each `#[budget(...)]` line blank: the same line numbers.
fn stripped(src: &str) -> String {
    let lines: Vec<&str> = (src.lines())
        .map(|l| if l.starts_with("#[budget(") { "" } else { l })
        .collect();
    lines.join("\n") + "\n"
}

fn path(t: &Temp) -> String {
    t.path().display().to_string()
}

/// `recant build FILE` with the data memory the example needs.
fn build(file: &str) -> Ran {
    recant(&["build", file, "--msize", "64"])
}

#[test]
fn the_budget_classes_are_the_cost_classes() {
    assert_eq!(
        recant_ast::contracts::BUDGET_CLASSES,
        recant_mir::cost::CLASSES
    );
}

#[test]
fn the_annotated_examples_pass_with_no_run() {
    for rel in EXAMPLES {
        let f = examples_dir().join(rel).display().to_string();
        let c = recant(&["check", &f]);
        assert_eq!(
            (c.code, c.out.as_str(), c.err.as_str()),
            (Exit::Ok, "", ""),
            "{rel}"
        );
        let k = recant(&["cost", &f]);
        assert_eq!(k.code, Exit::Ok, "{rel}: {k:?}");
        assert!(
            !k.out.contains("R-NRG-003") && !k.out.contains("R-NRG-002"),
            "{rel}"
        );
        let b = build(&f);
        assert_eq!((b.code, b.err.as_str()), (Exit::Ok, ""), "{rel}: {b:?}");
    }
}

#[test]
fn the_attribute_is_erased_down_to_pisa_and_the_counts() {
    for rel in EXAMPLES {
        let src = example(rel);
        let plain = stripped(&src);
        assert_ne!(plain, src, "{rel}");
        let p = recant_syntax::parse(&src).expect(rel);
        let q = recant_syntax::parse(&plain).expect(rel);
        assert_eq!(p.unspanned(), q.unspanned(), "{rel}");
        let lower = |x| recant_ast::lower::lower(x).expect(rel);
        assert_eq!(lower(&p), lower(&q), "{rel}: the core terms");
        let rmir = |x| recant_mir::lower::lower(x).expect(rel);
        assert_eq!(rmir(&p), rmir(&q), "{rel}: the R-MIR");
        // the same PISA-T, the same counts and the same notes
        let a = Temp::with("annotated.rc", &src);
        let b = Temp::with("plain.rc", &plain);
        let (ba, bb) = (build(&path(&a)), build(&path(&b)));
        assert_eq!(ba.code, Exit::Ok, "{rel}: {ba:?}");
        assert_eq!(ba.out, bb.out, "{rel}: the PISA-T");
        let ca = recant(&["cost", &path(&a), "--json"]);
        let cb = recant(&["cost", &path(&b), "--json"]);
        assert_eq!(ca.code, Exit::Ok, "{rel}: {ca:?}");
        let ids = |r: &Ran, t: &Temp| {
            let p = path(t);
            let id = recant_cli::energy_budget::locate(&p).0;
            r.out.replace(&id, "PROGRAM").replace(&p, "PROGRAM")
        };
        assert_eq!(ids(&ca, &a), ids(&cb, &b), "{rel}: the counts");
    }
}

/// The chacha example with `qr`'s data limit one below its worst case.
fn tight_qr() -> Temp {
    let src = example("scoped/chacha_qr_proc.rc");
    let at = "#[budget(erased_bits <= 0, data <= 12, control <= 1)]";
    assert_eq!(src.matches(at).count(), 1);
    let tight = at.replace("data <= 12", "data <= 11");
    Temp::with("tight_qr.rc", &src.replacen(at, &tight, 1))
}

#[test]
fn over_budget_is_refused_at_every_specialization() {
    let t = tight_qr();
    let f = path(&t);
    let src = std::fs::read_to_string(t.path()).expect("the copy");
    let line = 1 + src
        .lines()
        .position(|l| l == "  c += d; b ^= c; b rotl= 7")
        .expect("the step");
    let budget = 1 + src
        .lines()
        .position(|l| l.starts_with("#[budget(erased"))
        .expect("the budget");
    let worst = "the worst case is data=12 erased_bits=0 fanouts=8 parks=0 memory=0 control=1 io=0";
    let msg = |p: &str| {
        format!(
            "R-NRG-003 over-budget: `{p}` is over its budget data<=11 ({f}:{budget}): this statement takes data to 12; {worst}"
        )
    };
    let c = recant(&["check", &f]);
    assert_eq!(c.code, Exit::Diagnostics, "{c:?}");
    let want = format!(
        "{f}:{line}:19: {}\n{f}:{line}:19: {}\n",
        msg("qr__a0_b0_c0_d0"),
        msg("qr__a1_b1_c1_d1")
    );
    assert!(c.err.starts_with(&want), "{}", c.err);
    // as JSON: two R-NRG-003 errors at `b rotl= 7`, law L5
    let j = recant(&["check", &f, "--json"]);
    assert_eq!(j.code, Exit::Diagnostics, "{j:?}");
    assert_eq!(
        j.out.matches("\"code\":\"R-NRG-003\"").count(),
        2,
        "{}",
        j.out
    );
    assert!(
        j.out.contains(&format!("\"line\":{line},\"column\":19,")),
        "{}",
        j.out
    );
    assert!(j.out.contains("\"laws\":[\"L5\"]"), "{}", j.out);
    assert!(j.out.contains(Code::OverBudget.hint()), "{}", j.out);
    // cost names each refusal among its notes; build stops on them
    let k = recant(&["cost", &f]);
    assert_eq!(k.code, Exit::Diagnostics, "{k:?}");
    assert_eq!(
        k.out.matches("R-NRG-003 over-budget: `qr__").count(),
        2,
        "{}",
        k.out
    );
    let b = build(&f);
    assert_eq!(b.code, Exit::Diagnostics, "{b:?}");
    assert_eq!(
        b.err.matches("R-NRG-003 over-budget: `qr__").count(),
        2,
        "{}",
        b.err
    );
    assert!(!b.out.contains("HALT"), "{b:?}");
}

#[test]
fn a_budgeted_recursion_is_unbounded_once() {
    let src = example("fibonacci.rc");
    let at = "\n\nprocedure main\n";
    assert_eq!(src.matches(at).count(), 1);
    let with = "\n#[budget(data <= 100)]\n#[budget(control <= 100)]\nprocedure main\n";
    let t = Temp::with("fib_budget.rc", &src.replacen(at, with, 1));
    let f = path(&t);
    let c = recant(&["check", &f]);
    assert_eq!(c.code, Exit::Diagnostics, "{c:?}");
    assert_eq!(c.err.matches("R-NRG-002 unbounded").count(), 1, "{}", c.err);
    assert!(
        c.err.contains("`main` has a budget (")
            && c.err.contains("it calls `fib`, which has no worst case"),
        "{}",
        c.err
    );
    let b = build(&f);
    assert_eq!(b.code, Exit::Diagnostics, "{b:?}");
    assert!(b.err.contains("R-NRG-002 unbounded"), "{}", b.err);
}

#[test]
fn an_imported_budget_is_judged_at_the_import() {
    let dir = Temp::new("budget-import");
    std::fs::create_dir_all(dir.path()).expect("a directory");
    let lib = "#[budget(data <= 1)]\nprocedure step(x, y)\n  x += y;\n  x += y\n";
    std::fs::write(dir.path().join("lib.rc"), lib).expect("lib");
    let app = dir.path().join("app.rc");
    std::fs::write(
        &app,
        "import \"lib.rc\"\nv w\n\nprocedure main\n  call step(v, w)\n",
    )
    .expect("app");
    let f = app.display().to_string();
    let c = recant(&["check", &f]);
    assert_eq!(c.code, Exit::Diagnostics, "{c:?}");
    let want =
        format!("{f}:1:1: R-NRG-003 over-budget: `step__v_w` is over its budget data<=1 ({f}:1)");
    assert!(c.err.starts_with(&want), "{}", c.err);
    // within it, the program checks clean
    std::fs::write(
        dir.path().join("lib.rc"),
        lib.replace("data <= 1", "data <= 2"),
    )
    .expect("lib");
    let c = recant(&["check", &f]);
    assert_eq!((c.code, c.err.as_str()), (Exit::Ok, ""), "{c:?}");
    let _ = std::fs::remove_dir_all(dir.path());
}

#[test]
fn check_names_the_cost_passes_when_a_budget_is_stated() {
    // no solver: the proofs fail, and the gate still names its passes
    let f = examples_dir()
        .join("scoped/chacha_qr_proc.rc")
        .display()
        .to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &no_tools());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let laws = "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L4\",\"L5\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]";
    assert!(r.out.contains(laws), "{}", r.out);
    assert!(r.out.contains("\"diagnostics\":[],"), "{}", r.out);
    // the same program with no budget: no cost pass
    let t = Temp::with(
        "chacha_plain.rc",
        &stripped(&example("scoped/chacha_qr_proc.rc")),
    );
    let r = recant_tools(&["check", &path(&t), "--prove", "--json"], &no_tools());
    assert!(!r.out.contains("\"L5\""), "{}", r.out);
}

#[test]
fn harness_refuses_a_candidate_over_its_own_budget() {
    let src = example("scoped/q16_sat.rc");
    let vectors: Vec<&str> = (src.lines())
        .filter(|l| l.starts_with("// run:") && !l.contains("-> stop"))
        .collect();
    let v = Temp::with("q16.vec", &format!("{}\n", vectors.join("\n")));
    let at = "\n\nprocedure q16_mul(";
    assert_eq!(src.matches(at).count(), 1);
    for (limit, ok) in [(14, true), (13, false)] {
        let with = format!("\n#[budget(data <= {limit})]\nprocedure q16_mul(");
        let t = Temp::with("q16_budget.rc", &src.replacen(at, &with, 1));
        let (id, _) = recant_cli::energy_budget::locate(&path(&t));
        let b = Temp::with("q16.budgets", &format!("{id} main data<=4294967295\n"));
        let args = [
            "harness",
            &path(&t),
            "--vectors",
            &path(&v),
            "--budgets",
            &path(&b),
            "--json",
        ];
        let r = recant_tools(&args, &no_tools());
        let mul = "{\"procedure\":\"q16_mul__x_y_prod\",\"limits\":{\"data\":";
        assert!(r.out.contains(mul), "{limit}: {}", r.out);
        match ok {
            true => assert_eq!(r.code, Exit::Ok, "{limit}: {r:?}"),
            false => {
                assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
                assert!(r.out.contains("{\"gate\":\"budgets\",\"reason\":\"over its budget or unbounded: q16_mul__x_y_prod\"}"), "{}", r.out);
                assert!(
                    r.out.contains("\"refusals\":[{\"code\":\"R-NRG-003\""),
                    "{}",
                    r.out
                );
            }
        }
    }
}
