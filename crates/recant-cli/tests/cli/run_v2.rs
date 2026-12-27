//! `recant run --round-trip` and `recant run --engine both` (#1462)
//! through the real binary.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const NAMED: &str = "edition \"2027\"\nx: u32\ny: u32\nfn main() { x += 1; y += x }\n";

fn example(name: &str) -> String {
    examples_dir().join(name).to_str().unwrap().to_owned()
}

fn run(args: &[&str], code: Exit) -> Ran {
    let r = recant(&[&["run"], args].concat());
    assert_eq!(r.code, code, "{args:?} {r:?}");
    r
}

fn ints(j: &Json) -> Vec<i64> {
    j.as_arr().iter().map(Json::as_i64).collect()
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
        let j = parse(&r.out);
        assert_eq!(j.field("schema").as_str(), "recant.run.v1");
        assert_eq!(j.field("engine").as_str(), engine);
        assert_eq!(j.field("direction").as_str(), "forward");
        assert!(!j.field("opt").as_bool());
        assert_eq!(ints(j.field("start")), [4, 0]);
        assert_eq!(j.field("outcome").as_str(), "ok");
        assert_eq!(ints(j.field("store")), [5, 5]);
        assert!(j.field("output").as_arr().is_empty());
        assert_eq!(j.field("named"), &parse(r#"{"x":5,"y":5}"#));
        assert_eq!(
            j.field("roundtrip"),
            &parse(r#"{"ok":true,"reason":null,"store":[4,0]}"#)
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
        let j = parse(&r.out);
        assert_eq!(j.field("outcome").as_str(), "ok");
        assert_eq!(ints(j.field("store")), [0, 3]);
        assert_eq!(
            j.field("roundtrip"),
            &parse(r#"{"ok":false,"reason":"backward: stop SHorizon","store":null}"#)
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
        let j = parse(&r.out);
        assert_eq!(j.field("outcome").as_str(), "stop SAssert");
        assert!(j.field("store").is_null());
        assert_eq!(
            j.field("roundtrip"),
            &parse(r#"{"ok":false,"reason":"forward: stop SAssert","store":null}"#)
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
    let j = parse(&r.out);
    assert_eq!(j.field("schema").as_str(), "recant.run.v1");
    assert_eq!(j.field("engine").as_str(), "both");
    assert_eq!(j.field("direction").as_str(), "backward");
    assert!(j.field("match").as_bool() && j.field("passed").as_bool());
    for e in ["mir", "emu"] {
        let row = j.field(e);
        assert_eq!(row.field("outcome").as_str(), "ok");
        assert_eq!(ints(row.field("store")), [4, 0]);
        assert!(row.field("output").as_arr().is_empty());
        assert_eq!(row.field("named"), &parse(r#"{"x":4,"y":0}"#));
        assert!(row.get("roundtrip").is_none());
    }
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
    let j = parse(&r.out);
    assert!(
        j.field("match").as_bool() && j.field("passed").as_bool() && j.field("reason").is_null()
    );
    let want_rt = parse(r#"{"ok":true,"reason":null,"store":[0,0,5]}"#);
    for e in ["mir", "emu"] {
        let row = j.field(e);
        assert_eq!(ints(row.field("store")), [5, 15, 5]);
        assert_eq!(row.field("roundtrip"), &want_rt);
    }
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
    let j = parse(&r.out);
    assert!(j.field("match").as_bool() && !j.field("passed").as_bool());
    assert_eq!(
        j.field("reason").as_str(),
        "both roundtrip: backward: stop SHorizon"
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
    let j = parse(&r.out);
    assert!(j.field("match").as_bool() && !j.field("passed").as_bool());
    assert_eq!(j.field("reason").as_str(), "both: stop SAssert");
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
    let j = parse(&r.out);
    assert!(!j.field("match").as_bool() && !j.field("passed").as_bool());
    assert_eq!(j.field("reason").as_str(), "mir: stop SFuel");
    assert_eq!(
        j.field("mir"),
        &parse(r#"{"outcome":"stop SFuel","store":null,"output":[]}"#)
    );
    assert_eq!(
        j.field("emu"),
        &parse(r#"{"outcome":"ok","store":[5,15,5],"output":[]}"#)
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
    let j = parse(&r.out);
    assert!(!j.field("match").as_bool() && !j.field("passed").as_bool());
    assert_eq!(j.field("reason").as_str(), "mir: stop SFuel; emu: limit 2");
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
    let j = parse(&r.out);
    assert!(j.get("schema").is_none() && j.field("ok").as_bool());
}
