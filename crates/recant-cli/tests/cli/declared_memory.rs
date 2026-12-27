use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const PROG: &str = "edition \"2027\"

struct Point { x: u32, y: u32 }

arr: [u32; 4]
pts: [Point; 2]
total: u32

fn main() {
  arr[1] += 5
  pts[1].y += 7
  total += arr[1]
}
";

const FINAL: &str = "[5, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 7]";

fn prog() -> Temp {
    Temp::with("declared-memory.rc", PROG)
}

fn ok(r: &Ran) {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(!r.out.contains("SMem") && !r.err.contains("SMem"), "{r:?}");
}

fn json_of(r: &Ran) -> Json {
    ok(r);
    parse(&r.out)
}

fn ints(j: &Json) -> Vec<i64> {
    j.as_arr().iter().map(Json::as_i64).collect()
}

fn showcase(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn declared_arrays_run_on_both_engines_with_a_zero_store() {
    let t = prog();
    let f = t.path().to_str().unwrap();
    for engine in ["mir", "emu"] {
        let r = recant(&["run", f, "--engine", engine]);
        ok(&r);
        assert_eq!(r.out.trim(), FINAL, "{r:?}");
    }
    let r = recant(&["run", f, "--round-trip", "--engine", "both"]);
    ok(&r);
    assert!(r.out.contains("roundtrip: ok"), "{r:?}");
    assert!(r.out.contains("engines: match"), "{r:?}");
    let r = recant(&["run", f, "--round-trip", "--engine", "both", "--json"]);
    let s = json_of(&r);
    assert!(s.field("match").as_bool() && s.field("passed").as_bool());
    assert_eq!(ints(s.field("start")), [0; 12]);
    for e in ["mir", "emu"] {
        let row = s.field(e);
        assert_eq!(
            ints(row.field("store")),
            [5, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 7]
        );
        let rt = row.field("roundtrip");
        assert!(rt.field("ok").as_bool() && ints(rt.field("store")) == [0; 12]);
    }
}

#[test]
fn declared_arrays_named_and_trace_views() {
    let t = prog();
    let f = t.path().to_str().unwrap();
    let r = recant(&["run", f, "--named"]);
    ok(&r);
    assert!(r.out.contains("arr = [0, 5, 0, 0]"), "{r:?}");
    assert!(
        r.out.contains("pts = [{ x: 0, y: 0 }, { x: 0, y: 7 }]"),
        "{r:?}"
    );
    assert!(r.out.contains("total = 5"), "{r:?}");
    let r = recant(&["run", f, "--trace", "--json"]);
    let s = json_of(&r);
    assert!(s.field("ok").as_bool());
    assert_eq!(ints(s.field("memory")), [0, 5, 0, 0, 0, 0, 0, 7]);
    assert_eq!(s.field("vars").field("total").as_i64(), 5);
}

#[test]
fn declared_arrays_build_without_msize() {
    let t = prog();
    let f = t.path().to_str().unwrap();
    let r = recant(&["build", f]);
    ok(&r);
    assert!(r.out.contains("program memory in data words 0..8"), "{r:?}");
    assert!(r.out.contains("main_b0:"), "{r:?}");
    let r = recant(&["build", f, "--msize", "64"]);
    ok(&r);
    assert!(
        r.out.contains("program memory in data words 0..64"),
        "{r:?}"
    );
    let r = recant(&["build", f, "--msize", "0"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
}

#[test]
fn declared_arrays_bench_profile_diff_and_debug() {
    let t = prog();
    let f = t.path().to_str().unwrap();
    let s = json_of(&recant(&["bench", f, "--iterations", "1", "--json"]));
    assert!(
        s.field("results").as_arr()[0]
            .field("counts")
            .field("forward_steps")
            .as_i64()
            > 0
    );
    let s = json_of(&recant(&["profile", f, "--json"]));
    for l in ["rmir", "pisa"] {
        assert!(s.field("levels").field(l).field("finished").as_bool());
    }
    let s = json_of(&recant(&["diff", f, f, "--json"]));
    assert_eq!(s.field("energy_runs").as_i64(), 1);
    assert_eq!(
        s.field("totals")
            .field("rmir_stopped_runs")
            .field("base")
            .as_i64(),
        0
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .args(["debug", f])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"step\ncontinue\nprint total\nquit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("completed"), "{stdout}");
    assert!(stdout.contains("total = 5"), "{stdout}");
}

#[test]
fn explicit_store_on_declared_arrays_is_honored() {
    let t = prog();
    let f = t.path().to_str().unwrap();
    let r = recant(&["run", f, "--store", "0,0,0,0"]);
    ok(&r);
    assert_eq!(r.out.trim(), FINAL, "{r:?}");
    let r = recant(&["run", f, "--store", "1,0,0,0 m 0,0,0,0,0,0,0,0"]);
    ok(&r);
    assert_eq!(
        r.out.trim(),
        "[6, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 7]",
        "{r:?}"
    );
}

#[test]
fn showcases_run_and_build_without_store_or_msize() {
    for name in ["sort_showcase.rc", "galois_showcase.rc"] {
        let f = showcase(name);
        let r = recant(&[
            "run",
            &f,
            "--round-trip",
            "--engine",
            "both",
            "--fuel",
            "65536",
            "--budget",
            "65536",
        ]);
        ok(&r);
        assert!(r.out.contains("roundtrip: ok"), "{name}: {r:?}");
        assert!(r.out.contains("engines: match"), "{name}: {r:?}");
        ok(&recant(&["build", &f]));
    }
}

#[test]
fn raw_memory_without_declared_arrays_still_needs_a_size() {
    let f = examples_dir()
        .join("memory/array_reverse.rc")
        .display()
        .to_string();
    let r = recant(&["build", &f]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("give its size with --msize N"), "{r:?}");
    let r = recant(&["run", &f]);
    assert_eq!(r.code, Exit::Stop, "{r:?}");
    assert!(r.out.contains("stop SMem"), "{r:?}");
}
