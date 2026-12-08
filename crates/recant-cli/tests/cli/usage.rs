//! Usage errors, the help text, and the exit codes a run, a compile or a
//! file can end with.

use crate::support::{Temp, examples_dir, recant};
use recant_backend::Error;
use recant_backend::regs::MAX_VARS;
use recant_cli::exit::{Exit, help};

fn sum_loop() -> String {
    examples_dir().join("sum_loop.rc").display().to_string()
}

fn check_usage_errors(cases: &[&[&str]]) {
    for args in cases {
        let r = recant(args);
        assert_eq!(
            (r.code, r.out.as_str()),
            (Exit::Usage, ""),
            "{args:?}: {r:?}"
        );
        assert!(r.err.starts_with("recant: "), "{args:?}: {r:?}");
        assert!(
            r.err.ends_with("(`recant --help` prints the usage)\n"),
            "{r:?}"
        );
        assert_eq!(r.err.lines().count(), 1, "{args:?}: {r:?}");
    }
}

#[test]
fn usage_errors_sample_say_one_line() {
    let f = sum_loop();
    let f = f.as_str();
    check_usage_errors(&[
        &[],
        &["frobnicate", f],
        &["check", f, "--nope"],
        &["run", f, "--engine", "jit"],
        &["run", f, "--steps", "-1"],
        &["check", "--", f, "--json"],
    ]);
}

#[test]
#[ignore = "tier2"]
fn tier2_usage_errors_say_one_line() {
    let _budget = recant_meter_budgets::budget!();
    let f = sum_loop();
    let f = f.as_str();
    check_usage_errors(&[
        &[],
        &["frobnicate", f],
        &["check"],
        &["check", f, f],
        &["check", f, "--nope"],
        &["check", f, "--json", "--json"],
        &["check", f, "-o", "x.s"],
        &["mir", f, "--dot", "--json"],
        &["build", f, "-o"],
        &["run", f, "--engine", "jit"],
        &["run", f, "--engine", "emu", "--fuel", "3"],
        &["run", f, "--engine", "emu", "--budget", "3"],
        &["run", f, "--steps", "10"],
        &["run", f, "--fuel", "lots"],
        &["run", f, "--steps", "-1"],
        &["run", f, "--store", "1,2"],
        &["run", f, "--store", "1,x,3"],
        &["--help", "check"],
        &["help", "run"],
        &["build", f, "-o", f],
        &["check", "--", f, "--json"],
        &["run", f, "--engine", "emu", "--steps", "0x100000000"],
        &["check", f, "--opt"],
        &["mir", f, "--opt", "--opt"],
    ]);
}

/// The help lists the commands and the exit-code table.
#[test]
fn help_lists_commands_and_exit_codes() {
    for flag in ["--help", "-h", "help"] {
        let r = recant(&[flag]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{flag}");
        for cmd in ["mir", "build", "run", "debug"] {
            assert!(r.out.contains(&format!("recant {cmd} FILE.rc")), "{cmd}");
        }
        assert!(r.out.contains("recant check PATH..."), "check");
        assert!(r.out.ends_with(&format!("\n{}", help())), "{flag}");
    }
}

/// Endless recursion stops with `TMem` on the emulator (and `SFuel` on
/// R-MIR); an endless loop runs into the step limit.
#[test]
fn traps_and_the_step_limit() {
    let rec = Temp::with(
        "rec.rc",
        "x\nprocedure p\n  x += 1;\n  call p\nprocedure main\n  call p\n",
    );
    let p = rec.path().to_str().expect("UTF-8");
    let r = recant(&["run", p, "--engine", "emu"]);
    assert_eq!(
        (r.code, r.out.as_str()),
        (Exit::Trap, "trap TMem\n"),
        "{r:?}"
    );
    assert!(r.err.starts_with("recant: TMem at program index "), "{r:?}");
    let r = recant(&["run", p]);
    assert_eq!(
        (r.code, r.out.as_str()),
        (Exit::Stop, "stop SFuel\n"),
        "{r:?}"
    );
    let spin = Temp::with(
        "spin.rc",
        "x\nprocedure main\n  from x == 0 do\n    x += 1\n  loop\n    skip\n  until x == 0\n",
    );
    let p = spin.path().to_str().expect("UTF-8");
    for steps in ["0", "1000", "0x3e8"] {
        let r = recant(&["run", p, "--engine", "emu", "--steps", steps]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Limit, ""), "{r:?}");
        let n = recant_ast::runs::word(steps).expect("a word");
        assert_eq!(r.out, format!("limit {n}\n"));
    }
}

/// A program with data memory past `MAX_BASE` checks, prints its R-MIR and
/// runs on R-MIR, but does not compile; `tier2_a_program_that_does_not_compile`
/// checks the `MAX_VARS + 1` case on all five commands.
#[test]
fn a_program_that_does_not_compile_build() {
    use recant_backend::regs::MAX_BASE;
    let msize = MAX_BASE + 1;
    let f = Temp::with("bigmem.rc", "i t\nprocedure main\n  t <=> m[i]\n");
    let p = f.path().to_str().expect("UTF-8");
    assert_eq!(recant(&["check", p]).code, Exit::Ok);
    assert_eq!(recant(&["mir", p]).code, Exit::Ok);
    assert_eq!(
        recant(&["run", p, "--store", "0,1 m 2", "--budget", "8"]).code,
        Exit::Ok
    );
    let m = msize.to_string();
    let r = recant(&["build", p, "--msize", &m]);
    let msg = format!("recant: {}\n", Error::TooMuchMemory { msize, frame: 0 });
    assert_eq!((r.code, r.out.as_str()), (Exit::Compile, ""), "{r:?}");
    assert_eq!(r.err, msg, "{r:?}");
}

/// A program with one variable more than fit in registers and the frame
/// checks, prints its R-MIR and runs on R-MIR, but does not compile.
#[test]
#[ignore = "tier2"]
fn tier2_a_program_that_does_not_compile() {
    let _budget = recant_meter_budgets::budget!();
    let vars = MAX_VARS + 1;
    let names: Vec<String> = (0..vars).map(|i| format!("v{i}")).collect();
    let src = format!("{}\nprocedure main\n  v0 += 1\n", names.join(" "));
    let f = Temp::with("wide.rc", &src);
    let p = f.path().to_str().expect("UTF-8");
    assert_eq!(recant(&["check", p]).code, Exit::Ok);
    assert_eq!(recant(&["mir", p]).code, Exit::Ok);
    let r = recant(&["run", p]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let msg = format!("recant: {}\n", Error::TooManyVariables { vars });
    for args in [&["build", p][..], &["run", p, "--engine", "emu"]] {
        let r = recant(args);
        assert_eq!((r.code, r.out.as_str()), (Exit::Compile, ""), "{args:?}");
        assert_eq!(r.err, msg, "{args:?}");
    }
}

#[test]
fn files_that_cannot_be_read_or_written() {
    let none = Temp::new("missing.rc");
    let p = none.path().to_str().expect("UTF-8");
    for cmd in ["check", "mir", "build", "run"] {
        let r = recant(&[cmd, p]);
        assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{cmd}");
        assert!(r.err.starts_with(&format!("recant: {p}: ")), "{cmd}: {r:?}");
    }
    let dir = Temp::new("no-such-dir");
    let out = dir.path().join("out.s");
    let r = recant(&["build", &sum_loop(), "-o", out.to_str().expect("UTF-8")]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Io, ""), "{r:?}");
}

/// An argument that is not UTF-8 is a usage error, not a panic.
#[cfg(unix)]
#[test]
fn a_non_utf8_argument_is_a_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let bad = std::ffi::OsStr::from_bytes(b"\xff.rc");
    let r = recant(&[std::ffi::OsStr::new("check"), bad]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Usage, ""), "{r:?}");
}

/// After `--` a name that starts with `-` is a file; `-` is a file too.
#[test]
fn files_after_the_terminator() {
    for name in ["--json", "-"] {
        let r = recant(&["check", "--", name]);
        assert_eq!(r.code, Exit::Io, "{name}: {r:?}");
        assert!(r.err.starts_with(&format!("recant: {name}: ")), "{r:?}");
    }
    let r = recant(&["check", "--", &sum_loop()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
}

/// With `RECANT_METER_OUT` unset, the binary writes no file and its output
/// is byte-identical to when set; when set inside a budgeted helper call,
/// `support::ran` charges `Child` and forwards the child's own work.
#[test]
fn recant_meter_out_reports_child_work_only_when_set() {
    let file = sum_loop();
    let dir = Temp::new("meter-unset-dir");
    std::fs::create_dir_all(dir.path()).expect("dir");
    let bin = env!("CARGO_BIN_EXE_recant");
    let plain = std::process::Command::new(bin)
        .current_dir(dir.path())
        .env_remove("RECANT_METER_OUT")
        .args(["check", &file])
        .output()
        .expect("runs plain");
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("read_dir").count(),
        0,
        "unset RECANT_METER_OUT must create no file"
    );
    let _ = std::fs::remove_dir_all(dir.path());

    let out_file = Temp::new("meter-direct.txt");
    let metered = std::process::Command::new(bin)
        .env("RECANT_METER_OUT", out_file.path())
        .args(["check", &file])
        .output()
        .expect("runs metered");
    assert_eq!(plain.status.code(), metered.status.code());
    assert_eq!(plain.stdout, metered.stdout);
    assert_eq!(plain.stderr, metered.stderr);
    let content = std::fs::read_to_string(out_file.path()).expect("meter file");
    let direct = recant_meter::read_work(&content).expect("valid account");
    let expected_bytes = std::fs::read(&file).expect("src").len() as u64;
    assert_eq!(content, format!("Parse {expected_bytes}\n"));
    assert_eq!(direct.get(recant_meter::Unit::Parse), expected_bytes);

    let (r, helper_work) = recant_meter::measure(|| recant(&["check", &file]));
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(helper_work.get(recant_meter::Unit::Child), 1);
    assert_eq!(helper_work.get(recant_meter::Unit::Parse), expected_bytes);
}
