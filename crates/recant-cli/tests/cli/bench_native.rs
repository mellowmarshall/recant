use crate::support::{Ran, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

const WIDE: &str = "ekf_step.rc";

fn bench(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/bench")
        .join(name);
    p.to_str().expect("utf-8 path").to_owned()
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-bench");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(args: &[&str]) -> Ran {
    recant_native(args, &tmp(), None)
}

fn field<'a>(json: &'a str, key: &str) -> &'a str {
    let at = json
        .find(&format!("\"{key}\":"))
        .unwrap_or_else(|| panic!("{key} in {json}"));
    let rest = &json[at + key.len() + 3..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    &rest[..end]
}

fn ratio(json: &str, clock: &str, stat: &str) -> f64 {
    let (_, ratios) = json
        .split_once("\"ratio\":")
        .unwrap_or_else(|| panic!("no ratio in {json}"));
    let (_, of) = ratios
        .split_once(&format!("\"{clock}\":"))
        .unwrap_or_else(|| panic!("no {clock} ratio in {json}"));
    let of = &of[..of.find('}').expect("the end of the ratio")];
    field(of, stat).parse().expect("a ratio")
}

#[test]
fn native_bench_times_a_program_against_its_c_reference() {
    let (rc, c) = (bench("crc32.rc"), bench("crc32.c"));
    let args = [
        "bench",
        &rc,
        "--engine",
        "native",
        "--against",
        &c,
        "--input",
        "1000",
    ];
    let r = run(&[&args[..], &["--iterations", "2", "--warmup", "0", "--json"]].concat());
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.starts_with("{\"schema\":\"recant.bench.native.v2\""),
        "{r:?}"
    );
    assert_eq!(field(&r.out, "iterations"), "2");
    assert!(r.out.contains("\"output\":[2298615326]"), "{r:?}");
    for stat in ["min", "median"] {
        let cpu = ratio(&r.out, "cpu", stat);
        assert!(cpu.is_finite() && cpu >= 0.0, "cpu {stat}: {r:?}");
        assert!(ratio(&r.out, "wall", stat) > 0.0, "wall {stat}: {r:?}");
    }
    assert!(r.out.contains("\"native\":{\"cpu\":{\"min_ns\":"), "{r:?}");
    let human = run(&[&args[..], &["--iterations", "1", "--warmup", "0"]].concat());
    assert_eq!(human.code, Exit::Ok, "{human:?}");
    assert!(human.out.contains("native/C cpu: min "), "{human:?}");
    assert!(human.out.contains("native/C wall: min "), "{human:?}");
}

#[test]
fn native_bench_refuses_a_different_output_and_the_count_only_flags() {
    let (sip, crc) = (bench("siphash.rc"), bench("crc32.c"));
    let r = run(&[
        "bench",
        &sip,
        "--engine",
        "native",
        "--against",
        &crc,
        "--input",
        "10",
        "--iterations",
        "1",
        "--warmup",
        "0",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("differs from the reference output"), "{r:?}");
    for flag in [
        ["--fuel", "3"],
        ["--steps", "3"],
        ["--compare-opt", ""],
        ["--round-trip", ""],
        ["--markdown", ""],
        ["--baseline", "b.json"],
    ] {
        let mut args = vec!["bench", sip.as_str(), "--engine", "native", flag[0]];
        if !flag[1].is_empty() {
            args.push(flag[1]);
        }
        let r = run(&args);
        assert_eq!(r.code, Exit::Usage, "{flag:?}: {r:?}");
        assert!(
            r.err.contains("is not for --engine native"),
            "{flag:?}: {r:?}"
        );
    }
    let missing = run(&[
        "bench",
        &sip,
        "--engine",
        "native",
        "--against",
        "/nonexistent/ref.c",
    ]);
    assert_eq!(missing.code, Exit::Io, "{missing:?}");
    let bad = crate::support::Temp::with("bad_ref.c", "int main(void) { return }\n");
    let path = bad.path().to_str().expect("path");
    let broken = run(&["bench", &sip, "--engine", "native", "--against", path]);
    assert_eq!(broken.code, Exit::Compile, "{broken:?}");
    let zero = run(&[
        "bench",
        &bench("chacha20_uncall.rc"),
        "--engine",
        "native",
        "--against",
        &bench("chacha20.c"),
        "--input",
        "0",
        "--iterations",
        "1",
        "--warmup",
        "0",
    ]);
    assert_eq!(zero.code, Exit::Ok, "{zero:?}");
    let r = run(&["bench", &sip, "--against", &crc]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err.contains("`--against` requires --engine native"),
        "{r:?}"
    );
}

#[test]
fn native_bench_reports_how_a_timed_reference_ended() {
    let sip = bench("siphash.rc");
    for (name, body, want) in [
        ("exits.c", "return 3;", "exit status: 3"),
        ("aborts.c", "abort();", "signal: 6"),
    ] {
        let src = format!("#include <stdlib.h>\nint main(void) {{ {body} }}\n");
        let c = crate::support::Temp::with(name, &src);
        let path = c.path().to_str().expect("path");
        let r = run(&[
            "bench",
            &sip,
            "--engine",
            "native",
            "--against",
            path,
            "--input",
            "10",
        ]);
        assert_eq!(r.code, Exit::Diagnostics, "{name}: {r:?}");
        assert!(r.err.contains("the reference exited with"), "{name}: {r:?}");
        assert!(r.err.contains(want), "{name}: {r:?}");
    }
}

fn vectors(files: &[String], want: &str) {
    for engine in ["mir", "native"] {
        let mut args = vec!["test"];
        args.extend(files.iter().map(String::as_str));
        args.extend(["--engine", engine]);
        let r = run(&args);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains(want), "{engine}: {r:?}");
    }
}

#[test]
fn the_bench_corpus_passes_its_vectors_on_mir_and_native() {
    let mut files: Vec<String> = std::fs::read_dir(bench(""))
        .expect("spec/bench")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .into_string()
                .expect("utf-8")
        })
        .filter(|f| f.ends_with(".rc") && f != WIDE)
        .map(|f| bench(&f))
        .collect();
    files.sort();
    vectors(&files, "7 files (0 failed)");
}
