//! `recant bench` on the real binary: verified runs, timing statistics,
//! optimizer comparisons and the three report formats.

use crate::cli_json::{self, Json};
use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::collections::BTreeMap;

const DOT_STORE: &str = "1,2,3,4,5,6,0,0";
const EXPR_STORE: &str = "0x12345678,0x9abcdef0,0,0,0,0,0,0";

fn file(name: &str) -> String {
    examples_dir().join(name).to_str().unwrap().to_owned()
}

fn bench(name: &str, extra: &[&str]) -> Ran {
    let f = file(name);
    let mut args = vec!["bench", f.as_str()];
    args.extend_from_slice(extra);
    recant(&args)
}

fn parse_bench(r: &Ran) -> Json {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let s = cli_json::parse(&r.out);
    assert_eq!(s.field("schema").as_str(), "recant.bench.v1", "{r:?}");
    let mode = s.field("mode").as_str();
    for res in s.field("results").as_arr() {
        let t = res.field("timing");
        let min_ns = t.field("min_ns").as_i64();
        let median_ns = t.field("median_ns").as_i64();
        let mean_ns = t.field("mean_ns").as_i64();
        let p95_ns = t.field("p95_ns").as_i64();
        let max_ns = t.field("max_ns").as_i64();
        assert!(min_ns <= median_ns && median_ns <= max_ns, "{t:?}");
        assert!(min_ns <= p95_ns && p95_ns <= max_ns, "{t:?}");
        assert!(min_ns <= mean_ns && mean_ns <= max_ns, "{t:?}");
        for k in ["iters_per_sec", "steps_per_sec"] {
            let v = t.field(k);
            assert!(
                v.is_null() || matches!(v, Json::Float(f) if *f >= 0.0),
                "{t:?}"
            );
        }
        let engine = res.field("engine").as_str();
        let unit = if engine == "mir" { "steps" } else { "cycles" };
        let c = res.field("counts");
        let fwd = c.field(&format!("forward_{unit}")).as_i64();
        let bwd = c.field(&format!("backward_{unit}")).as_i64();
        let total = c.field(&format!("total_{unit}")).as_i64();
        assert_eq!(total, fwd + bwd, "{c:?}");
        assert!(fwd > 0, "{c:?}");
        if mode == "forward" {
            assert_eq!(bwd, 0, "{c:?}");
        }
        assert_eq!(c.get("code_words").is_some(), engine == "emu", "{c:?}");
    }
    s
}

#[test]
fn bench_each_engine_forward_and_round_trip_json() {
    for (engine, results) in [
        ("mir", &["mir"][..]),
        ("emu", &["emu"][..]),
        ("both", &["mir", "emu"][..]),
    ] {
        for (mode, flag) in [("forward", None), ("round-trip", Some("--round-trip"))] {
            let mut extra = vec!["--store", DOT_STORE, "--engine", engine, "--json"];
            extra.extend(flag);
            let r = bench("dot_product.rc", &extra);
            let s = parse_bench(&r);
            assert_eq!(s.field("engine").as_str(), engine);
            assert_eq!(s.field("mode").as_str(), mode);
            assert_eq!(s.field("variants").as_str(), "baseline");
            assert_eq!(s.field("warmup").as_i64(), 3);
            assert_eq!(s.field("iterations").as_i64(), 20);
            assert!(s.field("comparison").as_arr().is_empty());
            let got_engines: Vec<&str> = s
                .field("results")
                .as_arr()
                .iter()
                .map(|row| row.field("engine").as_str())
                .collect();
            assert_eq!(got_engines, results);
            for row in s.field("results").as_arr() {
                let c = row.field("counts");
                assert_eq!(row.field("variant").as_str(), "baseline");
                assert_eq!(c.field("burns").as_i64(), 0);
                if row.field("engine").as_str() == "mir" {
                    assert_eq!(c.field("forward_steps").as_i64(), 12);
                    let want_bwd = if mode == "round-trip" { 12 } else { 0 };
                    assert_eq!(c.field("backward_steps").as_i64(), want_bwd);
                } else {
                    assert!(c.field("code_words").as_i64() > 0);
                    assert!(c.field("ancillas").as_i64() >= 0);
                    assert!(c.field("spills").as_i64() >= 0);
                }
            }
        }
    }
}

#[test]
fn bench_human_report_names_counts_latency_and_throughput() {
    let r = bench(
        "dot_product.rc",
        &["--store", DOT_STORE, "--engine", "both", "--round-trip"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for want in [
        "recant bench ",
        "  mode        round-trip",
        "  engine      both",
        "  warmup      3",
        "  iterations  20",
        "baseline mir",
        "  forward_steps   12",
        "  backward_steps  12",
        "  total_steps     24",
        "baseline emu",
        "  code_words      ",
        "  latency         min ",
        " median ",
        " p95 ",
        "  throughput      ",
        " cycles/s",
    ] {
        assert!(r.out.contains(want), "{want:?}\n{r:?}");
    }
}

#[test]
fn bench_compare_opt_json_reports_exact_deltas_on_both_engines() {
    for extra in [&[][..], &["--round-trip"][..]] {
        let mut args = vec![
            "--store",
            EXPR_STORE,
            "--engine",
            "both",
            "--compare-opt",
            "--json",
        ];
        args.extend_from_slice(extra);
        let r = bench("expressions.rc", &args);
        let s = parse_bench(&r);
        assert_eq!(s.field("variants").as_str(), "compare");
        let res: BTreeMap<(&str, &str), &Json> = s
            .field("results")
            .as_arr()
            .iter()
            .map(|row| {
                (
                    (row.field("variant").as_str(), row.field("engine").as_str()),
                    row,
                )
            })
            .collect();
        let keys: Vec<(&str, &str)> = res.keys().copied().collect();
        assert_eq!(
            keys,
            [
                ("baseline", "emu"),
                ("baseline", "mir"),
                ("opt", "emu"),
                ("opt", "mir"),
            ]
        );
        let cmp = s.field("comparison").as_arr();
        let cmp_engines: Vec<&str> = cmp.iter().map(|c| c.field("engine").as_str()).collect();
        assert_eq!(cmp_engines, ["mir", "emu"]);
        for c in cmp {
            let e = c.field("engine").as_str();
            let u = c.field("unit").as_str();
            let b = res[&("baseline", e)];
            let o = res[&("opt", e)];
            let total_key = format!("total_{u}");
            let baseline = c.field("baseline").as_i64();
            let opt = c.field("opt").as_i64();
            let delta = c.field("delta").as_i64();
            assert_eq!(baseline, b.field("counts").field(&total_key).as_i64());
            assert_eq!(opt, o.field("counts").field(&total_key).as_i64());
            assert_eq!(delta, opt - baseline);
            let delta_pct = c.field("delta_pct").as_f64();
            let want_pct = delta as f64 * 100.0 / baseline as f64;
            assert!(
                (delta_pct - want_pct).abs() <= 1e-3,
                "{delta_pct} vs {want_pct}"
            );
            let speedup = c.field("speedup");
            assert!(speedup.is_null() || speedup.as_f64() > 0.0, "{c:?}");
            if e == "emu" {
                let k = c.field("code_words");
                let kb = k.field("baseline").as_i64();
                let ko = k.field("opt").as_i64();
                assert_eq!(kb, b.field("counts").field("code_words").as_i64());
                assert_eq!(ko, o.field("counts").field("code_words").as_i64());
                assert_eq!(k.field("delta").as_i64(), ko - kb);
            } else {
                assert!(c.field("code_words").is_null(), "{c:?}");
            }
        }
        assert!(cmp.iter().any(|c| c.field("delta").as_i64() < 0), "{cmp:?}");
    }
}

#[test]
fn bench_opt_and_compare_opt_in_human_and_markdown() {
    let r = bench(
        "expressions.rc",
        &["--store", EXPR_STORE, "--opt", "--json"],
    );
    let s = parse_bench(&r);
    assert_eq!(s.field("variants").as_str(), "opt");
    let variants: Vec<&str> = s
        .field("results")
        .as_arr()
        .iter()
        .map(|row| row.field("variant").as_str())
        .collect();
    assert_eq!(variants, ["opt"]);
    let r = bench(
        "expressions.rc",
        &["--store", EXPR_STORE, "--engine", "both", "--compare-opt"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for want in [
        "opt mir",
        "opt emu",
        "comparison mir (opt - baseline)",
        "comparison emu (opt - baseline)",
        "  code_words      ",
        "  speedup         ",
    ] {
        assert!(r.out.contains(want), "{want:?}\n{r:?}");
    }
    let r = bench(
        "expressions.rc",
        &[
            "--store",
            EXPR_STORE,
            "--engine",
            "both",
            "--compare-opt",
            "--markdown",
        ],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.starts_with("## recant bench `"), "{r:?}");
    assert!(
        r.out
            .contains("Mode: forward | Engine: both | Warmup: 3 | Iterations: 20")
    );
    assert!(
        r.out
            .contains("| Variant | Engine | Forward | Backward | Total | Burns |")
    );
    assert!(
        r.out
            .contains("| Engine | Baseline | Opt | Delta | Delta % | Code words delta | Speedup |")
    );
    let rows = r
        .out
        .lines()
        .filter(|l| l.starts_with("| baseline |") || l.starts_with("| opt |"));
    assert_eq!(rows.count(), 4, "{r:?}");
    assert!(
        r.out
            .lines()
            .any(|l| l.starts_with("| emu | ") && l.contains('%'))
    );
}

#[test]
fn bench_store_input_and_minimal_iterations() {
    let r = bench(
        "../io/stream.rc",
        &[
            "--store",
            "0,0",
            "--input",
            "7,13",
            "--engine",
            "both",
            "--warmup",
            "0",
            "--iterations",
            "1",
            "--json",
        ],
    );
    let s = parse_bench(&r);
    assert_eq!(s.field("warmup").as_i64(), 0);
    assert_eq!(s.field("iterations").as_i64(), 1);
    for row in s.field("results").as_arr() {
        let t = row.field("timing");
        let min = t.field("min_ns").as_i64();
        assert_eq!(t.field("median_ns").as_i64(), min);
        assert_eq!(t.field("p95_ns").as_i64(), min);
        assert_eq!(t.field("max_ns").as_i64(), min);
        assert_eq!(t.field("mean_ns").as_i64(), min);
    }
}

#[test]
fn bench_stops_and_failed_round_trips_exit_1() {
    let cases: &[(&str, &[&str], &str)] = &[
        (
            "assert_call.rc",
            &["--store", "0,5"],
            "forward: stop SAssert",
        ),
        (
            "assert_call.rc",
            &["--store", "0,5", "--engine", "emu"],
            "forward: stop SAssert",
        ),
        (
            "sum_loop.rc",
            &["--store", "0,0,5", "--fuel", "0"],
            "forward: stop SFuel",
        ),
        (
            "sum_loop.rc",
            &["--store", "0,0,5", "--budget", "3"],
            "forward: stop SFuel",
        ),
        (
            "memory/burn.rc",
            &["--store", "3,0", "--round-trip"],
            "backward: stop SHorizon",
        ),
        (
            "memory/burn.rc",
            &["--store", "3,0", "--engine", "emu", "--round-trip"],
            "backward: stop SHorizon",
        ),
        (
            "../io/stream.rc",
            &["--store", "0,0", "--input", "7"],
            "forward: stop SIn",
        ),
    ];
    for (name, extra, why) in cases {
        let r = bench(name, extra);
        assert_eq!(r.code, Exit::Diagnostics, "{name} {extra:?}: {r:?}");
        assert!(r.err.contains(why), "{name} {extra:?}: {r:?}");
        assert_eq!(r.out, "", "{name} {extra:?}");
    }
    let r = bench(
        "memory/burn.rc",
        &["--store", "3,0", "--engine", "both", "--json"],
    );
    let s = parse_bench(&r);
    let burns: Vec<i64> = s
        .field("results")
        .as_arr()
        .iter()
        .map(|row| row.field("counts").field("burns").as_i64())
        .collect();
    assert_eq!(burns, [1, 2]);
    let r = bench(
        "memory/burn.rc",
        &["--store", "0,0", "--round-trip", "--engine", "both"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
}

#[test]
fn bench_usage_errors_exit_2() {
    let f = file("dot_product.rc");
    let f = f.as_str();
    let extra = Temp::with("bench-second.rc", "x\n\nprocedure main\n  x += 1\n");
    let second = extra.path().to_str().unwrap();
    let cases: &[&[&str]] = &[
        &["bench", f, "--opt", "--compare-opt"],
        &["bench", f, "--json", "--markdown"],
        &["bench", f, "--iterations", "0"],
        &["bench", f, "--iterations", "many"],
        &["bench", f, "--warmup", "-1"],
        &["bench", f, "--fuel", "x"],
        &["bench", f, "--budget", "x"],
        &["bench", f, "--steps", "x"],
        &["bench", f, "--engine", "fpga"],
        &["bench", f, "--store", "1,,2"],
        &["bench", f, "--frobnicate"],
        &["bench", f, second],
        &["bench"],
        &["bench", "--json"],
    ];
    for args in cases {
        let r = recant(args);
        assert_eq!(r.code, Exit::Usage, "{args:?}: {r:?}");
        assert_eq!(r.out, "", "{args:?}");
        assert_eq!(r.err.lines().count(), 1, "{args:?}: {r:?}");
    }
    let r = recant(&["bench", f, "--store", "1,2"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
}
