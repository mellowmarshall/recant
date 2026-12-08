//! `recant bench --save-baseline`, `--baseline`, `--fail-on-regression` and
//! `--max-regression-pct` on the real binary: snapshots, comparisons in the
//! three formats, and deterministic regression gating.

use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const EXPR_STORE: &str = "0x12345678,0x9abcdef0,0,0,0,0,0,0";
const QUICK: &[&str] = &["--warmup", "0", "--iterations", "1"];

fn bench(name: &str, extra: &[&str]) -> Ran {
    let f = examples_dir().join(name);
    let mut args = vec!["bench", f.to_str().unwrap()];
    args.extend_from_slice(QUICK);
    args.extend_from_slice(extra);
    recant(&args)
}

fn expr(extra: &[&str]) -> Ran {
    let mut args = vec!["--store", EXPR_STORE];
    args.extend_from_slice(extra);
    bench("expressions.rc", &args)
}

fn read(t: &Temp) -> String {
    std::fs::read_to_string(t.path()).unwrap()
}

fn path(t: &Temp) -> &str {
    t.path().to_str().unwrap()
}

/// Set the first `"key":N` after the `(variant, engine)` result of `snap` to `v`.
fn set(snap: &str, variant: &str, engine: &str, key: &str, v: u64) -> String {
    let at = snap
        .find(&format!(
            "{{\"variant\":\"{variant}\",\"engine\":\"{engine}\""
        ))
        .expect("result");
    let k = at + snap[at..].find(&format!("\"{key}\":")).expect("key") + key.len() + 3;
    let end = k + snap[k..].find(|c: char| !c.is_ascii_digit()).unwrap();
    format!("{}{v}{}", &snap[..k], &snap[end..])
}

fn py(r: &Ran, code: Exit, assertions: &str) {
    assert_eq!(r.code, code, "{r:?}");
    let script = format!("import sys, json\ns = json.loads(sys.argv[1])\n{assertions}");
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

const SAME: &str = "
b = s['baseline']
assert b['passed'] is True and b['threshold_pct'] == 0.0 and b['regressions'] == []
assert [(c['variant'], c['engine']) for c in b['comparisons']] == [(r['variant'], r['engine']) for r in s['results']]
for c, r in zip(b['comparisons'], s['results']):
    u = 'steps' if c['engine'] == 'mir' else 'cycles'
    assert c['unit'] == u and c['total']['current'] == r['counts']['total_' + u]
    assert c['total']['delta'] == 0 and c['burns']['delta'] == 0
    assert c['median_ns']['current'] == r['timing']['median_ns']
    if c['engine'] == 'mir':
        assert c['code_words'] is None and c['ancillas'] is None and c['spills'] is None
    else:
        assert c['code_words']['delta'] == 0 and 'delta_pct' not in c['ancillas']
        assert c['spills'] == {'baseline': r['counts']['spills'], 'current': r['counts']['spills'], 'delta': 0}
";

#[test]
fn bench_baseline_round_trips_every_engine_variant_and_mode() {
    for engine in ["mir", "emu", "both"] {
        for flag in [
            None,
            Some("--compare-opt"),
            Some("--round-trip"),
            Some("--opt"),
        ] {
            let snap = Temp::new("bench-snap.json");
            let mut extra = vec!["--engine", engine, "--save-baseline", path(&snap)];
            extra.extend(flag);
            let saved = expr(&extra);
            assert_eq!(saved.code, Exit::Ok, "{saved:?}");
            assert!(saved.out.starts_with("recant bench "), "{saved:?}");
            let mut cmp = vec!["--engine", engine, "--baseline", path(&snap)];
            cmp.extend(flag);
            cmp.extend(["--fail-on-regression", "--json"]);
            py(&expr(&cmp), Exit::Ok, SAME);
        }
    }
}

#[test]
fn bench_baseline_human_and_markdown_reports() {
    let snap = Temp::new("bench-fmt.json");
    let md = expr(&[
        "--engine",
        "both",
        "--markdown",
        "--save-baseline",
        path(&snap),
    ]);
    assert_eq!(md.code, Exit::Ok, "{md:?}");
    assert!(md.out.starts_with("## recant bench `"), "{md:?}");
    let base = &["--engine", "both", "--baseline", path(&snap)];
    let h = expr(&[&base[..], &["--fail-on-regression"]].concat());
    assert_eq!(h.code, Exit::Ok, "{h:?}");
    for want in [
        "baseline comparison baseline mir (current - baseline)",
        "baseline comparison baseline emu (current - baseline)",
        "  total_cycles    ",
        "  code_words      ",
        "  ancillas        ",
        "  median          ",
        "regression check: passed",
    ] {
        assert!(h.out.contains(want), "{want:?}\n{h:?}");
    }
    let h = expr(base);
    assert!(!h.out.contains("regression check"), "{h:?}");
    let m = expr(&[&base[..], &["--markdown", "--fail-on-regression"]].concat());
    assert_eq!(m.code, Exit::Ok, "{m:?}");
    assert!(m.out.contains("### Baseline comparison"), "{m:?}");
    assert!(m.out.contains("| Variant | Engine | Baseline | Current | Delta | Delta % | Burns delta | Code words delta | Ancillas delta | Spills delta | Speedup |"));
    assert!(
        m.out
            .lines()
            .any(|l| l.starts_with("| baseline | mir | ") && l.contains("| - | - | - |"))
    );
    assert!(m.out.lines().any(|l| l.starts_with("| baseline | emu | ")));
    assert!(m.out.contains("Regression check: passed"), "{m:?}");
}

#[test]
fn bench_snapshot_is_the_plain_v1_json() {
    let snap = Temp::new("bench-plain.json");
    let r = expr(&[
        "--engine",
        "both",
        "--compare-opt",
        "--json",
        "--save-baseline",
        path(&snap),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(r.out, read(&snap));
    assert!(!r.out.contains("\"baseline\":{"), "{r:?}");
    let again = Temp::new("bench-chain.json");
    let c = expr(&[
        "--engine",
        "both",
        "--compare-opt",
        "--json",
        "--baseline",
        path(&snap),
        "--save-baseline",
        path(&again),
    ]);
    assert_eq!(c.code, Exit::Ok, "{c:?}");
    let saved = read(&again);
    assert!(!saved.contains("\"baseline\":{"), "{saved}");
    let cut = c.out.find(",\"baseline\":{").expect("baseline field");
    assert_eq!(format!("{}}}\n", &c.out[..cut]), saved);
}

#[test]
fn bench_same_path_reads_first_and_keeps_the_file_on_failure() {
    let snap = Temp::new("bench-same.json");
    assert_eq!(expr(&["--save-baseline", path(&snap)]).code, Exit::Ok);
    let fresh = read(&snap);
    std::fs::write(
        snap.path(),
        set(&fresh, "baseline", "mir", "total_steps", 1_000_000),
    )
    .unwrap();
    let args = [
        "--baseline",
        path(&snap),
        "--save-baseline",
        path(&snap),
        "--fail-on-regression",
        "--json",
    ];
    py(
        &expr(&args),
        Exit::Ok,
        "c = s['baseline']['comparisons'][0]\nassert c['total']['baseline'] == 1000000 and c['total']['delta'] < 0",
    );
    let updated = read(&snap);
    assert!(!updated.contains("1000000"), "{updated}");
    let worse = set(&updated, "baseline", "mir", "total_steps", 1);
    std::fs::write(snap.path(), &worse).unwrap();
    let r = expr(&args);
    py(
        &r,
        Exit::Diagnostics,
        "assert s['baseline']['passed'] is False",
    );
    assert!(r.err.contains("deterministic regression"), "{r:?}");
    assert_eq!(read(&snap), worse);
}

#[test]
fn bench_gates_count_growth_by_threshold() {
    let snap = Temp::new("bench-gate.json");
    assert_eq!(
        expr(&["--engine", "both", "--save-baseline", path(&snap)]).code,
        Exit::Ok
    );
    let fresh = read(&snap);
    let total = |s: &str, e: &str, k: &str| {
        let j = s.find(&format!("\"engine\":\"{e}\"")).unwrap();
        let k = j + s[j..].find(&format!("\"{k}\":")).unwrap() + k.len() + 3;
        s[k..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let steps = total(&fresh, "mir", "total_steps");
    let lower = steps * 5 / 6;
    let grow = (steps - lower) as f64 * 100.0 / lower as f64;
    std::fs::write(
        snap.path(),
        set(&fresh, "baseline", "mir", "total_steps", lower),
    )
    .unwrap();
    let base = ["--engine", "both", "--baseline", path(&snap), "--json"];
    let run = |more: &[&str]| expr(&[&base[..], more].concat());
    py(
        &run(&["--fail-on-regression"]),
        Exit::Diagnostics,
        &format!(
            "b = s['baseline']\nassert b['passed'] is False and b['threshold_pct'] == 0.0
g = b['regressions']
assert len(g) == 1 and abs(g[0].pop('delta_pct') - {grow}) < 1e-3, b
assert g == [{{'variant': 'baseline', 'engine': 'mir', 'metric': 'total_steps', 'baseline': {lower}, 'current': {steps}, 'delta': {}}}], b",
            steps - lower
        ),
    );
    let above = format!("{}", grow + 1.0);
    let below = format!("{}", grow - 1.0);
    py(
        &run(&["--max-regression-pct", &above]),
        Exit::Ok,
        "assert s['baseline']['passed']",
    );
    py(
        &run(&["--max-regression-pct", &below]),
        Exit::Diagnostics,
        "assert not s['baseline']['passed']",
    );
    py(
        &run(&[]),
        Exit::Ok,
        "b = s['baseline']\nassert b['threshold_pct'] is None and b['passed'] is False and len(b['regressions']) == 1",
    );
    let cycles = total(&fresh, "emu", "total_cycles");
    let slow = set(
        &set(&fresh, "baseline", "mir", "median_ns", 1),
        "baseline",
        "emu",
        "median_ns",
        1,
    );
    std::fs::write(
        snap.path(),
        set(&slow, "baseline", "emu", "total_cycles", cycles + 7),
    )
    .unwrap();
    py(
        &run(&["--fail-on-regression"]),
        Exit::Ok,
        "b = s['baseline']\nassert b['passed'] and all(c['median_ns']['baseline'] == 1 for c in b['comparisons'])
assert b['comparisons'][1]['total']['delta'] == -7",
    );
}

#[test]
fn bench_gates_counts_growing_from_zero_at_any_threshold() {
    let cases: &[(&str, &[&str], &str, &str)] = &[
        (
            "memory/burn.rc",
            &["--store", "3,0", "--engine", "both"],
            "mir",
            "burns",
        ),
        (
            "memory/burn.rc",
            &["--store", "3,0", "--engine", "both"],
            "emu",
            "burns",
        ),
        ("spill_call.rc", &["--engine", "emu"], "emu", "ancillas"),
        ("spill_call.rc", &["--engine", "emu"], "emu", "spills"),
    ];
    for (name, extra, engine, metric) in cases {
        let snap = Temp::new("bench-zero.json");
        let save = [&extra[..], &["--save-baseline", path(&snap)]].concat();
        assert_eq!(bench(name, &save).code, Exit::Ok);
        let zeroed = set(&read(&snap), "baseline", engine, metric, 0);
        std::fs::write(snap.path(), zeroed).unwrap();
        let gate = [
            &extra[..],
            &[
                "--baseline",
                path(&snap),
                "--max-regression-pct",
                "50",
                "--json",
            ],
        ]
        .concat();
        py(
            &bench(name, &gate),
            Exit::Diagnostics,
            &format!(
                "g = s['baseline']['regressions']\nassert len(g) == 1 and g[0]['engine'] == '{engine}' and g[0]['metric'] == '{metric}'
assert g[0]['baseline'] == 0 and g[0]['current'] > 0 and g[0]['delta_pct'] is None and s['baseline']['threshold_pct'] == 50.0"
            ),
        );
    }
}

#[test]
fn bench_baseline_usage_errors_exit_2() {
    let f = examples_dir().join("expressions.rc");
    let f = f.to_str().unwrap();
    let cases: &[&[&str]] = &[
        &["--fail-on-regression"],
        &["--max-regression-pct", "5"],
        &["--baseline", "b.json", "--max-regression-pct", "-1"],
        &["--baseline", "b.json", "--max-regression-pct", "NaN"],
        &["--baseline", "b.json", "--max-regression-pct", "inf"],
        &["--baseline", "b.json", "--max-regression-pct", "abc"],
        &["--baseline", "b.json", "--max-regression-pct", ""],
        &["--baseline", ""],
        &["--save-baseline", f],
    ];
    for extra in cases {
        let args = [&["bench", f][..], extra].concat();
        let r = recant(&args);
        assert_eq!(r.code, Exit::Usage, "{args:?}: {r:?}");
        assert_eq!(r.out, "", "{args:?}");
    }
}

#[test]
fn bench_rejects_bad_baselines() {
    let missing = Temp::new("bench-missing.json");
    let r = expr(&["--baseline", path(&missing)]);
    assert_eq!(r.code, Exit::Io, "{r:?}");
    let snap = Temp::new("bench-good.json");
    assert_eq!(
        expr(&["--engine", "mir", "--save-baseline", path(&snap)]).code,
        Exit::Ok
    );
    let good = read(&snap);
    let mir = &good[good.find("{\"variant\"").unwrap()..good.find("],\"comparison\"").unwrap()];
    let dup = good.replace(mir, &format!("{mir},{mir}"));
    let cases: Vec<(String, &[&str], &str)> = vec![
        ("{\"schema\":".into(), &[], "unexpected end of input"),
        (format!("{good} x"), &[], "trailing characters"),
        (
            good.replacen("{\"schema\"", "{\"schema\":1,\"schema\"", 1),
            &[],
            "duplicate key",
        ),
        (
            good.replace("recant.bench.v1", "recant.bench.v0"),
            &[],
            "`schema` is not",
        ),
        (
            good.clone(),
            &["--round-trip"],
            "mode `forward` does not match this run's `round-trip`",
        ),
        (
            good.clone(),
            &["--engine", "both"],
            "no result for (baseline, emu)",
        ),
        (good.clone(), &["--compare-opt"], "no result for (opt, mir)"),
        (dup, &[], "duplicate result (baseline, mir)"),
        (
            good.replace("\"burns\":0", "\"burns\":-1"),
            &[],
            "`counts.burns` is not a non-negative integer",
        ),
        (
            good.replace("\"median_ns\"", "\"med\""),
            &[],
            "`timing.median_ns`",
        ),
    ];
    for (text, extra, why) in cases {
        std::fs::write(snap.path(), &text).unwrap();
        let args = [&["--baseline", path(&snap), "--json"][..], extra].concat();
        let r = expr(&args);
        assert_eq!(r.code, Exit::Diagnostics, "{why}: {r:?}");
        assert!(r.err.contains(why), "{why}: {r:?}");
        assert_eq!(r.out, "", "{why}");
    }
}
