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
    let _budget = recant_meter::budget!();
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
        &["mir", f, "--json"],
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
        for cmd in ["check", "mir", "build", "run"] {
            assert!(r.out.contains(&format!("recant {cmd} FILE.rc")), "{cmd}");
        }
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
        let n = recant_syntax::runs::word(steps).expect("a word");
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
    let _budget = recant_meter::budget!();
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
