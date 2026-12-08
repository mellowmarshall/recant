use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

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

fn json(r: &Ran, code: Exit, assertions: &str) {
    assert_eq!(r.code, code, "{r:?}");
    let script = format!("import sys, json\ns=json.loads(sys.argv[1])\n{assertions}");
    let out = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    json(
        &recant(&["diff", k, k, "--json", "--fail-on-regression"]),
        Exit::Ok,
        "g=s['regression']\nassert g=={'passed':True,'max_regression_pct':0,'reasons':[]}, g",
    );
    json(
        &recant(&["diff", k, k, "--json"]),
        Exit::Ok,
        "assert s['regression'] is None",
    );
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
    json(
        &diff(&base, &more, &["--json", "--fail-on-regression"]),
        Exit::Diagnostics,
        "g=s['regression']\nassert g['passed'] is False and g['max_regression_pct']==0, g\nassert g['reasons']==['rmir_steps regressed from 2 to 4 (+100.00% > 0%)','pisa_steps regressed from 2 to 4 (+100.00% > 0%)','pisa_words regressed from 2 to 4 (+100.00% > 0%)'], g",
    );
    let loose = ["--fail-on-regression", "--max-regression-pct", "100"];
    let pass = diff(&base, &more, &loose);
    assert_eq!(pass.code, Exit::Ok, "{pass:?}");
    assert!(
        pass.out
            .contains("Regression check: PASS (max_regression_pct=100)"),
        "{pass:?}"
    );
    json(
        &diff(&base, &more, &[&loose[..], &["--json"]].concat()),
        Exit::Ok,
        "assert s['regression']=={'passed':True,'max_regression_pct':100,'reasons':[]}, s['regression']",
    );
    json(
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
        "g=s['regression']\nassert g['max_regression_pct']==99.5 and len(g['reasons'])==3, g\nassert all('> 99.5%' in r for r in g['reasons']), g",
    );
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
    json(
        &diff(&base, &Temp::with("v2-burn.rc", BURN), &wide),
        Exit::Diagnostics,
        "g=s['regression']\nassert g['passed'] is False, g\nassert 'cost_erased_bits increased from 0 to 32' in g['reasons'], g\nassert sum('cost_erased_bits' in r for r in g['reasons'])==1, g\nassert 'rmir_tier degraded from depends to B' in g['reasons'], g",
    );
    let stop = Temp::with("v2-stop.rc", STOP);
    json(
        &diff(&base, &stop, &wide),
        Exit::Diagnostics,
        "g=s['regression']\nassert g['reasons'][:2]==['rmir_stopped_runs increased from 0 to 1','pisa_stopped_runs increased from 0 to 1'], g",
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
            &["--fail-on-regression", "--max-regression-pct", "NaN"][..],
            "not a finite",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct", "inf"][..],
            "not a finite",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct", "-inf"][..],
            "not a finite",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct", "abc"][..],
            "not a finite",
        ),
        (
            &["--fail-on-regression", "--max-regression-pct", ""][..],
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
        (
            &[
                "--fail-on-regression",
                "--max-regression-pct",
                "1",
                "--max-regression-pct",
                "2",
            ][..],
            "given twice",
        ),
    ] {
        let r = diff(&base, &base, flags);
        assert_eq!(r.code, Exit::Usage, "{flags:?}: {r:?}");
        assert!(r.err.contains(want), "{flags:?}: {r:?}");
    }
}

#[test]
fn diff_v2_flags_in_help_completions_and_man() {
    for (args, synopsis) in [
        (
            &["--help"][..],
            "[--fail-on-regression [--max-regression-pct PCT]]",
        ),
        (&["man"], ".BI --max-regression-pct \" VALUE\""),
    ] {
        let r = recant(args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let text = r.out.replace("\\-", "-");
        for want in [synopsis, "diff --fail-on-regression"] {
            assert!(text.contains(want), "{want}: {r:?}");
        }
    }
    for (shell, diff_line) in [
        (
            "bash",
            "--steps --fail-on-regression --max-regression-pct\"",
        ),
        ("zsh", "'--max-regression-pct[Allowed count growth"),
        ("fish", "from diff' -l max-regression-pct -r"),
    ] {
        let r = recant(&["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.contains(diff_line), "{shell}: {r:?}");
        assert!(r.out.contains("fail-on-regression"), "{shell}: {r:?}");
    }
}
