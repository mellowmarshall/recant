use crate::check_gate::fresh_tools;
use crate::support::{Ran, Temp, example, examples_dir, no_tools, recant, recant_in, recant_tools};
use recant_cli::exit::Exit;
use std::fs;
use std::process::Command;

fn json(r: &Ran, assertions: &str) {
    let code = format!("import sys, json\ns = json.loads(sys.argv[1])\n{assertions}");
    let output = Command::new("python3")
        .args(["-I", "-c", &code, &r.out])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn real_scoped_suite_runs_on_each_engine() {
    let dir = examples_dir().join("scoped");
    let sources: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    let vectors: usize = sources
        .iter()
        .map(|p| {
            recant_syntax::runs::runs(&fs::read_to_string(p).unwrap())
                .unwrap()
                .len()
        })
        .sum();
    assert!(sources.len() >= 27 && vectors >= 105);
    let summary = format!(
        "{} files (0 failed), {vectors}/{vectors} vectors passed (0 failed)",
        sources.len()
    );
    for args in [
        &["test"][..],
        &["test", "--engine", "emu"],
        &["test", "--engine", "both"],
    ] {
        let r = recant_in(&dir, args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(r.out.lines().last().unwrap().contains(&summary), "{r:?}");
        assert_eq!(r.out.lines().count(), sources.len() + 1);
    }
}

#[test]
fn recursive_filter_deduplicates_and_keeps_paths_in_order() {
    let dir = examples_dir();
    let r = recant_in(
        &dir,
        &[
            "test",
            "--engine",
            "both",
            "--json",
            "--filter",
            "chacha_quarter_round",
            "--",
            ".",
            "chacha_quarter_round.rc",
        ],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(&r, "assert s['engine'] == 'both' and s['schema'] == 'recant.test.v1' and s['passed']
assert [f['path'].removeprefix('./') for f in s['files']] == ['chacha_quarter_round.rc', 'chacha_quarter_round_inverse.rc']
assert s['files_total'] == s['files_passed'] == 2 and s['files_failed'] == 0
assert s['vectors_total'] == s['vectors_passed'] == sum(f['vectors_passed'] for f in s['files']) and s['vectors_failed'] == 0");
    let r = recant_in(
        &dir,
        &[
            "test",
            "chacha_quarter_round.rc",
            "scoped/with_feistel.rc",
            "--json",
            "scoped/secret_arx_mac.rc",
            "--engine",
            "both",
        ],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(&r, "assert [f['path'] for f in s['files']] == ['chacha_quarter_round.rc','scoped/secret_arx_mac.rc','scoped/with_feistel.rc']
assert s['files_passed'] == 3 and s['vectors_passed'] == 9");
}

#[test]
fn changed_vector_and_horizon_report_exact_forward_and_backward_failures() {
    let source = example("memory/burn.rc");
    let name = Temp::with(
        "burn.rc",
        &source
            .replace("-> [0, 3]", "-> [0, 4]")
            .replace("-> [0, 0]\n", "-> [0, 0] with horizon\n"),
    );
    let r = recant(&[
        "test",
        name.path().to_str().unwrap(),
        "--engine",
        "both",
        "--json",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert s['vectors_failed'] == 2 and s['files_failed'] == 1 and not s['passed']
errors = s['files'][0]['errors']
for engine in ('mir', 'emu'):
    assert f'line 7 vector 1: {engine} forward: want [0, 4], got [0, 3]' in errors
    assert f'line 8 vector 2: {engine} backward: want stop SHorizon, got [0, 0]' in errors",
    );
    let r = recant_in(
        &examples_dir(),
        &["test", "memory/burn.rc", "--engine", "both"],
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
}

#[test]
fn syntax_and_malformed_vectors_fail_without_hiding_other_results() {
    let source = example("memory/burn.rc");
    let syntax = Temp::with("syntax.rc", &source.replace("b += a;", "b += ;"));
    let vector = Temp::with("vector.rc", &source.replace("-> [0, 3]", "-> [0, 3"));
    let r = recant(&[
        "test",
        syntax.path().to_str().unwrap(),
        vector.path().to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert s['files_failed'] == 2 and s['vectors_failed'] == s['vectors_passed'] == 1
syntax, = (f for f in s['files'] if not f['check_ok'])
assert 'expected' in syntax['errors'][0]
bad, = (f for f in s['files'] if f['check_ok'])
assert 'line 7 vector 1' in bad['errors'][0] and 'unclosed' in bad['errors'][0]",
    );
}

#[test]
fn stop_reasons_and_park_diagnostics_are_distinct() {
    let bad = Temp::with(
        "wrong-stop.rc",
        &example("scoped/popcount.rc").replace("-> stop SAssert", "-> stop SNull"),
    );
    let park = examples_dir().join("memory/park_stops.rc");
    let r = recant(&[
        "test",
        bad.path().to_str().unwrap(),
        park.to_str().unwrap(),
        "--engine",
        "both",
        "--json",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(&r, "assert s['files_failed'] == 2 and s['vectors_passed'] == 3 and s['vectors_failed'] == 1
park, = (f for f in s['files'] if not f['check_ok'])
assert 'R-CHG-' in park['errors'][0]
run, = (f for f in s['files'] if f['check_ok'])
for engine in ('mir', 'emu'):
    assert any(f'vector 4: {engine} forward: want stop SNull, got stop SAssert' in e for e in run['errors'])");
}

#[test]
fn default_directory_checks_libraries_and_skips_hidden_and_target_directories() {
    let temp = Temp::new("project");
    let root = temp.path();
    let src = example("chacha_quarter_round.rc");
    for dir in [".git", "nested/target", "nested"] {
        fs::create_dir_all(root.join(dir)).unwrap();
        fs::write(root.join(dir).join("round.rc"), &src).unwrap();
    }
    let library = src
        .lines()
        .filter(|l| !l.starts_with("// run:"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("procedure main", "procedure quarter_round");
    fs::write(root.join("round_lib.rc"), &library).unwrap();
    let r = recant_in(root, &["test", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        "assert s['files_total'] == 2 and s['vectors_total'] == 1
lib, = (f for f in s['files'] if f['kind'] == 'library')
assert lib['check_ok'] and lib['vectors_total'] == 0",
    );
    fs::write(
        root.join("round_lib.rc"),
        library.replace("a += b", "a += a"),
    )
    .unwrap();
    let r = recant_in(root, &["test", "--json", "--filter", "_lib"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert s['files_failed'] == 1 and 'R-' in s['files'][0]['errors'][0]",
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn bad_arguments_missing_paths_and_empty_selections_fail() {
    for args in [
        &["test", "--bad"][..],
        &["test", "--engine", "other"],
        &["test", "--filter"],
        &["test", "--params", "set"],
    ] {
        let r = recant(args);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
    }
    let dir = examples_dir();
    for args in [
        &["test", "--filter", "missing-such-kernel", "--json"][..],
        &["test", "absent.rc", "--json"],
    ] {
        let r = recant_in(&dir, args);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        json(
            &r,
            "assert not s['passed'] and s['files_total'] == 0 and len(s['errors']) == 1",
        );
    }
    let r = recant_in(&dir, &["test", "--json", "--", "--engine"]);
    json(&r, "assert '--engine' in s['errors'][0]");
}

#[test]
fn budgets_and_parameters_apply_to_the_named_entry_point() {
    let root = examples_dir().join("../../..");
    let prog = "spec/lang/examples/chacha_quarter_round.rc";
    let params = "crates/recant-energy/params/stage2_1mhz.params";
    for (limit, code) in [(12, Exit::Ok), (0, Exit::Diagnostics)] {
        let budget = Temp::with("round.budgets", &format!("{prog} main data<={limit}\n"));
        let r = recant_in(
            &root,
            &[
                "test",
                prog,
                "--budgets",
                budget.path().to_str().unwrap(),
                "--params",
                params,
                "--json",
            ],
        );
        assert_eq!(r.code, code, "{r:?}");
        json(
            &r,
            "b = s['files'][0]['budgets']
assert 'stage2-1MHz' in b['label'] and b['entries'][0]['procedure'] == 'main'
assert b['entries'][0]['ok'] == s['passed'] and bool(b['refusals']) != s['passed']",
        );
    }
}

#[test]
fn absent_solver_fails_requested_proof() {
    let p = examples_dir().join("scoped/popcount.rc");
    let r = recant_tools(
        &["test", p.to_str().unwrap(), "--prove", "--json"],
        &no_tools(),
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert 'no Z3' in s['files'][0]['proofs']['error'] and not s['passed']",
    );
}

#[test]
#[ignore = "needs Z3 to prove test-runner contracts and loop invariants on a fresh cache"]
fn prove_checks_contracts_and_loop_invariants() {
    let temp = Temp::new("test-tools");
    let tools = fresh_tools(&temp);
    let dir = examples_dir().join("scoped");
    let pop = dir.join("popcount.rc");
    let loops = dir.join("loop_inductive.rc");
    let r = recant_tools(
        &[
            "test",
            pop.to_str().unwrap(),
            loops.to_str().unwrap(),
            "--prove",
            "--json",
        ],
        &tools,
    );
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        "p, q = [f['proofs'] for f in s['files']]
assert p['contract_count'] == 5 and q['contract_count'] == 1
assert all(v['fuel'] is None for v in p['results'])
assert all(v['outcome'] == 'proved' for v in p['results'] + q['results'])",
    );
    let bad = Temp::with(
        "bad-popcount.rc",
        &example("scoped/popcount.rc").replace("c - old(c) < 33", "c - old(c) < 32"),
    );
    let r = recant_tools(
        &["test", bad.path().to_str().unwrap(), "--prove", "--json"],
        &tools,
    );
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "v, = s['files'][0]['proofs']['results']
assert v['outcome'] == 'refuted' and 'counterexample' in v['detail']",
    );
    fs::remove_dir_all(tools).unwrap();
}
