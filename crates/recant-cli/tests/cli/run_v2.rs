//! `recant run --round-trip` and `recant run --engine both` (#1462)
//! through the real binary.

use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::{
    io::Write,
    process::{Command, Stdio},
};

const NAMED: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() { x += 1; y += x }\n";

fn example(name: &str) -> String {
    examples_dir().join(name).to_str().unwrap().to_owned()
}

fn run(args: &[&str], code: Exit) -> Ran {
    let r = recant(&[&["run"], args].concat());
    assert_eq!(r.code, code, "{args:?} {r:?}");
    r
}

fn json(r: &Ran, checks: &str) {
    let code = format!("import json,sys\nj = json.loads(sys.stdin.read())\n{checks}\n");
    let mut child = Command::new("python3")
        .args(["-c", &code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(r.out.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}\n{r:?}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn round_trip_passes_on_a_reversible_kernel() {
    let file = Temp::with("rt-named.rc", NAMED);
    let path = file.path().to_str().unwrap();
    for engine in ["mir", "emu"] {
        let r = run(
            &[path, "--round-trip", "--engine", engine, "--set", "x=4"],
            Exit::Ok,
        );
        assert_eq!(r.out, "[5, 5]\nroundtrip: ok\n");
        let r = run(
            &[
                path,
                "--round-trip",
                "--engine",
                engine,
                "--set",
                "x=4",
                "--opt",
                "--named",
            ],
            Exit::Ok,
        );
        assert_eq!(r.out, "[5, 5]\nx = 5\ny = 5\nroundtrip: ok\n");
        let r = run(
            &[
                path,
                "--round-trip",
                "--engine",
                engine,
                "--set",
                "x=4",
                "--named",
                "--json",
            ],
            Exit::Ok,
        );
        json(
            &r,
            &format!(
                "assert j['schema'] == 'recant.run.v1' and j['engine'] == '{engine}'
assert j['direction'] == 'forward' and j['opt'] is False and j['start'] == [4, 0]
assert j['outcome'] == 'ok' and j['store'] == [5, 5] and j['output'] == []
assert j['named'] == {{'x': 5, 'y': 5}}
assert j['roundtrip'] == {{'ok': True, 'reason': None, 'store': [4, 0]}}"
            ),
        );
    }
}

#[test]
fn round_trip_fails_past_a_burn() {
    let burn = example("memory/burn.rc");
    for engine in ["mir", "emu"] {
        let r = run(
            &[&burn, "--store", "3,0", "--round-trip", "--engine", engine],
            Exit::Diagnostics,
        );
        assert_eq!(
            r.out,
            "[0, 3]\nroundtrip: failed (backward: stop SHorizon)\n"
        );
        let r = run(
            &[
                &burn,
                "--store",
                "3,0",
                "--round-trip",
                "--engine",
                engine,
                "--json",
            ],
            Exit::Diagnostics,
        );
        json(
            &r,
            "assert j['outcome'] == 'ok' and j['store'] == [0, 3]
assert j['roundtrip'] == {'ok': False, 'reason': 'backward: stop SHorizon', 'store': None}",
        );
    }
    run(&[&burn, "--store", "0,0", "--round-trip"], Exit::Ok);
}

#[test]
fn round_trip_reports_a_failed_forward_run() {
    let assert = example("assert_call.rc");
    for engine in ["mir", "emu"] {
        let r = run(
            &[
                &assert,
                "--store",
                "0,5",
                "--round-trip",
                "--engine",
                engine,
            ],
            Exit::Diagnostics,
        );
        assert_eq!(
            r.out,
            "stop SAssert\nroundtrip: failed (forward: stop SAssert)\n"
        );
        let r = run(
            &[
                &assert,
                "--store",
                "0,5",
                "--round-trip",
                "--engine",
                engine,
                "--json",
            ],
            Exit::Diagnostics,
        );
        json(
            &r,
            "assert j['outcome'] == 'stop SAssert' and j['store'] is None
assert j['roundtrip'] == {'ok': False, 'reason': 'forward: stop SAssert', 'store': None}",
        );
    }
    let sum = example("sum_loop.rc");
    let r = run(
        &[
            &sum,
            "--store",
            "0,0,5",
            "--round-trip",
            "--engine",
            "emu",
            "--steps",
            "3",
        ],
        Exit::Diagnostics,
    );
    assert_eq!(r.out, "limit 3\nroundtrip: failed (forward: limit 3)\n");
}

#[test]
fn both_engines_match_on_a_reversible_kernel() {
    let file = Temp::with("both-named.rc", NAMED);
    let path = file.path().to_str().unwrap();
    let r = run(
        &[path, "--engine", "both", "--set", "x=4", "--named"],
        Exit::Ok,
    );
    assert_eq!(
        r.out,
        "mir: [5, 5]\nemu: [5, 5]\nengines: match\nx = 5\ny = 5\n"
    );
    let r = run(
        &[
            path,
            "--engine",
            "both",
            "--backward",
            "--store",
            "5,5",
            "--opt",
        ],
        Exit::Ok,
    );
    assert_eq!(r.out, "mir: [4, 0]\nemu: [4, 0]\nengines: match\n");
    let r = run(
        &[
            path,
            "--engine",
            "both",
            "--backward",
            "--store",
            "5,5",
            "--named",
            "--json",
        ],
        Exit::Ok,
    );
    json(
        &r,
        "assert j['schema'] == 'recant.run.v1' and j['engine'] == 'both'
assert j['direction'] == 'backward' and j['match'] is True and j['passed'] is True
for e in ('mir', 'emu'):
    assert j[e]['outcome'] == 'ok' and j[e]['store'] == [4, 0] and j[e]['output'] == []
    assert j[e]['named'] == {'x': 4, 'y': 0} and 'roundtrip' not in j[e]",
    );
    let sum = example("sum_loop.rc");
    let r = run(
        &[
            &sum,
            "--engine",
            "both",
            "--round-trip",
            "--store",
            "0,0,5",
            "--budget",
            "8",
            "--json",
        ],
        Exit::Ok,
    );
    json(
        &r,
        "assert j['match'] is True and j['passed'] is True and j['reason'] is None
for e in ('mir', 'emu'):
    assert j[e]['store'] == [5, 15, 5]
    assert j[e]['roundtrip'] == {'ok': True, 'reason': None, 'store': [0, 0, 5]}",
    );
}

#[test]
fn both_engines_fail_on_a_burn_round_trip() {
    let burn = example("memory/burn.rc");
    let r = run(
        &[&burn, "--engine", "both", "--round-trip", "--store", "3,0"],
        Exit::Diagnostics,
    );
    assert_eq!(
        r.out,
        "mir: [0, 3]\nroundtrip: failed (backward: stop SHorizon)\n\
emu: [0, 3]\nroundtrip: failed (backward: stop SHorizon)\n\
engines: match\ncheck: failed (both roundtrip: backward: stop SHorizon)\n"
    );
    let r = run(
        &[
            &burn,
            "--engine",
            "both",
            "--round-trip",
            "--store",
            "3,0",
            "--json",
        ],
        Exit::Diagnostics,
    );
    json(
        &r,
        "assert j['match'] is True and j['passed'] is False
assert j['reason'] == 'both roundtrip: backward: stop SHorizon'",
    );
    let assert_fail = Temp::with(
        "assert_fail.rc",
        "edition \"2027\"\nx: u32\nfn main() { assert x == 1; x += 1 }\n",
    );
    let ap = assert_fail.path().to_str().unwrap();
    let r = run(&[ap, "--engine", "both"], Exit::Diagnostics);
    assert_eq!(
        r.out,
        "mir: stop SAssert\nemu: stop SAssert\nengines: match\ncheck: failed (both: stop SAssert)\n"
    );
    let r = run(&[ap, "--engine", "both", "--json"], Exit::Diagnostics);
    json(
        &r,
        "assert j['match'] is True and j['passed'] is False and j['reason'] == 'both: stop SAssert'",
    );
}

#[test]
fn both_engines_diverge_when_mir_runs_out_of_fuel() {
    let sum = example("sum_loop.rc");
    let args = [
        sum.as_str(),
        "--engine",
        "both",
        "--store",
        "0,0,5",
        "--budget",
        "8",
        "--fuel",
        "1",
    ];
    let r = run(&args, Exit::Diagnostics);
    assert_eq!(
        r.out,
        "mir: stop SFuel\nemu: [5, 15, 5]\nengines: diverge (mir: stop SFuel)\n"
    );
    let r = run(&[&args[..], &["--json"]].concat(), Exit::Diagnostics);
    json(
        &r,
        "assert j['match'] is False and j['passed'] is False and j['reason'] == 'mir: stop SFuel'
assert j['mir'] == {'outcome': 'stop SFuel', 'store': None, 'output': []}
assert j['emu'] == {'outcome': 'ok', 'store': [5, 15, 5], 'output': []}",
    );
    let r = run(
        &[
            sum.as_str(),
            "--engine",
            "both",
            "--store",
            "0,0,5",
            "--steps",
            "2",
            "--json",
        ],
        Exit::Diagnostics,
    );
    json(
        &r,
        "assert j['match'] is False and j['passed'] is False
assert j['reason'] == 'mir: stop SFuel; emu: limit 2'",
    );
}

#[test]
fn run_v2_usage_errors() {
    let sum = example("sum_loop.rc");
    for (args, msg) in [
        (
            &["--round-trip", "--backward"][..],
            "--round-trip cannot be combined with --backward",
        ),
        (
            &["--round-trip", "--trace"],
            "--round-trip cannot be combined with --trace",
        ),
        (
            &["--round-trip", "--trace-limit", "3"],
            "--round-trip cannot be combined with --trace",
        ),
        (
            &["--engine", "both", "--trace"],
            "--engine both cannot be combined with --trace",
        ),
    ] {
        let r = run(&[&[sum.as_str()], args].concat(), Exit::Usage);
        assert!(r.out.is_empty() && r.err.contains(msg), "{args:?} {r:?}");
    }
}

#[test]
fn plain_runs_are_unchanged() {
    let sum = example("sum_loop.rc");
    let r = run(&[&sum, "--store", "0,0,5", "--budget", "8"], Exit::Ok);
    assert_eq!(r.out, "[5, 15, 5]\n");
    let r = run(&[&sum, "--store", "0,0,5", "--fuel", "1"], Exit::Stop);
    assert_eq!(r.out, "stop SFuel\n");
    let r = run(
        &[&sum, "--store", "0,0,5", "--budget", "8", "--json"],
        Exit::Ok,
    );
    json(&r, "assert 'schema' not in j and j['ok'] is True");
}
