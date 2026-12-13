use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

fn spec(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang")
        .join(name);
    p.to_str().expect("utf-8 path").to_owned()
}

fn on(engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run"];
    all.extend(args);
    all.extend(["--engine", engine]);
    recant(&all)
}

const COPY: &str = "n b i\nprocedure main\n  in_exch n;\n  from i == 0 do\n    skip\n  loop\n    in_exch b;\n    out_commit b;\n    burn b;\n    i += 1\n  until i == n\n";

#[test]
fn run_native_matches_mir_on_io_stops_memory_and_the_backward_run() {
    let (stream, called) = (spec("io/stream.rc"), spec("examples/called_loop.rc"));
    let arrays = spec("ed2027/array_expr_reads.rc");
    let cases: [Vec<&str>; 6] = [
        vec![&stream, "--store", "0,0", "--input", "7,13"],
        vec![&stream, "--store", "0,0", "--input", "7"],
        vec![&stream, "--store", "5,0", "--input", "7"],
        vec![&called, "--store", "0,3"],
        vec![&called, "--store", "3,3", "--backward"],
        vec![&arrays],
    ];
    for args in cases {
        let mir = on(
            "mir",
            &[&args[..], &["--fuel", "4096", "--budget", "4096"]].concat(),
        );
        let native = on("native", &args);
        assert_eq!(
            (native.code, &native.out),
            (mir.code, &mir.out),
            "{args:?}: {native:?}"
        );
    }
}

#[test]
fn test_native_checks_each_vector_and_reports_a_wrong_one() {
    for file in [
        "io/stream.rc",
        "examples/called_loop.rc",
        "examples/memory/memory_xor.rc",
    ] {
        let r = recant(&["test", &spec(file), "--engine", "native"]);
        assert_eq!(r.code, Exit::Ok, "{file}: {r:?}");
    }
    let wrong = Temp::with(
        "wrong.rc",
        "// run: [0, 3] -> [4, 3]\n\ni n\n\nprocedure main\n  from i == 0 do\n    i += 1\n  loop\n    skip\n  until i == n\n",
    );
    let r = recant(&[
        "test",
        wrong.path().to_str().expect("path"),
        "--engine",
        "native",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out.contains("native forward: want [4, 3], got [3, 3]"),
        "{r:?}"
    );
}

#[test]
fn native_refuses_the_mir_and_emu_only_options_and_other_commands() {
    let file = spec("examples/called_loop.rc");
    for (args, msg) in [
        (vec!["--json"], "--json requires --engine mir or emu"),
        (vec!["--trace"], "--trace requires --engine mir"),
        (vec!["--fuel", "9"], "`--fuel` is for --engine mir"),
        (vec!["--steps", "9"], "`--steps` is for --engine emu"),
    ] {
        let r = on("native", &[&[file.as_str()][..], &args].concat());
        assert_eq!(r.code, Exit::Usage, "{args:?}: {r:?}");
        assert!(r.err.contains(msg), "{args:?}: {r:?}");
    }
    for cmd in ["bench", "fuzz"] {
        let r = recant(&[cmd, &file, "--engine", "native"]);
        assert_eq!(r.code, Exit::Usage, "{cmd}: {r:?}");
    }
}

fn copier() -> (Temp, Temp, PathBuf) {
    let (src, c) = (Temp::with("copy.rc", COPY), Temp::new("copy.c"));
    let r = recant(&[
        "build",
        src.path().to_str().expect("path"),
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
    (src, c, bin)
}

#[test]
fn native_reads_a_file_as_bytes_and_writes_output_bytes() {
    let (_src, _c, bin) = copier();
    let bytes: Vec<u8> = (0..=255u8).chain(*b"\n\0end").collect();
    let input = Temp::new("copy.in");
    std::fs::write(input.path(), &bytes).expect("write input");
    let o = Command::new(&bin)
        .args([
            "--input-file",
            input.path().to_str().expect("path"),
            "--output-bytes",
        ])
        .output()
        .expect("run copy");
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    assert_eq!(o.stdout, bytes);
    let n = bytes.len();
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        format!("[{n}, 0, {n}]\n")
    );
    std::fs::write(input.path(), b"").expect("empty input");
    let o = Command::new(&bin)
        .args([
            "--input-file",
            input.path().to_str().expect("path"),
            "--output-bytes",
        ])
        .output()
        .expect("run copy");
    assert_eq!((o.status.code(), o.stdout.len()), (Some(0), 0), "{o:?}");
    let both = Command::new(&bin)
        .args([
            "--input",
            "1",
            "--input-file",
            input.path().to_str().expect("path"),
        ])
        .output()
        .expect("run copy");
    assert_eq!(both.status.code(), Some(2), "{both:?}");
    let missing = Command::new(&bin)
        .args(["--input-file", "/nonexistent/recant-input"])
        .output()
        .expect("run copy");
    assert_eq!(missing.status.code(), Some(7), "{missing:?}");
    let _ = std::fs::remove_file(&bin);
}
