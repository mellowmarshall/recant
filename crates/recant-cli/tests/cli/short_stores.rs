//! Short stores (#2012): with declared arrays, `--store` and run lines may
//! leave out trailing memory words, which are 0 at the start and must be 0
//! at the end, on every engine and in both directions. A store without
//! every variable names the ones it leaves out; raw `m[e]` keeps its rule.

use crate::support::{Ran, Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const ARRAY: &str = "n\narray a[4]\n\nprocedure main\n  a[1] += n\n";

const RAW: &str = "i j t h\n\nprocedure main\n  from i == 0 do\n    t <=> m[i];\n    t <=> m[j];\n    t <=> m[i];\n    i += 1;\n    j -= 1\n  loop\n    skip\n  until i == h\n";

const ENGINES: [&str; 3] = ["mir", "emu", "native"];

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-short-stores");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn on(engine: &str, file: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["run", file.to_str().expect("path"), "--engine", engine];
    all.extend(args);
    recant_native(&all, &tmp(), None)
}

fn test(engine: &str, file: &Path) -> Ran {
    let file = file.to_str().expect("path");
    recant_native(&["test", file, "--engine", engine], &tmp(), None)
}

#[test]
fn short_start_stores_run_forward_and_backward_on_every_engine() {
    let t = Temp::with("short-run.rc", ARRAY);
    for engine in ENGINES {
        let fwd = on(engine, t.path(), &["--store", "5,0"]);
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        assert_eq!(fwd.out.trim(), "[5, 0, 0, 5, 0, 0]", "{engine}: {fwd:?}");
        let fwd = on(engine, t.path(), &["--store", "5,0 m 1"]);
        assert_eq!(fwd.out.trim(), "[5, 0, 1, 5, 0, 0]", "{engine}: {fwd:?}");
        let back = on(engine, t.path(), &["--store", "5,0 m 0,5", "--backward"]);
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        assert_eq!(back.out.trim(), "[5, 0, 0, 0, 0, 0]", "{engine}: {back:?}");
    }
    let both = recant(&[
        "run",
        t.path().to_str().expect("path"),
        "--store",
        "5,0 m 1",
        "--round-trip",
        "--engine",
        "both",
    ]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert!(both.out.contains("engines: match"), "{both:?}");
}

#[test]
fn short_stores_reach_the_hidden_frame_stack_on_every_engine() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/recursive_frames.rc");
    let vars = "3,0,0,2,0,4,0,0,0,0,0,0,0";
    let end = "3,0,6,2,9,4,6,8,0,0,0,0,0";
    let zeros = ", 0".repeat(64);
    for engine in ENGINES {
        let limits: &[&str] = match engine {
            "mir" => &["--fuel", "6", "--budget", "4"],
            _ => &[],
        };
        let fwd = on(engine, &file, &[&["--store", vars], limits].concat());
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        let want = format!("[{}{zeros}]", end.replace(',', ", "));
        assert_eq!(fwd.out.trim(), want, "{engine}: {fwd:?}");
        let back = on(
            engine,
            &file,
            &[&["--store", end, "--backward"], limits].concat(),
        );
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        let want = format!("[{}{zeros}]", vars.replace(',', ", "));
        assert_eq!(back.out.trim(), want, "{engine}: {back:?}");
    }
}

#[test]
fn a_store_without_every_variable_names_the_ones_it_leaves_out() {
    let t = Temp::with("short-vars.rc", ARRAY);
    for engine in ENGINES {
        let r = on(engine, t.path(), &["--store", "5"]);
        assert_eq!(r.code, Exit::Usage, "{engine}: {r:?}");
        assert!(
            r.err
                .contains("--store has 1 word for 2 variables; it leaves out _arr"),
            "{engine}: {r:?}"
        );
    }
    let raw = Temp::with("short-vars-raw.rc", RAW);
    let r = on("mir", raw.path(), &["--store", "0,3"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("it leaves out t h"), "{r:?}");
    let lines = Temp::with(
        "short-vars-line.rc",
        &format!("// run: [5] -> [5, 0] m [0, 5]\n{ARRAY}"),
    );
    let r = test("mir", lines.path());
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out
            .contains("start store has 1 word for 2 variables; it leaves out _arr"),
        "{r:?}"
    );
}

#[test]
fn run_lines_leave_out_trailing_zero_memory_words_on_every_engine() {
    let short = Temp::with(
        "short-lines.rc",
        &format!(
            "// run: [5, 0] -> [5, 0] m [0, 5]\n// run: [5, 0] m [1] -> [5, 0] m [1, 5]\n// run: [5, 0] m [0, 0, 0, 0] -> [5, 0] m [0, 5, 0, 0]\n{ARRAY}"
        ),
    );
    for engine in ENGINES {
        let r = test(engine, short.path());
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("3/3 vectors"), "{engine}: {r:?}");
    }
}

#[test]
fn an_end_store_that_leaves_out_a_word_not_zero_at_the_end_fails() {
    let bad = Temp::with(
        "short-lines-bad.rc",
        &format!("// run: [5, 0] -> [5, 0] m [0]\n{ARRAY}"),
    );
    for engine in ENGINES {
        let r = test(engine, bad.path());
        assert_eq!(r.code, Exit::Diagnostics, "{engine}: {r:?}");
        assert!(r.out.contains("0/1 vectors"), "{engine}: {r:?}");
        assert!(
            r.out
                .contains("want [5, 0, 0, 0, 0, 0], got [5, 0, 0, 5, 0, 0]"),
            "{engine}: {r:?}"
        );
    }
}

#[test]
fn a_start_and_an_end_store_fill_to_one_length() {
    let even = Temp::with(
        "short-lines-even.rc",
        &format!(
            "// run: [5, 0] m [0, 0, 0, 0, 0] -> [5, 0] m [0, 5]\n// run: [5, 0] -> [5, 0] m [0, 5, 0, 0, 0]\n{ARRAY}"
        ),
    );
    let odd = Temp::with(
        "short-lines-odd.rc",
        &format!(
            "// run: [5, 0] m [0, 0, 0, 0, 7] -> [5, 0] m [0, 5]\n// run: [5, 0] -> [5, 0] m [0, 5, 0, 0, 3]\n{ARRAY}"
        ),
    );
    for engine in ENGINES {
        let r = test(engine, even.path());
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("2/2 vectors"), "{engine}: {r:?}");
        let r = test(engine, odd.path());
        assert_eq!(r.code, Exit::Diagnostics, "{engine}: {r:?}");
        assert!(r.out.contains("0/2 vectors"), "{engine}: {r:?}");
    }
}

/// The vector count and the totals of `recant diff` of `file` with itself.
fn diffed(file: &Path, args: &[&str]) -> Vec<String> {
    let f = file.to_str().expect("path");
    let mut all = vec!["diff", f, f];
    all.extend(args);
    let r = recant(&all);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(!r.err.contains("SMem"), "{r:?}");
    (r.out.lines())
        .filter(|l| l.starts_with("Vectors:") || l.starts_with("TOTAL"))
        .map(String::from)
        .collect()
}

#[test]
fn diff_fills_short_run_lines_and_a_short_store() {
    let short = Temp::with(
        "short-diff.rc",
        &format!("// run: [5, 0] -> [5, 0] m [0, 5]\n{ARRAY}"),
    );
    let full = Temp::with(
        "full-diff.rc",
        &format!("// run: [5, 0] m [0, 0, 0, 0] -> [5, 0] m [0, 5, 0, 0]\n{ARRAY}"),
    );
    let want = diffed(full.path(), &[]);
    assert!(
        want[0].ends_with("energy vectors completed on both sides: 1"),
        "{want:?}"
    );
    assert!(
        want.iter().any(|l| l.contains("rmir_energy_aj_hi")),
        "{want:?}"
    );
    assert_eq!(diffed(short.path(), &[]), want);
    let store = diffed(short.path(), &["--store", "5,0"]);
    assert_eq!(store, diffed(full.path(), &["--store", "5,0 m 0,0,0,0"]));
    assert_eq!(store, want);
}

#[test]
fn lint_fix_verifies_a_safe_fix_on_short_run_lines() {
    let src = "// run: [5, 0] -> [5, 0] m [0, 5]\nn\narray a[4]\n\nprocedure main\n  a[1] += n;\n  n += 0\n";
    let t = Temp::with("short-lint.rc", src);
    let r = recant(&["lint", t.path().to_str().expect("path"), "--diff"]);
    assert!(r.out.contains("-  n += 0"), "{r:?}");
    assert!(r.out.contains("+  a[1] += n\n"), "{r:?}");
}

#[test]
fn raw_memory_keeps_the_words_the_store_gives() {
    let raw = Temp::with(
        "short-raw.rc",
        &format!(
            "// run: [0, 3, 0, 2] m [10, 20, 30, 40] -> [2, 1, 0, 2] m [40, 30, 20, 10] with budget 8\n// run: [0, 2, 0, 1] m [10, 20, 30] -> [1, 1, 0, 1] m [30, 20, 10]\n// run: [0, 3, 0, 2] m [10, 20, 30] -> stop SMem with budget 8\n{RAW}"
        ),
    );
    for engine in ENGINES {
        let r = test(engine, raw.path());
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("3/3 vectors"), "{engine}: {r:?}");
        let r = on(engine, raw.path(), &["--store", "0,3,0,2 m 10,20,30"]);
        assert_eq!(r.out.trim(), "stop SMem", "{engine}: {r:?}");
        let r = on(engine, raw.path(), &["--store", "0,0,0,0"]);
        assert_eq!(r.out.trim(), "stop SMem", "{engine}: {r:?}");
    }
}

#[test]
fn a_built_native_program_fills_a_short_store_with_zero() {
    let t = Temp::with("short-native.rc", ARRAY);
    let (c, bin) = (Temp::new("short-native.c"), Temp::new("short-native.bin"));
    let file = t.path().to_str().expect("path");
    let out = c.path().to_str().expect("path");
    let r = recant(&["build", file, "--emit", "c", "-o", out]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let cc = Command::new("cc")
        .args([
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
            "-O2",
        ])
        .arg(c.path())
        .arg("-o")
        .arg(bin.path())
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = |args: &[&str]| {
        let o = Command::new(bin.path())
            .args(args)
            .output()
            .expect("run the native program");
        let text = |b: Vec<u8>| String::from_utf8(b).expect("utf-8");
        (o.status.code(), text(o.stdout), text(o.stderr))
    };
    let (code, out, _) = run(&["--store", "5,0"]);
    assert_eq!((code, out.trim()), (Some(0), "[5, 0, 0, 5, 0, 0]"));
    let (code, out, _) = run(&["--backward", "--store", "5,0,0,5"]);
    assert_eq!((code, out.trim()), (Some(0), "[5, 0, 0, 0, 0, 0]"));
    let (code, _, err) = run(&["--store", "5"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(
        err.contains("--store has 1 word for 2 variables; it leaves out the last 1"),
        "{err}"
    );
}
