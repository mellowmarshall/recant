//! `in_end x` (#2003): `x ^= 1` at the end of the input, else `x ^= 0`,
//! with no word taken. The R-MIR interpreter and the native C agree on
//! `spec/lang/io/until_end.rc`; backward runs and `uncall` stop with
//! `SHorizon`; a `with` setup refuses it (`R-WF-028`); PISA-T refuses it
//! with a diagnostic; `recant cost` counts it in the `io` class.

use crate::support::{Ran, Temp, examples_dir, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::PathBuf;
use std::process::Command;

fn until_end() -> String {
    let lang = examples_dir().parent().expect("spec/lang").to_path_buf();
    lang.join("io/until_end.rc").display().to_string()
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-in-end");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run"];
    all.extend(args);
    all.extend(["--engine", engine]);
    if engine == "mir" {
        all.extend(["--budget", "64"]);
    }
    recant_native(&all, &tmp(), None)
}

#[test]
fn test_runs_the_until_end_vectors_on_mir_and_native() {
    for engine in ["mir", "native"] {
        let r = recant_native(&["test", &until_end(), "--engine", engine], &tmp(), None);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("4/4 vectors"), "{engine}: {r:?}");
    }
}

#[test]
fn run_in_end_agrees_on_mir_and_native_and_stops_backward() {
    let file = until_end();
    let start = "0,0,0,0,0,0,0";
    for (args, code, out) in [
        (vec!["--store", start], Exit::Ok, "[0, 0, 1, 0, 0, 0, 0]\n"),
        (
            vec!["--store", start, "--input", "7"],
            Exit::Ok,
            "[1, 0, 1, 7, 0, 0, 0] out [7]\n",
        ),
        (
            vec!["--store", start, "--input", "7,13,22"],
            Exit::Ok,
            "[3, 0, 1, 7, 13, 22, 0] out [7, 13, 22]\n",
        ),
        (
            vec!["--store", start, "--input", "1,2,3,4,5"],
            Exit::Stop,
            "stop SMem out [1, 2, 3, 4, 5]\n",
        ),
        (
            vec!["--store", "3,0,1,7,13,22,0", "--backward"],
            Exit::Stop,
            "stop SHorizon\n",
        ),
    ] {
        let args: Vec<&str> = [&[file.as_str()][..], &args].concat();
        for engine in ["mir", "native"] {
            let r = run(engine, &args);
            assert_eq!(
                (r.code, r.out.as_str()),
                (code, out),
                "{engine} {args:?}: {r:?}"
            );
        }
    }
}

#[test]
fn uncall_of_a_procedure_with_in_end_stops_with_shorizon() {
    let file = Temp::with(
        "uncall-in-end.rc",
        "x\nprocedure probe\n in_end x\nprocedure main\n uncall probe\n",
    );
    let path = file.path().to_str().expect("path");
    for engine in ["mir", "native"] {
        let r = run(engine, &[path]);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Stop, "stop SHorizon\n"),
            "{engine}: {r:?}"
        );
    }
}

#[test]
fn native_binary_reads_in_end_from_input_lists_files_and_empty_input() {
    let c = Temp::new("until-end.c");
    let r = recant(&[
        "build",
        &until_end(),
        "--emit",
        "c",
        "-o",
        c.path().to_str().expect("path"),
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let bin = c.path().with_extension("bin");
    let cc = Command::new("cc")
        .args([
            "-O2",
            "-std=c99",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pedantic",
        ])
        .arg(c.path())
        .arg("-o")
        .arg(&bin)
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let (bytes, empty) = (Temp::new("until-end.in"), Temp::new("until-end.empty"));
    std::fs::write(bytes.path(), b"ab").expect("write input");
    std::fs::write(empty.path(), b"").expect("write empty input");
    let start = "0,0,0,0,0,0,0";
    for (args, out) in [
        (vec!["--store", start], "[0, 0, 1, 0, 0, 0, 0]\n"),
        (
            vec!["--store", start, "--input", "7,13"],
            "[2, 0, 1, 7, 13, 0, 0] out [7, 13]\n",
        ),
        (
            vec![
                "--store",
                start,
                "--input-file",
                bytes.path().to_str().expect("path"),
            ],
            "[3, 0, 1, 2, 97, 98, 0] out [2, 97, 98]\n",
        ),
        (
            vec![
                "--store",
                start,
                "--input-file",
                empty.path().to_str().expect("path"),
            ],
            "[1, 0, 1, 0, 0, 0, 0] out [0]\n",
        ),
    ] {
        let o = Command::new(&bin)
            .args(&args)
            .output()
            .expect("run the binary");
        assert_eq!(o.status.code(), Some(0), "{args:?}: {o:?}");
        assert_eq!(String::from_utf8_lossy(&o.stdout), out, "{args:?}");
    }
    let _ = std::fs::remove_file(&bin);
}

#[test]
fn check_refuses_in_end_in_a_with_setup_in_both_editions() {
    for (name, source) in [
        (
            "with-legacy.rc",
            "x\nprocedure main\n with in_end x do skip end\n",
        ),
        (
            "with-call.rc",
            "x\nprocedure probe\n in_end x\nprocedure main\n with call probe do skip end\n",
        ),
        (
            "with-modern.rc",
            "edition \"2027\"\nx: u32\nfn main() {\n  with { in_end x } {}\n}\n",
        ),
    ] {
        let file = Temp::with(name, source);
        let r = recant(&["check", file.path().to_str().expect("path")]);
        assert_eq!(r.code, Exit::Diagnostics, "{name}: {r:?}");
        assert!(
            r.err.contains("R-WF-028 with-uncompute: ") && r.err.contains("`in_end`"),
            "{name}: {r:?}"
        );
    }
}

#[test]
fn pisa_t_refuses_in_end_with_a_diagnostic() {
    let file = until_end();
    for args in [
        vec!["build", file.as_str(), "--msize", "4"],
        vec![
            "run",
            file.as_str(),
            "--engine",
            "emu",
            "--store",
            "0,0,0,0,0,0,0",
        ],
    ] {
        let r = recant(&args);
        assert_eq!(r.code, Exit::Compile, "{args:?}: {r:?}");
        assert!(
            r.err.contains("main: the backend has no rule for `in_end`"),
            "{args:?}: {r:?}"
        );
    }
}

#[test]
fn cost_counts_in_end_as_one_io_crossing() {
    let file = Temp::with("cost-in-end.rc", "x\nprocedure main\n in_end x\n");
    let r = recant(&["cost", file.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.contains(
            "  main  data=0 erased_bits=0 fanouts=0 parks=0 memory=0 control=1 io=1  aJ "
        ),
        "{}",
        r.out
    );
    assert!(r.out.contains(":3: R-NRG-001 statement-events: data=0 erased_bits=0 fanouts=0 parks=0 memory=0 control=0 io=1"), "{}", r.out);
}
