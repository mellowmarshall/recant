use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const BASE: &str = "x\ny\nprocedure main\n  x += 1\n";
const MORE: &str = "x\ny\nprocedure main\n  x += 1;\n  y += 1;\n  y -= 1\n";
const BURN: &str = "x\ny\nprocedure main\n  x += 1;\n  burn x\n";
const STOP: &str = "x\ny\nprocedure main\n  x += 1;\n  assert x == 5\n";

fn diff(base: &Temp, target: &Temp, flags: &[&str]) -> Ran {
    let mut args = vec![
        "diff",
        base.path().to_str().unwrap(),
        target.path().to_str().unwrap(),
    ];
    args.extend(flags);
    recant(&args)
}

fn json_of(r: &Ran, code: Exit) -> Json {
    assert_eq!(r.code, code, "{r:?}");
    parse(&r.out)
}

fn reasons(s: &Json) -> Vec<&str> {
    s.field("regression")
        .field("reasons")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect()
}

#[test]
fn diff_v2_identical_files_pass_in_every_format() {
    let kernel = examples_dir().join("scoped/chacha_qr_proc.rc");
    let k = kernel.to_str().unwrap();
    let plain = recant(&["diff", k, k]);
    let gated = recant(&["diff", k, k, "--fail-on-regression"]);
    assert_eq!(gated.code, Exit::Ok, "{gated:?}");
    assert_eq!(
        gated.out,
        format!(
            "{}\nRegression check: PASS (max_regression_pct=0)\n",
            plain.out
        )
    );
    let md = recant(&["diff", k, k, "--markdown", "--fail-on-regression"]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(
        md.out
            .ends_with("\nRegression check: PASS (max_regression_pct=0)\n"),
        "{md:?}"
    );
    let s = json_of(
        &recant(&["diff", k, k, "--json", "--fail-on-regression"]),
        Exit::Ok,
    );
    let g = s.field("regression");
    assert!(g.field("passed").as_bool());
    assert_eq!(g.field("max_regression_pct").as_f64(), 0.0);
    assert!(g.field("reasons").as_arr().is_empty());

    let s = json_of(&recant(&["diff", k, k, "--json"]), Exit::Ok);
    assert!(s.field("regression").is_null());
    assert!(!plain.out.contains("Regression check"), "{plain:?}");
}

#[test]
fn diff_v2_step_regression_honours_the_threshold() {
    let (base, more) = (
        Temp::with("v2-base.rc", BASE),
        Temp::with("v2-more.rc", MORE),
    );
    let human = diff(&base, &more, &["--fail-on-regression"]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(
        human.out.contains(
            "Regression check: FAIL (max_regression_pct=0):\n- rmir_steps regressed from 2 to 4 (+100.00% > 0%)\n"
        ),
        "{human:?}"
    );
    let md = diff(&base, &more, &["--markdown", "--fail-on-regression"]);
    assert_eq!(md.code, Exit::Diagnostics, "{md:?}");
    assert!(
        md.out
            .contains("- pisa_words regressed from 2 to 4 (+100.00% &gt; 0%)"),
        "{md:?}"
    );
    let s = json_of(
        &diff(&base, &more, &["--json", "--fail-on-regression"]),
        Exit::Diagnostics,
    );
    let g = s.field("regression");
    assert!(!g.field("passed").as_bool());
    assert_eq!(g.field("max_regression_pct").as_f64(), 0.0);
    assert_eq!(
        reasons(&s),
        [
            "rmir_steps regressed from 2 to 4 (+100.00% > 0%)",
            "pisa_steps regressed from 2 to 4 (+100.00% > 0%)",
            "pisa_words regressed from 2 to 4 (+100.00% > 0%)",
        ]
    );
    let loose = ["--fail-on-regression", "--max-regression-pct", "100"];
    let pass = diff(&base, &more, &loose);
    assert_eq!(pass.code, Exit::Ok, "{pass:?}");
    assert!(
        pass.out
            .contains("Regression check: PASS (max_regression_pct=100)"),
        "{pass:?}"
    );
    let s = json_of(
        &diff(&base, &more, &[&loose[..], &["--json"]].concat()),
        Exit::Ok,
    );
    let g = s.field("regression");
    assert!(g.field("passed").as_bool());
    assert_eq!(g.field("max_regression_pct").as_f64(), 100.0);
    assert!(g.field("reasons").as_arr().is_empty());

    let s = json_of(
        &diff(
            &base,
            &more,
            &[
                "--json",
                "--fail-on-regression",
                "--max-regression-pct",
                "99.5",
            ],
        ),
        Exit::Diagnostics,
    );
    let g = s.field("regression");
    assert_eq!(g.field("max_regression_pct").as_f64(), 99.5);
    let rs = reasons(&s);
    assert_eq!(rs.len(), 3, "{g:?}");
    assert!(rs.iter().all(|r| r.contains("> 99.5%")), "{g:?}");
}

#[test]
fn diff_v2_burn_and_stop_regressions_ignore_the_threshold() {
    let base = Temp::with("v2-base2.rc", BASE);
    let wide = [
        "--json",
        "--fail-on-regression",
        "--max-regression-pct",
        "1000",
    ];
    let s = json_of(
        &diff(&base, &Temp::with("v2-burn.rc", BURN), &wide),
        Exit::Diagnostics,
    );
    let g = s.field("regression");
    assert!(!g.field("passed").as_bool(), "{g:?}");
    let rs = reasons(&s);
    assert!(
        rs.contains(&"cost_erased_bits increased from 0 to 32"),
        "{g:?}"
    );
    assert_eq!(
        rs.iter().filter(|r| r.contains("cost_erased_bits")).count(),
        1,
        "{g:?}"
    );
    assert!(
        rs.contains(&"rmir_tier degraded from depends to B"),
        "{g:?}"
    );
    let stop = Temp::with("v2-stop.rc", STOP);
    let s = json_of(&diff(&base, &stop, &wide), Exit::Diagnostics);
    let rs = reasons(&s);
    assert_eq!(
        &rs[..2],
        [
            "rmir_stopped_runs increased from 0 to 1",
            "pisa_stopped_runs increased from 0 to 1",
        ]
    );
    let plain = diff(&base, &stop, &[]);
    assert_eq!(plain.code, Exit::Ok, "{plain:?}");
}

#[test]
fn diff_v2_refuses_run_vectors_across_declared_memory_widths() {
    let m2 = Temp::with(
        "v2-m2.rc",
        "edition \"2027\"\n\n// run: { arr[1] = 3 } -> { arr[1] = 4 }\narr: [u32; 2]\n\nfn main() {\n  arr[1] += 1\n}\n",
    );
    let m6 = Temp::with(
        "v2-m6.rc",
        "edition \"2027\"\n\narr: [u32; 6]\n\nfn main() {\n  arr[5] += 1\n}\n",
    );
    for (a, b) in [(&m2, &m6), (&m6, &m2)] {
        let r = diff(a, b, &[]);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains("mismatched declared memory widths"), "{r:?}");
        assert!(!r.err.contains("SMem") && !r.out.contains("SMem"), "{r:?}");
    }
    let same = diff(&m2, &m2, &["--fail-on-regression"]);
    assert_eq!(same.code, Exit::Ok, "{same:?}");
}

#[test]
fn diff_v2_usage_errors() {
    let base = Temp::with("v2-base3.rc", BASE);
    for (flags, want) in [
        (
            &["--max-regression-pct", "5"][..],
            "--max-regression-pct requires --fail-on-regression",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct", "-1"][..],
            "not a finite",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct"][..],
            "needs a value",
        ),
        (
            &["--fail-on-regression", "--fail-on-regression"][..],
            "given twice",
        ),
    ] {
        let r = diff(&base, &base, flags);
        assert_eq!(r.code, Exit::Usage, "{flags:?}: {r:?}");
        assert!(r.err.contains(want), "{flags:?}: {r:?}");
    }
}
