//! `recant bench` on the real binary: verified runs, timing statistics,
//! optimizer comparisons and the three report formats.

use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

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

const CHECKS: &str = "
assert s['schema'] == 'recant.bench.v1'
for r in s['results']:
    t = r['timing']
    assert t['min_ns'] <= t['median_ns'] <= t['max_ns'], t
    assert t['min_ns'] <= t['p95_ns'] <= t['max_ns'], t
    assert t['min_ns'] <= t['mean_ns'] <= t['max_ns'], t
    for k in ('iters_per_sec', 'steps_per_sec'):
        assert t[k] is None or (isinstance(t[k], float) and t[k] >= 0), t
    u = 'steps' if r['engine'] == 'mir' else 'cycles'
    c = r['counts']
    assert c['total_' + u] == c['forward_' + u] + c['backward_' + u], c
    assert c['forward_' + u] > 0, c
    if s['mode'] == 'forward':
        assert c['backward_' + u] == 0, c
    assert ('code_words' in c) == (r['engine'] == 'emu'), c
";

fn json(r: &Ran, assertions: &str) {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let code = format!(
        "import sys, json, math\nraw = sys.argv[1]\nassert 'NaN' not in raw and 'Infinity' not in raw\ns = json.loads(raw)\n{CHECKS}\n{assertions}"
    );
    let out = Command::new("python3")
        .args(["-I", "-c", &code, &r.out])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn bench_each_engine_forward_and_round_trip_json() {
    for (engine, results) in [
        ("mir", "['mir']"),
        ("emu", "['emu']"),
        ("both", "['mir', 'emu']"),
    ] {
        for (mode, flag) in [("forward", None), ("round-trip", Some("--round-trip"))] {
            let mut extra = vec!["--store", DOT_STORE, "--engine", engine, "--json"];
            extra.extend(flag);
            let r = bench("dot_product.rc", &extra);
            json(
                &r,
                &format!(
                    "assert s['engine'] == '{engine}' and s['mode'] == '{mode}' and s['variants'] == 'baseline'
assert s['warmup'] == 3 and s['iterations'] == 20 and s['comparison'] == []
assert [r['engine'] for r in s['results']] == {results}
for r in s['results']:
    c = r['counts']
    assert r['variant'] == 'baseline' and c['burns'] == 0
    if r['engine'] == 'mir':
        assert c['forward_steps'] == 12
        assert c['backward_steps'] == (12 if s['mode'] == 'round-trip' else 0)
    else:
        assert c['code_words'] > 0 and c['ancillas'] >= 0 and c['spills'] >= 0"
                ),
            );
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
        json(
            &r,
            "assert s['variants'] == 'compare'
res = {(r['variant'], r['engine']): r for r in s['results']}
assert sorted(res) == [('baseline', 'emu'), ('baseline', 'mir'), ('opt', 'emu'), ('opt', 'mir')]
assert [c['engine'] for c in s['comparison']] == ['mir', 'emu']
for c in s['comparison']:
    e, u = c['engine'], c['unit']
    b, o = res[('baseline', e)], res[('opt', e)]
    assert c['baseline'] == b['counts']['total_' + u] and c['opt'] == o['counts']['total_' + u]
    assert c['delta'] == c['opt'] - c['baseline']
    assert math.isclose(c['delta_pct'], c['delta'] * 100 / c['baseline'], abs_tol=1e-3)
    assert c['speedup'] is None or c['speedup'] > 0
    if e == 'emu':
        k = c['code_words']
        assert k['baseline'] == b['counts']['code_words'] and k['opt'] == o['counts']['code_words']
        assert k['delta'] == k['opt'] - k['baseline']
    else:
        assert c['code_words'] is None
assert any(c['delta'] < 0 for c in s['comparison']), s['comparison']",
        );
    }
}

#[test]
fn bench_opt_and_compare_opt_in_human_and_markdown() {
    let r = bench(
        "expressions.rc",
        &["--store", EXPR_STORE, "--opt", "--json"],
    );
    json(
        &r,
        "assert s['variants'] == 'opt' and [r['variant'] for r in s['results']] == ['opt']",
    );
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
    json(
        &r,
        "assert s['warmup'] == 0 and s['iterations'] == 1
for r in s['results']:
    t = r['timing']
    assert t['min_ns'] == t['median_ns'] == t['p95_ns'] == t['max_ns'] == t['mean_ns']",
    );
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
    json(
        &r,
        "assert [r['counts']['burns'] for r in s['results']] == [1, 2]",
    );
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
