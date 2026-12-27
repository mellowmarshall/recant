//! `recant bench --save-baseline`, `--baseline`, `--fail-on-regression` and
//! `--max-regression-pct` on the real binary: snapshots, comparisons in the
//! three formats, and deterministic regression gating.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;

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

fn json_of(r: &Ran, code: Exit) -> Json {
    assert_eq!(r.code, code, "{r:?}");
    parse(&r.out)
}

fn assert_same(s: &Json) {
    let b = s.field("baseline");
    assert!(b.field("passed").as_bool(), "{b:?}");
    assert_eq!(b.field("threshold_pct").as_f64(), 0.0, "{b:?}");
    assert!(b.field("regressions").as_arr().is_empty(), "{b:?}");
    let comps = b.field("comparisons").as_arr();
    let results = s.field("results").as_arr();
    assert_eq!(comps.len(), results.len(), "{s:?}");
    for (c, r) in comps.iter().zip(results) {
        assert_eq!(
            (c.field("variant").as_str(), c.field("engine").as_str()),
            (r.field("variant").as_str(), r.field("engine").as_str())
        );
        let engine = c.field("engine").as_str();
        let u = if engine == "mir" { "steps" } else { "cycles" };
        assert_eq!(c.field("unit").as_str(), u);
        assert_eq!(
            c.field("total").field("current").as_i64(),
            r.field("counts").field(&format!("total_{u}")).as_i64()
        );
        assert_eq!(c.field("total").field("delta").as_i64(), 0);
        assert_eq!(c.field("burns").field("delta").as_i64(), 0);
        assert_eq!(
            c.field("median_ns").field("current").as_i64(),
            r.field("timing").field("median_ns").as_i64()
        );
        if engine == "mir" {
            assert!(c.field("code_words").is_null());
            assert!(c.field("ancillas").is_null());
            assert!(c.field("spills").is_null());
        } else {
            assert_eq!(c.field("code_words").field("delta").as_i64(), 0);
            assert!(c.field("ancillas").get("delta_pct").is_none());
            let sp = r.field("counts").field("spills").as_i64();
            let cs = c.field("spills");
            assert_eq!(cs.field("baseline").as_i64(), sp);
            assert_eq!(cs.field("current").as_i64(), sp);
            assert_eq!(cs.field("delta").as_i64(), 0);
        }
    }
}

#[test]
fn bench_baseline_round_trips_every_engine_variant_and_mode() {
    for (engine, flag) in [
        ("both", None),
        ("both", Some("--compare-opt")),
        ("mir", Some("--round-trip")),
        ("emu", Some("--opt")),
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
        assert_same(&json_of(&expr(&cmp), Exit::Ok));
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
    let s = json_of(&expr(&args), Exit::Ok);
    let c = &s.field("baseline").field("comparisons").as_arr()[0];
    assert_eq!(c.field("total").field("baseline").as_i64(), 1_000_000);
    assert!(c.field("total").field("delta").as_i64() < 0);
    let updated = read(&snap);
    assert!(!updated.contains("1000000"), "{updated}");
    let worse = set(&updated, "baseline", "mir", "total_steps", 1);
    std::fs::write(snap.path(), &worse).unwrap();
    let r = expr(&args);
    let s = json_of(&r, Exit::Diagnostics);
    assert!(!s.field("baseline").field("passed").as_bool());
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
    let s = json_of(&run(&["--fail-on-regression"]), Exit::Diagnostics);
    let b = s.field("baseline");
    assert!(!b.field("passed").as_bool());
    assert_eq!(b.field("threshold_pct").as_f64(), 0.0);
    let regs = b.field("regressions").as_arr();
    assert_eq!(regs.len(), 1, "{b:?}");
    let g = &regs[0];
    assert!((g.field("delta_pct").as_f64() - grow).abs() < 1e-3, "{b:?}");
    assert_eq!(g.field("variant").as_str(), "baseline");
    assert_eq!(g.field("engine").as_str(), "mir");
    assert_eq!(g.field("metric").as_str(), "total_steps");
    assert_eq!(g.field("baseline").as_i64(), lower as i64);
    assert_eq!(g.field("current").as_i64(), steps as i64);
    assert_eq!(g.field("delta").as_i64(), (steps - lower) as i64);

    let above = format!("{}", grow + 1.0);
    let below = format!("{}", grow - 1.0);
    let s = json_of(&run(&["--max-regression-pct", &above]), Exit::Ok);
    assert!(s.field("baseline").field("passed").as_bool());
    let s = json_of(&run(&["--max-regression-pct", &below]), Exit::Diagnostics);
    assert!(!s.field("baseline").field("passed").as_bool());
    let s = json_of(&run(&[]), Exit::Ok);
    let b = s.field("baseline");
    assert!(b.field("threshold_pct").is_null());
    assert!(!b.field("passed").as_bool());
    assert_eq!(b.field("regressions").as_arr().len(), 1);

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
    let s = json_of(&run(&["--fail-on-regression"]), Exit::Ok);
    let b = s.field("baseline");
    assert!(b.field("passed").as_bool());
    let comps = b.field("comparisons").as_arr();
    assert!(
        comps
            .iter()
            .all(|c| c.field("median_ns").field("baseline").as_i64() == 1)
    );
    assert_eq!(comps[1].field("total").field("delta").as_i64(), -7);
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
        let s = json_of(&bench(name, &gate), Exit::Diagnostics);
        let b = s.field("baseline");
        let regs = b.field("regressions").as_arr();
        assert_eq!(regs.len(), 1, "{b:?}");
        let g = &regs[0];
        assert_eq!(g.field("engine").as_str(), *engine);
        assert_eq!(g.field("metric").as_str(), *metric);
        assert_eq!(g.field("baseline").as_i64(), 0);
        assert!(g.field("current").as_i64() > 0);
        assert!(g.field("delta_pct").is_null());
        assert_eq!(b.field("threshold_pct").as_f64(), 50.0);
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
        (dup, &[], "duplicate result (baseline, mir)"),
        (
            good.replace("\"burns\":0", "\"burns\":-1"),
            &[],
            "`counts.burns` is not a non-negative integer",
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
