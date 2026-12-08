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

fn json(r: &Ran, assertions: &str) {
    ok(r);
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
    json(
        &r,
        "assert s['match'] and s['passed']\nassert s['start']==[0]*12\nfor e in ['mir','emu']:\n assert s[e]['store']==[5,0,0,0,0,5,0,0,0,0,0,7], s[e]\n assert s[e]['roundtrip']['ok'] and s[e]['roundtrip']['store']==[0]*12",
    );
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
    json(
        &r,
        "assert s['ok']\nassert s['memory']==[0,5,0,0,0,0,0,7]\nassert s['vars']['total']==5",
    );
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
    json(
        &recant(&["bench", f, "--iterations", "1", "--json"]),
        "assert s['results'][0]['counts']['forward_steps']>0",
    );
    json(
        &recant(&["profile", f, "--json"]),
        "for l in ['rmir','pisa']:\n assert s['levels'][l]['finished'], s['levels'][l]",
    );
    json(
        &recant(&["diff", f, f, "--json"]),
        "assert s['energy_runs']==1\nassert s['totals']['rmir_stopped_runs']['base']==0",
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
    assert_eq!(r.code, Exit::Stop, "{r:?}");
    assert!(r.out.contains("stop SMem"), "{r:?}");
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
